import type { AssistantMessage, Message, Model, Api, ToolCall, Tool } from '@earendil-works/pi-ai';
import { AssistantMessageEventStream } from '@earendil-works/pi-ai/utils/event-stream';
import { runAgentLoop } from '../../third_party/pi/agent-loop';
import type { AgentTool } from '../../third_party/pi/types';

type Start = { tools: Tool[]; model: string; question: string };
type Step = { text: string; calls: Omit<ToolCall, 'type'>[] };
type ToolReply = { data: unknown; failed: boolean };
type Dispatch = <T>(op: string, id?: string, args?: unknown) => Promise<T>;

// Pi owns scheduling, validation, tool batches and termination. Rust retains
// the model credentials, authoritative transcript, call arguments and scope.
export async function runPi(start: Start, dispatch: Dispatch) {
  const tools: AgentTool[] = start.tools.map((def) => ({
    ...def,
    label: def.name,
    executionMode: 'sequential',
    async execute(id, args) {
      const r = await dispatch<ToolReply>('tool', id, args);
      return {
        content: [{ type: 'text', text: JSON.stringify(r.data) }],
        details: undefined,
        isError: r.failed,
      };
    },
  }));
  return runAgentLoop(
    [{ role: 'user', content: start.question, timestamp: Date.now() }],
    { messages: [], tools },
    {
      model: { id: start.model, provider: 'mosu' } as Model<Api>,
      toolExecution: 'sequential',
      convertToLlm: (messages) => messages as Message[],
    },
    async (event) => {
      if (event.type === 'tool_execution_end')
        await dispatch('result', event.toolCallId, {
          failed: event.isError,
          content: event.result.content,
        });
    },
    undefined,
    async () => {
      const result = await dispatch<Step>('next');
      const message: AssistantMessage = {
        role: 'assistant',
        model: start.model,
        api: 'openai-completions',
        provider: 'mosu',
        content: [
          ...(result.text ? [{ type: 'text' as const, text: result.text }] : []),
          ...result.calls.map((c) => ({ ...c, type: 'toolCall' as const })),
        ],
        usage: {
          input: 0,
          output: 0,
          cacheRead: 0,
          cacheWrite: 0,
          totalTokens: 0,
          cost: { input: 0, output: 0, cacheRead: 0, cacheWrite: 0, total: 0 },
        },
        stopReason: result.calls.length ? 'toolUse' : 'stop',
        timestamp: Date.now(),
      };
      const stream = new AssistantMessageEventStream();
      stream.push({ type: 'done', reason: result.calls.length ? 'toolUse' : 'stop', message });
      return stream;
    }
  );
}

declare function mosu(input: string): string;
function host<T>(op: string, id?: string, args?: unknown): T {
  const response = mosu(JSON.stringify({ op, id, args }));
  if (!response) throw Error('Host stopped');
  return JSON.parse(response);
}
if (typeof mosu === 'function')
  Object.assign(globalThis, {
    performance: { now: () => Date.now() },
    structuredClone: (x: unknown) => JSON.parse(JSON.stringify(x)),
  });
if (typeof mosu === 'function')
  Object.assign(globalThis, {
    start(input: string) {
      void runPi(JSON.parse(input), async <T>(op: string, id?: string, args?: unknown) =>
        host<T>(op, id, args)
      )
        .then((messages) => {
          const last = messages.at(-1);
          if (last?.role !== 'assistant' || last.stopReason === 'error') throw Error('Pi failed');
          host('done', '', last.content.map((x) => (x.type === 'text' ? x.text : '')).join(''));
        })
        .catch((e) => {
          mosu(JSON.stringify({ op: 'error', args: String(e) }));
        });
    },
  });
