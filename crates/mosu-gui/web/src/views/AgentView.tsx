import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import ReactMarkdown from 'react-markdown';
import remarkGfm from 'remark-gfm';
import {
  ArrowUpRight,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Clock,
  Copy,
  Download,
  ExternalLink,
  FolderArchive,
  History,
  PanelRight,
  Plus,
  RotateCcw,
  Send,
  ShieldCheck,
  SlidersHorizontal,
  Sparkles,
  Square,
  XCircle,
} from 'lucide-react';
import type {
  AgentStreamUpdate,
  AttachmentEntry,
  ChatMessage,
  Conversation,
  RunRecord,
  RunSummary,
  Scope,
  Session,
  SourceKind,
  TaskRecord,
  Turn,
} from '@/types/mosu';
import { api, onAgentStream } from '@/lib/ipc';
import {
  formatDateKey,
  formatDateTime,
  parseDateEndMs,
  parseDateStartMs,
  sourceLabel,
} from '@/lib/format';
import { maskContent, maskName } from '@/lib/demo';
import {
  Button,
  Input,
  PillBadge,
  SessionCombobox,
  SourceBadge,
  SubTabs,
} from '@/components/ui';
import { AttachmentCopyDialog } from '@/components/AttachmentCopyDialog';

export interface AgentSeedRequest {
  conversationId?: string;
  title?: string;
  scope?: Scope;
  draft?: string;
  previewMessages?: ChatMessage[];
  nonce: number;
}

interface TraceStep {
  label: string;
  atMs: number;
  status: 'done' | 'running';
}

interface LiveStreamBuffer {
  turnId: string;
  generation: number;
  startedAtMs: number;
  thinkingStartMs?: number;
  thinkingEndMs?: number;
  text: string;
  reasoning: string;
  progress: string;
  traceSteps: TraceStep[];
  task?: TaskRecord;
}

interface CompletedHarnessMeta {
  durationMs: number;
  thinkingMs: number;
  traceSteps: TraceStep[];
}

function formatElapsedSec(ms: number): string {
  if (ms < 1000) return `${Math.max(1, Math.round(ms / 100) * 100)}ms`;
  return `${(ms / 1000).toFixed(1)}s`;
}

export function AgentView({
  sessions,
  demoMode,
  defaultExportDir,
  seedRequest,
  detached = false,
  onJumpToMessage,
  onAppendToDiary,
  onDetachAgent,
  onToast,
}: {
  sessions: Session[];
  demoMode: boolean;
  defaultExportDir: string;
  seedRequest: AgentSeedRequest | null;
  detached?: boolean;
  onJumpToMessage: (source: SourceKind, sessionId: string, messageId: string) => void;
  onAppendToDiary?: (text: string) => void;
  onDetachAgent?: (conversationId?: string) => void;
  onToast: (msg: string) => void;
}) {
  const [conversations, setConversations] = useState<Conversation[]>([]);
  const [activeId, setActiveId] = useState<string | null>(null);
  const [turns, setTurns] = useState<Turn[]>([]);
  const [tasks, setTasks] = useState<TaskRecord[]>([]);
  const [draft, setDraft] = useState('');
  const [scope, setScope] = useState<Scope>({});
  const [scopeDirty, setScopeDirty] = useState(false);
  const [previewMessages, setPreviewMessages] = useState<ChatMessage[]>([]);
  const [streams, setStreams] = useState<Record<string, LiveStreamBuffer>>({});

  // Right inspector drawer (default collapsed on narrow windows < 1080px)
  const [drawerOpen, setDrawerOpen] = useState(() =>
    typeof window !== 'undefined' ? window.innerWidth >= 1080 : true
  );
  const [drawerTab, setDrawerTab] = useState<'scope' | 'task' | 'evidence' | 'attachments'>(
    'scope'
  );
  const [selectedRun, setSelectedRun] = useState<RunRecord | null>(null);
  const [legacyRunsOpen, setLegacyRunsOpen] = useState(false);
  const [legacyRuns, setLegacyRuns] = useState<RunSummary[]>([]);
  const [scopeAttachments, setScopeAttachments] = useState<AttachmentEntry[]>([]);
  const [loadingScopeAttachments, setLoadingScopeAttachments] = useState(false);
  const [copyDialogOpen, setCopyDialogOpen] = useState(false);

  // Explicit outbound action approval form
  const [actionChannel, setActionChannel] = useState<'i_link_we_chat' | 'one_bot_qq'>('i_link_we_chat');
  const [actionTarget, setActionTarget] = useState('');
  const [actionText, setActionText] = useState('');
  const [actionApproved, setActionApproved] = useState(false);
  const [sendingAction, setSendingAction] = useState(false);

  const [expandedReasoning, setExpandedReasoning] = useState<Record<string, boolean>>({});
  const [expandedTrace, setExpandedTrace] = useState<Record<string, boolean>>({});
  const [completedMeta, setCompletedMeta] = useState<Record<string, CompletedHarnessMeta>>({});
  const [nowTick, setNowTick] = useState(() => Date.now());
  const messagesEndRef = useRef<HTMLDivElement>(null);
  const draftTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  // Live 250ms ticker only while at least one turn is streaming (for live focus & thinking timers)
  const hasAnyStream = Object.keys(streams).length > 0;
  useEffect(() => {
    if (!hasAnyStream) return;
    const t = window.setInterval(() => setNowTick(Date.now()), 250);
    return () => window.clearInterval(t);
  }, [hasAnyStream]);

  const refreshConversations = useCallback(async (selectId?: string) => {
    try {
      const list = await api.listAgentConversations();
      setConversations(list);
      if (selectId) {
        setActiveId(selectId);
      } else if (list.length > 0) {
        setActiveId((prev) => (prev && list.some((c) => c.id === prev) ? prev : list[0].id));
      }
    } catch (e) {
      onToast(`加载管家会话失败：${String(e)}`);
    }
  }, [onToast]);

  const loadDetail = useCallback(
    async (convId: string) => {
      try {
        const detail = await api.getAgentConversationDetail(convId);
        setTurns(detail.turns);
        setTasks(detail.tasks);
        setDraft(detail.conversation.draft || '');
        setScope(detail.conversation.scope || {});
        setScopeDirty(false);

        // Load latest completed run evidence automatically
        const latestWithRun = [...detail.turns].reverse().find((t) => t.run_id);
        if (latestWithRun?.run_id) {
          api
            .loadAgentRunRecord(latestWithRun.run_id)
            .then((rec) => setSelectedRun(rec))
            .catch(() => {});
        } else {
          setSelectedRun(null);
        }
      } catch (e) {
        onToast(`读取管家会话详情失败：${String(e)}`);
      }
    },
    [onToast]
  );

  useEffect(() => {
    void refreshConversations();
  }, [refreshConversations]);

  useEffect(() => {
    if (activeId) {
      void loadDetail(activeId);
    }
  }, [activeId, loadDetail]);

  // Handle incoming seed request (e.g. "问管家" from Chat or Diary)
  useEffect(() => {
    if (!seedRequest) return;
    if (seedRequest.conversationId) {
      setActiveId(seedRequest.conversationId);
      return;
    }
    (async () => {
      try {
        const created = await api.createAgentConversation(
          seedRequest.title,
          seedRequest.scope,
          seedRequest.draft
        );
        setPreviewMessages(seedRequest.previewMessages ?? []);
        await refreshConversations(created.id);
        setDrawerOpen(true);
        setDrawerTab('scope');
      } catch (e) {
        onToast(`创建管家会话失败：${String(e)}`);
      }
    })();
  }, [seedRequest, refreshConversations, onToast]);

  // Subscribe to Tauri streaming updates across all windows
  useEffect(() => {
    let unlisten: (() => void) | null = null;
    onAgentStream((update: AgentStreamUpdate) => {
      const { conversation_id, turn_id, generation, event } = update;
      if (event.kind === 'completed') {
        let shouldHandleResult = true;
        let finishedBuf: LiveStreamBuffer | undefined;
        setStreams((prev) => {
          const cur = prev[conversation_id];
          if (cur && (cur.turnId !== turn_id || cur.generation > generation)) {
            // Stale completion from a superseded turn/generation: ignore so we never drop the active retry stream.
            shouldHandleResult = false;
            return prev;
          }
          finishedBuf = cur;
          const next = { ...prev };
          delete next[conversation_id];
          return next;
        });
        if (!shouldHandleResult) return;
        if (finishedBuf) {
          const doneAt = Date.now();
          const finalSteps: TraceStep[] = finishedBuf.traceSteps.map((s) => ({
            ...s,
            status: 'done',
          }));
          const thinkMs = finishedBuf.thinkingStartMs
            ? (finishedBuf.thinkingEndMs ?? doneAt) - finishedBuf.thinkingStartMs
            : 0;
          setCompletedMeta((prev) => ({
            ...prev,
            [turn_id]: {
              durationMs: Math.max(0, doneAt - finishedBuf!.startedAtMs),
              thinkingMs: Math.max(0, thinkMs),
              traceSteps: finalSteps,
            },
          }));
        }
        if (event.payload.Ok) {
          const rec = event.payload.Ok;
          setSelectedRun(rec);
          if (rec.status === 'failed' && rec.error) {
            onToast(`管家执行失败：${rec.error}`);
          }
        } else if (event.payload.Err) {
          onToast(event.payload.Err);
        }
        void refreshConversations();
        setActiveId((cur) => {
          if (cur === conversation_id) void loadDetail(conversation_id);
          return cur;
        });
        return;
      }

      setStreams((prev) => {
        const cur = prev[conversation_id];
        if (cur && cur.turnId === turn_id && cur.generation > generation) {
          // Drop late events from superseded retry generations.
          return prev;
        }
        const now = Date.now();
        const base: LiveStreamBuffer =
          cur && cur.turnId === turn_id && cur.generation === generation
            ? cur
            : {
                turnId: turn_id,
                generation,
                startedAtMs: now,
                text: '',
                reasoning: '',
                progress: '正在检索本地只读证据…',
                traceSteps: [{ label: '正在检索本地只读证据…', atMs: now, status: 'running' }],
              };

        if (event.kind === 'text_delta') {
          const thinkingEndMs =
            base.thinkingStartMs && !base.thinkingEndMs ? now : base.thinkingEndMs;
          const steps =
            base.text.length === 0
              ? [
                  ...base.traceSteps.map((s) => ({ ...s, status: 'done' as const })),
                  { label: '正在综合原文证据并撰写回答…', atMs: now, status: 'running' as const },
                ]
              : base.traceSteps;
          return {
            ...prev,
            [conversation_id]: {
              ...base,
              thinkingEndMs,
              text: base.text + event.payload,
              progress: '正在综合原文证据并撰写回答…',
              traceSteps: steps,
            },
          };
        }
        if (event.kind === 'reasoning_delta') {
          return {
            ...prev,
            [conversation_id]: {
              ...base,
              thinkingStartMs: base.thinkingStartMs ?? now,
              reasoning: base.reasoning + event.payload,
              progress: '正在深度思考并交叉核验…',
            },
          };
        }
        if (event.kind === 'progress') {
          const label = event.payload.trim() || '正在处理…';
          const last = base.traceSteps[base.traceSteps.length - 1];
          const nextSteps: TraceStep[] =
            last && last.label === label
              ? base.traceSteps
              : [
                  ...base.traceSteps.map((s) => ({ ...s, status: 'done' as const })),
                  { label, atMs: now, status: 'running' as const },
                ];
          return {
            ...prev,
            [conversation_id]: { ...base, progress: label, traceSteps: nextSteps },
          };
        }
        if (event.kind === 'task_progress') {
          return {
            ...prev,
            [conversation_id]: { ...base, task: event.payload },
          };
        }
        return prev;
      });
    }).then((fn) => {
      unlisten = fn;
    });
    return () => {
      unlisten?.();
    };
  }, [loadDetail, refreshConversations, onToast]);

  // Load scoped attachments when switching drawer to attachments
  useEffect(() => {
    if (!drawerOpen || drawerTab !== 'attachments') return;
    let cancelled = false;
    setLoadingScopeAttachments(true);
    api
      .queryAttachments(sessions, {
        source: (scope.source as SourceKind | null) ?? null,
        session_id: scope.session_id ?? null,
        start_ts_ms: scope.start_at_ms ?? null,
        end_ts_ms: scope.end_at_ms ?? null,
        limit: 200,
      })
      .then((res) => {
        if (!cancelled) setScopeAttachments(res.items);
      })
      .catch((e) => {
        if (!cancelled) onToast(`查询范围内附件失败：${String(e)}`);
      })
      .finally(() => {
        if (!cancelled) setLoadingScopeAttachments(false);
      });
    return () => {
      cancelled = true;
    };
  }, [drawerOpen, drawerTab, scope, sessions, onToast]);

  const handleDraftChange = (val: string) => {
    setDraft(val);
    if (!activeId) return;
    if (draftTimerRef.current) clearTimeout(draftTimerRef.current);
    const id = activeId;
    draftTimerRef.current = setTimeout(() => {
      void api.updateAgentDraft(id, val);
    }, 350);
  };

  const handleCreateNew = async () => {
    try {
      const conv = await api.createAgentConversation('新会话', {}, '');
      setPreviewMessages([]);
      await refreshConversations(conv.id);
    } catch (e) {
      onToast(`新建会话失败：${String(e)}`);
    }
  };

  const handleSaveScope = async () => {
    if (!activeId) return;
    try {
      await api.updateAgentScope(activeId, scope);
      setScopeDirty(false);
      onToast('管家查询范围已保存，下一轮生效');
      void refreshConversations(activeId);
    } catch (e) {
      onToast(`保存范围失败：${String(e)}`);
    }
  };

  const handleSend = async () => {
    const q = draft.trim();
    if (!q) return;
    let convId = activeId;
    if (!convId) {
      const created = await api.createAgentConversation(q.slice(0, 18), scope, '');
      convId = created.id;
      await refreshConversations(convId);
    }
    try {
      const turn = await api.sendAgentTurn(convId, q, scope, scopeDirty);
      setDraft('');
      setScopeDirty(false);
      setTurns((prev) =>
        prev.some((t) => t.id === turn.id)
          ? prev.map((t) => (t.id === turn.id ? turn : t))
          : [...prev, turn]
      );
      const now = Date.now();
      setStreams((prev) => ({
        ...prev,
        [convId]: {
          turnId: turn.id,
          generation: turn.generation,
          startedAtMs: now,
          text: '',
          reasoning: '',
          progress: '正在检索本地只读证据…',
          traceSteps: [{ label: '正在检索本地只读证据…', atMs: now, status: 'running' }],
        },
      }));
      requestAnimationFrame(() => messagesEndRef.current?.scrollIntoView({ behavior: 'smooth' }));
    } catch (e) {
      onToast(String(e));
    }
  };

  const handleRetry = async (turn: Turn, resume: boolean) => {
    if (!activeId) return;
    try {
      const nextTurn = await api.retryAgentTurn(
        activeId,
        turn.id,
        turn.generation,
        scope,
        resume
      );
      setTurns((prev) => prev.map((t) => (t.id === nextTurn.id ? nextTurn : t)));
      const now = Date.now();
      const initLabel = resume ? '从检查点继续执行…' : '重新检索并生成中…';
      setStreams((prev) => ({
        ...prev,
        [activeId]: {
          turnId: nextTurn.id,
          generation: nextTurn.generation,
          startedAtMs: now,
          text: '',
          reasoning: '',
          progress: initLabel,
          traceSteps: [{ label: initLabel, atMs: now, status: 'running' }],
        },
      }));
    } catch (e) {
      onToast(String(e));
    }
  };

  const handleStop = async () => {
    if (!activeId) return;
    await api.stopAgentTurn(activeId);
    onToast('已发送停止请求');
  };

  const activeStream = activeId ? streams[activeId] : undefined;
  const latestTask = activeStream?.task ?? (tasks.length > 0 ? tasks[tasks.length - 1] : null);

  const scopeSessionObj = useMemo(() => {
    if (!scope.source || !scope.session_id) return null;
    return (
      sessions.find((s) => s.source === scope.source && s.id === scope.session_id) ?? null
    );
  }, [sessions, scope]);

  const scopeSummaryText = useMemo(() => {
    const parts: string[] = [];
    parts.push(sourceLabel(scope.source));
    if (scopeSessionObj) parts.push(maskName(scopeSessionObj.title, demoMode));
    else if (scope.session_id) parts.push(scope.session_id);
    else parts.push('全部会话');
    if (scope.start_at_ms || scope.end_at_ms) {
      const s = scope.start_at_ms ? formatDateKey(scope.start_at_ms) : '不限';
      const e = scope.end_at_ms ? formatDateKey(scope.end_at_ms) : '不限';
      parts.push(`${s} ~ ${e}`);
    } else {
      parts.push('全部日期');
    }
    return parts.join(' · ');
  }, [scope, scopeSessionObj, demoMode]);

  if (demoMode) {
    return (
      <div className="flex h-full flex-col items-center justify-center gap-3 p-8 text-center">
        <ShieldCheck className="h-10 w-10 text-[var(--accent-primary)]" />
        <h3 className="font-serif-cjk text-lg font-semibold">演示脱敏模式已隐藏 IM 管家会话</h3>
        <p className="max-w-md text-xs text-[var(--text-muted)]">
          为防止共享屏幕时暴露真实聊天证据或向外部模型发送请求，脱敏开启时已暂停管家工作台。关闭右上角「脱敏开启」即可恢复使用。
        </p>
      </div>
    );
  }

  return (
    <div className="relative flex h-full w-full overflow-hidden bg-[var(--bg-canvas)]">
      {/* Left: Durable Conversation List */}
      <aside className="flex w-[196px] lg:w-[248px] shrink-0 flex-col border-r border-[var(--divider)] bg-[var(--bg-sidebar)]">
        <div className="flex items-center justify-between border-b border-[var(--divider)] px-3.5 py-3">
          <span className="font-serif-cjk text-sm font-semibold text-[var(--text-primary)]">
            管家会话
          </span>
          <Button variant="secondary" size="xs" onClick={() => void handleCreateNew()}>
            <Plus className="h-3.5 w-3.5" />
            新建
          </Button>
        </div>
        <div className="flex-1 overflow-y-auto p-2 space-y-1">
          {conversations.map((conv) => {
            const active = conv.id === activeId;
            const running = Boolean(streams[conv.id]);
            const subject =
              conv.scope?.session_id && conv.scope?.source
                ? sessions.find(
                    (s) => s.source === conv.scope.source && s.id === conv.scope.session_id
                  )?.title
                : null;
            const label = conv.title === '新会话' && subject ? subject : conv.title;
            return (
              <button
                key={conv.id}
                type="button"
                onClick={() => setActiveId(conv.id)}
                className={`w-full rounded-lg px-3 py-2 text-left transition-colors cursor-pointer ${
                  active
                    ? 'bg-[var(--surface-selected)] text-[var(--text-primary)]'
                    : 'hover:bg-[var(--surface-hover)] text-[var(--text-secondary)]'
                }`}
              >
                <div className="flex items-center justify-between gap-1.5">
                  <span className="truncate text-[13px] font-medium text-[var(--text-primary)]">
                    {label}
                  </span>
                  {running && (
                    <span className="h-2 w-2 shrink-0 rounded-full bg-[var(--accent-primary)] animate-pulse" />
                  )}
                </div>
                <div className="mt-0.5 truncate text-[11px] text-[var(--text-muted)]">
                  {running
                    ? streams[conv.id].progress
                    : conv.draft?.trim()
                      ? `草稿：${conv.draft}`
                      : formatDateTime(conv.updated_at_ms)}
                </div>
              </button>
            );
          })}
          {conversations.length === 0 && (
            <div className="p-4 text-center text-xs text-[var(--text-muted)]">
              暂无持久化会话，点击上方「新建」开始追问
            </div>
          )}
        </div>
        <div className="border-t border-[var(--divider)] p-2">
          <Button
            variant={legacyRunsOpen ? 'secondary' : 'ghost'}
            size="xs"
            className="w-full justify-start"
            onClick={async () => {
              const next = !legacyRunsOpen;
              setLegacyRunsOpen(next);
              if (next) {
                try {
                  setLegacyRuns(await api.listAgentLegacyRuns(30));
                } catch (e) {
                  onToast(String(e));
                }
              }
            }}
          >
            <History className="h-3.5 w-3.5" />
            历史运行记录
          </Button>
        </div>
      </aside>

      {/* Center: Multi-turn Markdown Stream */}
      <section className="flex min-w-0 flex-1 flex-col bg-[var(--bg-canvas)]">
        <header className="flex h-12 shrink-0 items-center justify-between gap-2 border-b border-[var(--divider)] bg-[var(--bg-card)] px-4">
          <button
            type="button"
            onClick={() => {
              setDrawerOpen(true);
              setDrawerTab('scope');
            }}
            className="flex min-w-0 items-center gap-2 rounded-lg bg-[var(--bg-card-elevated)] px-2.5 py-1 text-xs hover:bg-[var(--surface-hover)] cursor-pointer"
          >
            <SlidersHorizontal className="h-3.5 w-3.5 shrink-0 text-[var(--accent-primary)]" />
            <span className="truncate font-medium text-[var(--text-primary)]">
              范围：{scopeSummaryText}
            </span>
          </button>
          <div className="flex items-center gap-1.5">
            {onDetachAgent && !detached && (
              <Button
                variant="ghost"
                size="xs"
                title="拆分为独立 IM 管家窗口"
                onClick={() => onDetachAgent(activeId ?? undefined)}
              >
                <ExternalLink className="h-3.5 w-3.5" />
                独立窗口
              </Button>
            )}
            <Button
              variant={drawerOpen ? 'secondary' : 'ghost'}
              size="xs"
              onClick={() => setDrawerOpen((v) => !v)}
            >
              <PanelRight className="h-3.5 w-3.5" />
              工作抽屉
            </Button>
          </div>
        </header>

        {/* Legacy Runs Banner if opened */}
        {legacyRunsOpen && (
          <div className="max-h-44 overflow-y-auto border-b border-[var(--divider)] bg-[var(--bg-card-elevated)] px-4 py-2.5">
            <div className="mb-1.5 flex items-center justify-between text-xs font-medium">
              <span>历史运行记录（点击在右侧证据抽屉查看）</span>
              <button
                type="button"
                onClick={() => setLegacyRunsOpen(false)}
                className="text-[var(--text-muted)] hover:text-[var(--text-primary)] cursor-pointer"
              >
                收起
              </button>
            </div>
            <div className="space-y-1">
              {legacyRuns.map((run) => (
                <button
                  key={run.id}
                  type="button"
                  onClick={async () => {
                    try {
                      const rec = await api.loadAgentRunRecord(run.id);
                      setSelectedRun(rec);
                      setDrawerOpen(true);
                      setDrawerTab('evidence');
                    } catch (e) {
                      onToast(String(e));
                    }
                  }}
                  className="flex w-full items-center justify-between gap-2 rounded-md bg-[var(--bg-card)] px-2.5 py-1.5 text-left text-xs hover:bg-[var(--surface-hover)] cursor-pointer"
                >
                  <span className="truncate font-medium">{run.question}</span>
                  <span className="shrink-0 font-mono-code text-[10px] text-[var(--text-muted)]">
                    {formatDateTime(run.created_at_ms)}
                  </span>
                </button>
              ))}
            </div>
          </div>
        )}

        {/* Turn Stream */}
        <div className="flex-1 overflow-y-auto px-6 py-5">
          <div className="mx-auto max-w-3xl space-y-5">
            {turns.length === 0 && (
              <div className="rounded-2xl border border-[var(--divider)] bg-[var(--bg-card)] p-6">
                <div className="flex items-center gap-2 text-xs text-[var(--accent-primary)]">
                  <Sparkles className="h-4 w-4" />
                  <span>程序硬锁定范围 · 只读 SQL 沙盒 · 原文证据可溯源</span>
                </div>
                <h2 className="font-serif-cjk mt-2 text-2xl font-semibold text-[var(--text-primary)]">
                  {scopeSessionObj ? `回顾「${scopeSessionObj.title}」` : '想从聊天里查证或整理什么？'}
                </h2>
                <p className="mt-1.5 text-xs text-[var(--text-secondary)]">
                  在同一会话里连续追问，管家会保留前文与你锁定的对象和日期；你也可以直接让管家列出范围内的课件、文件或链接清单。
                </p>

                {previewMessages.length > 0 && (
                  <div className="mt-4 space-y-2">
                    <div className="text-[11px] font-medium text-[var(--text-muted)]">
                      带入的原文线索（点击可回到聊天定位）
                    </div>
                    {previewMessages.slice(-3).map((pm) => (
                      <button
                        key={pm.id}
                        type="button"
                        onClick={() => onJumpToMessage(pm.source, pm.session_id, pm.id)}
                        className="w-full rounded-xl border border-[var(--divider)] bg-[var(--bg-card-elevated)]/70 px-3.5 py-2.5 text-left text-xs hover:border-[var(--accent-primary)] cursor-pointer"
                      >
                        <div className="flex items-center justify-between text-[11px] text-[var(--text-muted)]">
                          <span>{pm.is_self ? '我' : pm.sender_name}</span>
                          <span className="font-mono-code">{formatDateTime(pm.timestamp_ms)}</span>
                        </div>
                        <div className="mt-1 line-clamp-2 text-[var(--text-primary)]">
                          {pm.content}
                        </div>
                      </button>
                    ))}
                  </div>
                )}

                <div className="mt-4 flex flex-wrap gap-2">
                  {[
                    '整理这个范围最近讨论的事项，列出尚未解决的问题并附原文',
                    '列出这个范围内发送过的所有文件、课件和链接清单',
                    '总结双方近期关注的重点和时间约定，全部给出原话依据',
                  ].map((prompt) => (
                    <button
                      key={prompt}
                      type="button"
                      onClick={() => handleDraftChange(prompt)}
                      className="rounded-lg border border-[var(--divider)] bg-[var(--bg-card-elevated)] px-3 py-1.5 text-left text-xs text-[var(--text-secondary)] hover:border-[var(--accent-primary)] hover:text-[var(--text-primary)] cursor-pointer"
                    >
                      {prompt}
                    </button>
                  ))}
                </div>
              </div>
            )}

            {turns.map((turn, turnIdx) => {
              const isStreamingThis =
                activeStream &&
                activeStream.turnId === turn.id &&
                activeStream.generation === turn.generation;
              const isLatestTurn = turnIdx === turns.length - 1;
              const assistantText = isStreamingThis
                ? activeStream.text || turn.assistant_text
                : turn.assistant_text;
              const reasoningText = isStreamingThis
                ? activeStream.reasoning
                : turn.reasoning_text || '';
              const meta = completedMeta[turn.id];
              const isActivelyThinking = Boolean(
                isStreamingThis && reasoningText && !assistantText
              );
              const showReasoning =
                expandedReasoning[turn.id] !== undefined
                  ? Boolean(expandedReasoning[turn.id])
                  : isActivelyThinking;
              const traceSteps = isStreamingThis
                ? activeStream.traceSteps
                : meta?.traceSteps ?? [];
              const liveTask = isStreamingThis ? activeStream.task : undefined;
              const elapsedMs = isStreamingThis
                ? Math.max(0, nowTick - activeStream.startedAtMs)
                : meta?.durationMs ?? 0;
              const thinkingElapsedMs = isStreamingThis
                ? activeStream.thinkingStartMs
                  ? Math.max(
                      0,
                      (activeStream.thinkingEndMs ?? nowTick) - activeStream.thinkingStartMs
                    )
                  : 0
                : meta?.thinkingMs ?? 0;
              const showTrace =
                expandedTrace[turn.id] !== undefined
                  ? Boolean(expandedTrace[turn.id])
                  : Boolean(isStreamingThis);
              const inlineQuotes =
                !isStreamingThis &&
                selectedRun &&
                turn.run_id &&
                selectedRun.id === turn.run_id
                  ? selectedRun.evidence.flatMap((e) => e.verbatim_quotes || []).slice(0, 4)
                  : [];

              return (
                <div key={`${turn.id}:${turn.generation}`} className="space-y-3">
                  {/* User prompt */}
                  <div className="flex justify-end">
                    <div className="max-w-[82%] rounded-2xl bg-[var(--bubble-self)] px-4 py-2.5 text-sm text-[var(--bubble-self-text)] select-text">
                      {turn.user_text}
                    </div>
                  </div>

                  {/* Assistant Markdown Card (Antigravity-inspired Harness presentation) */}
                  <div className="rounded-2xl border border-[var(--divider)] bg-[var(--bg-card)] p-4">
                    <div className="mb-2.5 flex flex-wrap items-center justify-between gap-2 text-xs">
                      <div className="flex items-center gap-2 min-w-0">
                        <Sparkles className="h-3.5 w-3.5 shrink-0 text-[var(--accent-primary)]" />
                        <span className="font-medium text-[var(--text-primary)]">IM 管家</span>
                        {isStreamingThis ? (
                          <span className="inline-flex items-center gap-1.5 rounded-full border border-[var(--accent-primary)]/30 bg-[var(--surface-selected)]/70 px-2.5 py-0.5 text-[11px] font-medium text-[var(--accent-primary)]">
                            <span className="h-1.5 w-1.5 rounded-full bg-[var(--accent-primary)] animate-pulse" />
                            <span className="truncate max-w-[280px]">{activeStream.progress}</span>
                            <span className="font-mono-code opacity-75">
                              {formatElapsedSec(elapsedMs)}
                            </span>
                          </span>
                        ) : elapsedMs > 0 ? (
                          <span className="font-mono-code text-[11px] text-[var(--text-muted)]">
                            · 耗时 {formatElapsedSec(elapsedMs)}
                          </span>
                        ) : null}
                      </div>
                      <TurnStatusBadge status={isStreamingThis ? 'in_progress' : turn.status} />
                    </div>

                    {/* Live / Collapsible Harness Step Checklist */}
                    {(liveTask || traceSteps.length > 0) && (
                      <div className="mb-3 rounded-xl border border-[var(--divider)] bg-[var(--bg-card-elevated)]/55">
                        <button
                          type="button"
                          onClick={() =>
                            setExpandedTrace((prev) => ({
                              ...prev,
                              [turn.id]: !showTrace,
                            }))
                          }
                          className="flex w-full items-center justify-between gap-2 px-3 py-1.5 text-[11px] font-medium text-[var(--text-secondary)] hover:text-[var(--text-primary)] cursor-pointer"
                        >
                          <span className="flex items-center gap-1.5">
                            {showTrace ? (
                              <ChevronDown className="h-3.5 w-3.5" />
                            ) : (
                              <ChevronRight className="h-3.5 w-3.5" />
                            )}
                            {liveTask
                              ? `执行清单 · ${liveTask.steps.filter((s) => s.status === 'completed').length}/${liveTask.steps.length} 步`
                              : isStreamingThis
                                ? `执行轨迹 · 第 ${traceSteps.length} 阶段`
                                : `已完成 ${traceSteps.length} 步只读检索与核验`}
                          </span>
                          <span className="font-mono-code text-[10px] text-[var(--text-muted)]">
                            {showTrace ? '收起' : '展开审计'}
                          </span>
                        </button>
                        {showTrace && (
                          <div className="space-y-1 border-t border-[var(--divider)] px-3 py-2 text-[11.5px]">
                            {liveTask
                              ? liveTask.steps.map((step) => (
                                  <div
                                    key={step.index}
                                    className="flex items-center gap-2 text-[var(--text-secondary)]"
                                  >
                                    {step.status === 'completed' ? (
                                      <CheckCircle2 className="h-3.5 w-3.5 shrink-0 text-[var(--status-ok)]" />
                                    ) : step.status === 'failed' ? (
                                      <XCircle className="h-3.5 w-3.5 shrink-0 text-[var(--status-err)]" />
                                    ) : step.status === 'in_progress' ? (
                                      <span className="h-3 w-3 shrink-0 rounded-full border-2 border-[var(--accent-primary)] border-t-transparent animate-spin" />
                                    ) : (
                                      <span className="h-3 w-3 shrink-0 rounded-full border border-[var(--divider)]" />
                                    )}
                                    <span
                                      className={
                                        step.status === 'in_progress'
                                          ? 'font-medium text-[var(--text-primary)]'
                                          : ''
                                      }
                                    >
                                      {step.title}
                                    </span>
                                  </div>
                                ))
                              : traceSteps.map((step, idx) => (
                                  <div
                                    key={`${step.label}-${idx}`}
                                    className="flex items-center gap-2 text-[var(--text-secondary)]"
                                  >
                                    {step.status === 'done' ? (
                                      <CheckCircle2 className="h-3.5 w-3.5 shrink-0 text-[var(--status-ok)]" />
                                    ) : (
                                      <span className="h-3 w-3 shrink-0 rounded-full border-2 border-[var(--accent-primary)] border-t-transparent animate-spin" />
                                    )}
                                    <span
                                      className={
                                        step.status === 'running'
                                          ? 'font-medium text-[var(--text-primary)]'
                                          : ''
                                      }
                                    >
                                      {step.label}
                                    </span>
                                  </div>
                                ))}
                          </div>
                        )}
                      </div>
                    )}

                    {/* Collapsible Thinking / Reasoning Block */}
                    {reasoningText && (
                      <div className="mb-3 rounded-xl border border-[var(--divider)] bg-[var(--bg-card-elevated)]/60">
                        <button
                          type="button"
                          onClick={() =>
                            setExpandedReasoning((prev) => ({
                              ...prev,
                              [turn.id]: !showReasoning,
                            }))
                          }
                          className="flex w-full items-center justify-between gap-1.5 px-3 py-1.5 text-[11px] font-medium text-[var(--text-muted)] hover:text-[var(--text-primary)] cursor-pointer"
                        >
                          <span className="flex items-center gap-1.5">
                            {showReasoning ? (
                              <ChevronDown className="h-3.5 w-3.5" />
                            ) : (
                              <ChevronRight className="h-3.5 w-3.5" />
                            )}
                            {isActivelyThinking
                              ? `正在深度思考${thinkingElapsedMs > 0 ? ` · ${formatElapsedSec(thinkingElapsedMs)}` : ''}…`
                              : `思考过程${thinkingElapsedMs > 0 ? `（用时 ${formatElapsedSec(thinkingElapsedMs)}）` : ''}`}
                          </span>
                          <span className="font-mono-code text-[10px]">
                            {showReasoning ? '折叠' : '展开'}
                          </span>
                        </button>
                        {showReasoning && (
                          <div className="max-h-56 overflow-y-auto border-t border-[var(--divider)] px-3 py-2 text-xs leading-relaxed whitespace-pre-wrap text-[var(--text-muted)]">
                            {reasoningText}
                          </div>
                        )}
                      </div>
                    )}

                    <div className="mosu-prose select-text">
                      {assistantText ? (
                        <ReactMarkdown remarkPlugins={[remarkGfm]}>{assistantText}</ReactMarkdown>
                      ) : isStreamingThis ? (
                        <p className="text-xs text-[var(--text-muted)]">
                          {activeStream.progress || '正在分析本地只读记录…'}
                        </p>
                      ) : (
                        <p className="text-xs text-[var(--text-muted)]">
                          {turn.error || '本轮未生成完整文本回答，可点击下方重试。'}
                        </p>
                      )}
                    </div>

                    {/* Inline clickable evidence anchor pills */}
                    {inlineQuotes.length > 0 && (
                      <div className="mt-3 space-y-1.5">
                        <div className="text-[11px] font-medium text-[var(--text-muted)]">
                          关键原文锚点（点击直接跳转聊天定位）
                        </div>
                        <div className="flex flex-wrap gap-1.5">
                          {inlineQuotes.map((q, idx) => (
                            <button
                              key={`${q.message_id}-${idx}`}
                              type="button"
                              onClick={() =>
                                onJumpToMessage(q.source, q.session_id, q.message_id)
                              }
                              className="inline-flex max-w-full items-center gap-1.5 rounded-lg border border-[var(--divider)] bg-[var(--bg-card-elevated)]/70 px-2.5 py-1 text-left text-[11px] text-[var(--text-secondary)] hover:border-[var(--accent-primary)] hover:text-[var(--text-primary)] cursor-pointer"
                            >
                              <span className="shrink-0 font-medium text-[var(--accent-primary)]">
                                {q.is_self ? '我' : maskName(q.sender_name, demoMode)}
                              </span>
                              <span className="truncate max-w-[200px]">
                                {maskContent(q.content, demoMode)}
                              </span>
                              <ArrowUpRight className="h-3 w-3 shrink-0 opacity-70" />
                            </button>
                          ))}
                        </div>
                      </div>
                    )}

                    {turn.context_notices && turn.context_notices.length > 0 && (
                      <div className="mt-3 space-y-1 rounded-lg bg-[var(--status-warn)]/10 px-3 py-2 text-[11px] text-[var(--status-warn)]">
                        {turn.context_notices.map((n, i) => (
                          <div key={i}>• {n}</div>
                        ))}
                      </div>
                    )}

                    <div className="mt-3 flex flex-wrap items-center gap-1.5 border-t border-[var(--divider)] pt-2.5">
                      {turn.run_id && (
                        <Button
                          variant="secondary"
                          size="xs"
                          onClick={async () => {
                            try {
                              const rec = await api.loadAgentRunRecord(turn.run_id!);
                              setSelectedRun(rec);
                              setDrawerOpen(true);
                              setDrawerTab('evidence');
                            } catch (e) {
                              onToast(String(e));
                            }
                          }}
                        >
                          查看完整证据与原文
                        </Button>
                      )}
                      {assistantText && (
                        <Button
                          variant="ghost"
                          size="xs"
                          onClick={async () => {
                            await navigator.clipboard.writeText(assistantText);
                            onToast('已复制管家回答');
                          }}
                        >
                          <Copy className="h-3 w-3" />
                          复制
                        </Button>
                      )}
                      {assistantText && onAppendToDiary && (
                        <Button
                          variant="ghost"
                          size="xs"
                          onClick={() => onAppendToDiary(assistantText)}
                        >
                          追加到日记
                        </Button>
                      )}
                      {!isStreamingThis &&
                        ['failed', 'stopped', 'interrupted'].includes(
                          turn.status.toLowerCase()
                        ) && (
                          <>
                            <Button
                              variant="secondary"
                              size="xs"
                              onClick={() => void handleRetry(turn, true)}
                            >
                              <RotateCcw className="h-3 w-3" />
                              从检查点继续
                            </Button>
                            <Button
                              variant="ghost"
                              size="xs"
                              onClick={() => void handleRetry(turn, false)}
                            >
                              重新运行
                            </Button>
                          </>
                        )}
                    </div>

                    {/* Smart follow-up chips on the latest completed turn */}
                    {isLatestTurn && !isStreamingThis && assistantText && (
                      <div className="mt-2.5 flex flex-wrap items-center gap-1.5 pt-1">
                        <span className="text-[10.5px] text-[var(--text-muted)]">继续追问：</span>
                        {[
                          '把未解决事项按时间线整理成待办并附原话',
                          '只列出这段讨论涉及的所有文件、课件与链接',
                          '结合上述上下文帮我拟一段得体的回复草稿',
                        ].map((chip) => (
                          <button
                            key={chip}
                            type="button"
                            onClick={() => handleDraftChange(chip)}
                            className="rounded-full border border-[var(--divider)] bg-[var(--bg-canvas)] px-2.5 py-0.5 text-[11px] text-[var(--text-secondary)] hover:border-[var(--accent-primary)] hover:text-[var(--accent-primary)] cursor-pointer"
                          >
                            {chip}
                          </button>
                        ))}
                      </div>
                    )}
                  </div>
                </div>
              );
            })}
            <div ref={messagesEndRef} />
          </div>
        </div>

        {/* Bottom Prompt Composer */}
        <footer className="border-t border-[var(--divider)] bg-[var(--bg-card)] px-5 py-3">
          <div className="mx-auto flex max-w-3xl items-end gap-2.5">
            <textarea
              rows={2}
              value={draft}
              onChange={(e) => handleDraftChange(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === 'Enter' && !e.shiftKey) {
                  e.preventDefault();
                  if (!activeStream) void handleSend();
                } else if (e.key === 'ArrowUp' && draft.trim() === '' && turns.length > 0) {
                  e.preventDefault();
                  handleDraftChange(turns[turns.length - 1].user_text);
                }
              }}
              placeholder="继续追问或整理附件…（Enter 发送，Shift+Enter 换行，空行按 ↑ 召回上一条）"
              className="max-h-36 flex-1 resize-none rounded-xl border border-[var(--divider)] bg-[var(--bg-input)] px-3.5 py-2.5 text-sm text-[var(--text-primary)] placeholder:text-[var(--text-muted)] focus:border-[var(--accent-primary)] focus:outline-none"
            />
            {activeStream ? (
              <Button variant="danger" size="md" onClick={() => void handleStop()}>
                <Square className="h-3.5 w-3.5" />
                停止
              </Button>
            ) : (
              <Button
                variant="primary"
                size="md"
                disabled={!draft.trim()}
                onClick={() => void handleSend()}
              >
                <Send className="h-3.5 w-3.5" />
                发送
              </Button>
            )}
          </div>
        </footer>
      </section>

      {/* Right Linked Inspector Drawer: overlay on narrow screens, docked on wide screens */}
      {drawerOpen && (
        <aside className="absolute right-0 top-0 bottom-0 z-30 flex w-[320px] max-w-[85vw] shrink-0 flex-col border-l border-[var(--divider)] bg-[var(--bg-card)] shadow-xl xl:static xl:w-[356px] xl:shadow-none">
          <div className="border-b border-[var(--divider)] px-3 py-2.5">
            <SubTabs
              value={drawerTab}
              onChange={setDrawerTab}
              tabs={[
                { id: 'scope', label: '范围' },
                { id: 'task', label: '任务' },
                {
                  id: 'evidence',
                  label: '证据',
                  badge: selectedRun?.evidence?.length || undefined,
                },
                {
                  id: 'attachments',
                  label: '附件',
                  badge: scopeAttachments.length || undefined,
                },
              ]}
            />
          </div>

          <div className="flex-1 overflow-y-auto p-3.5 text-xs">
            {drawerTab === 'scope' && (
              <div className="space-y-3">
                <p className="text-[11px] leading-relaxed text-[var(--text-muted)]">
                  模型无法通过工具参数突破此处设定的范围；变更后下一轮生效，同时自动使旧统计结论失效。
                </p>
                <div className="space-y-1.5">
                  <label className="font-medium text-[var(--text-secondary)]">数据平台</label>
                  <div className="flex gap-1.5">
                    {([null, 'wechat', 'qqnt'] as (SourceKind | null)[]).map((src) => (
                      <button
                        key={src ?? 'all'}
                        type="button"
                        onClick={() => {
                          setScope((prev) => ({
                            ...prev,
                            source: src,
                            session_id: src && prev.source !== src ? null : prev.session_id,
                          }));
                          setScopeDirty(true);
                        }}
                        className={`flex-1 rounded-lg border py-1.5 text-xs font-medium cursor-pointer ${
                          (scope.source ?? null) === src
                            ? 'border-[var(--accent-primary)] bg-[var(--surface-selected)] text-[var(--text-primary)]'
                            : 'border-[var(--divider)] text-[var(--text-secondary)] hover:bg-[var(--surface-hover)]'
                        }`}
                      >
                        {src === null ? '全平台' : src === 'wechat' ? '微信' : 'QQ NT'}
                      </button>
                    ))}
                  </div>
                </div>

                <div className="space-y-1.5">
                  <label className="font-medium text-[var(--text-secondary)]">限定会话</label>
                  <SessionCombobox
                    sessions={sessions}
                    value={
                      scope.source && scope.session_id
                        ? { source: scope.source as SourceKind, id: scope.session_id }
                        : null
                    }
                    onChange={(next) => {
                      setScope((prev) => ({
                        ...prev,
                        source: next ? next.source : prev.source,
                        session_id: next ? next.id : null,
                      }));
                      setScopeDirty(true);
                    }}
                    demoMode={demoMode}
                    sourceFilter={(scope.source as SourceKind | null) ?? null}
                  />
                </div>

                <div className="grid grid-cols-2 gap-2">
                  <div className="space-y-1">
                    <label className="font-medium text-[var(--text-secondary)]">开始日期</label>
                    <Input
                      type="date"
                      value={scope.start_at_ms ? formatDateKey(scope.start_at_ms) : ''}
                      onChange={(e) => {
                        setScope((prev) => ({
                          ...prev,
                          start_at_ms: parseDateStartMs(e.target.value),
                        }));
                        setScopeDirty(true);
                      }}
                    />
                  </div>
                  <div className="space-y-1">
                    <label className="font-medium text-[var(--text-secondary)]">结束日期</label>
                    <Input
                      type="date"
                      value={scope.end_at_ms ? formatDateKey(scope.end_at_ms) : ''}
                      onChange={(e) => {
                        setScope((prev) => ({
                          ...prev,
                          end_at_ms: parseDateEndMs(e.target.value),
                        }));
                        setScopeDirty(true);
                      }}
                    />
                  </div>
                </div>

                <div className="flex gap-2 pt-1">
                  <Button variant="primary" size="xs" onClick={() => void handleSaveScope()}>
                    保存范围
                  </Button>
                  <Button
                    variant="secondary"
                    size="xs"
                    onClick={() => {
                      setScope({});
                      setScopeDirty(true);
                    }}
                  >
                    重置全部数据
                  </Button>
                </div>
              </div>
            )}

            {drawerTab === 'task' && (
              <div className="space-y-4">
                {latestTask ? (
                  <div className="space-y-2.5 rounded-xl border border-[var(--divider)] bg-[var(--bg-card-elevated)]/60 p-3">
                    <div className="flex items-center justify-between">
                      <span className="font-medium text-[var(--text-primary)]">多步任务进度</span>
                      <PillBadge tone="ok">
                        {latestTask.steps.filter((s) => s.status === 'done').length} /{' '}
                        {latestTask.steps.length} 步
                      </PillBadge>
                    </div>
                    <div className="space-y-1.5">
                      {latestTask.steps.map((step) => (
                        <div
                          key={step.index}
                          className="flex items-start justify-between gap-2 rounded-lg bg-[var(--bg-card)] px-2.5 py-2"
                        >
                          <div className="flex items-start gap-2">
                            {step.status === 'done' ? (
                              <CheckCircle2 className="mt-0.5 h-3.5 w-3.5 shrink-0 text-[var(--status-ok)]" />
                            ) : step.status === 'failed' ? (
                              <XCircle className="mt-0.5 h-3.5 w-3.5 shrink-0 text-[var(--status-err)]" />
                            ) : (
                              <Clock className="mt-0.5 h-3.5 w-3.5 shrink-0 text-[var(--status-warn)]" />
                            )}
                            <div>
                              <div className="font-medium text-[var(--text-primary)]">
                                {step.index + 1}. {step.title}
                              </div>
                              {step.error && (
                                <div className="text-[11px] text-[var(--status-err)]">
                                  {step.error}
                                </div>
                              )}
                            </div>
                          </div>
                          {step.run_id && (
                            <button
                              type="button"
                              onClick={async () => {
                                const rec = await api.loadAgentRunRecord(step.run_id!);
                                setSelectedRun(rec);
                                setDrawerTab('evidence');
                              }}
                              className="shrink-0 text-[11px] text-[var(--accent-primary)] hover:underline cursor-pointer"
                            >
                              看证据
                            </button>
                          )}
                        </div>
                      ))}
                    </div>
                  </div>
                ) : (
                  <div className="rounded-xl border border-dashed border-[var(--divider)] p-4 text-center text-[var(--text-muted)]">
                    当前会话尚无多步任务记录。复杂复合问题会自动拆解步骤并保存检查点。
                  </div>
                )}

                {/* Explicit Approval Outbound Action Box */}
                <div className="space-y-2.5 rounded-xl border border-[var(--divider)] p-3">
                  <div className="flex items-center gap-1.5 font-medium text-[var(--text-primary)]">
                    <ShieldCheck className="h-3.5 w-3.5 text-[var(--status-warn)]" />
                    外部通道审批动作（iLink / OneBot）
                  </div>
                  <p className="text-[11px] text-[var(--text-muted)]">
                    严格需要人工核对对象、正文并勾选确认后才发送，绝不会由模型自动触发。
                  </p>
                  <select
                    value={actionChannel}
                    onChange={(e) =>
                      setActionChannel(e.target.value as 'i_link_we_chat' | 'one_bot_qq')
                    }
                    className="h-8 w-full rounded-lg border border-[var(--divider)] bg-[var(--bg-input)] px-2 text-xs"
                  >
                    <option value="i_link_we_chat">微信 iLink</option>
                    <option value="one_bot_qq">QQ OneBot</option>
                  </select>
                  <Input
                    value={actionTarget}
                    onChange={(e) => setActionTarget(e.target.value)}
                    placeholder="目标接收者 ID"
                  />
                  <textarea
                    rows={2}
                    value={actionText}
                    onChange={(e) => setActionText(e.target.value)}
                    placeholder="待发送正文"
                    className="w-full rounded-lg border border-[var(--divider)] bg-[var(--bg-input)] p-2 text-xs focus:border-[var(--accent-primary)] focus:outline-none"
                  />
                  <label className="flex items-center gap-2 text-[11px] text-[var(--text-secondary)] cursor-pointer">
                    <input
                      type="checkbox"
                      checked={actionApproved}
                      onChange={(e) => setActionApproved(e.target.checked)}
                      className="accent-[var(--accent-action)]"
                    />
                    我已核对目标与正文，明确授权发送此条消息
                  </label>
                  <Button
                    variant="primary"
                    size="xs"
                    disabled={
                      !actionApproved || !actionTarget.trim() || !actionText.trim() || sendingAction
                    }
                    onClick={async () => {
                      setSendingAction(true);
                      try {
                        const res = await api.executeAgentAction(
                          actionChannel,
                          actionTarget.trim(),
                          actionText.trim(),
                          null,
                          'text_only'
                        );
                        onToast(res);
                        setActionApproved(false);
                      } catch (e) {
                        onToast(String(e));
                      } finally {
                        setSendingAction(false);
                      }
                    }}
                  >
                    {sendingAction ? '正在发送…' : '经授权执行发送'}
                  </Button>
                </div>
              </div>
            )}

            {drawerTab === 'evidence' && (
              <div className="space-y-3">
                {selectedRun ? (
                  <>
                    <div className="flex items-center justify-between gap-2">
                      <span className="truncate font-medium text-[var(--text-primary)]">
                        运行 {selectedRun.id.slice(0, 12)}
                      </span>
                      <Button
                        variant="secondary"
                        size="xs"
                        onClick={async () => {
                          try {
                            const out = await api.exportAgentRunMarkdown(selectedRun.id);
                            onToast(`已导出运行记录：${out}`);
                          } catch (e) {
                            onToast(String(e));
                          }
                        }}
                      >
                        <Download className="h-3 w-3" />
                        导出 MD
                      </Button>
                    </div>
                    {selectedRun.evidence.length === 0 ? (
                      <div className="py-8 text-center text-[var(--text-muted)]">
                        本次运行没有工具证据条目
                      </div>
                    ) : (
                      selectedRun.evidence.map((ev) => (
                        <div
                          key={ev.id}
                          className="space-y-2 rounded-xl border border-[var(--divider)] bg-[var(--bg-card-elevated)]/45 p-3"
                        >
                          <div className="flex items-center justify-between gap-2">
                            <PillBadge tone="ok">{ev.tool}</PillBadge>
                            <span className="text-[10px] text-[var(--text-muted)]">
                              {ev.source}
                            </span>
                          </div>
                          <div className="font-medium text-[var(--text-primary)]">{ev.summary}</div>
                          {ev.verbatim_quotes.length > 0 && (
                            <div className="space-y-1.5 pt-1">
                              {ev.verbatim_quotes.slice(0, 12).map((q) => (
                                <button
                                  key={`${q.source}:${q.session_id}:${q.message_id}`}
                                  type="button"
                                  onClick={() =>
                                    onJumpToMessage(q.source, q.session_id, q.message_id)
                                  }
                                  className="group w-full rounded-lg border border-[var(--divider)] bg-[var(--bg-card)] p-2 text-left hover:border-[var(--accent-primary)] cursor-pointer"
                                >
                                  <div className="flex items-center justify-between text-[10px] text-[var(--text-muted)]">
                                    <span className="flex items-center gap-1">
                                      <SourceBadge source={q.source} compact />
                                      <span>{q.is_self ? '我' : q.sender_name}</span>
                                    </span>
                                    <span className="inline-flex items-center gap-0.5 text-[var(--accent-primary)]">
                                      {formatDateTime(q.timestamp_ms)}
                                      <ArrowUpRight className="h-3 w-3" />
                                    </span>
                                  </div>
                                  <div className="mt-1 line-clamp-3 text-[11px] text-[var(--text-secondary)]">
                                    {q.content}
                                  </div>
                                </button>
                              ))}
                            </div>
                          )}
                        </div>
                      ))
                    )}
                  </>
                ) : (
                  <div className="py-10 text-center text-[var(--text-muted)]">
                    点击任意已完成轮次的「查看证据与原文」，即可在此核对每条原话并一键回跳聊天定位。
                  </div>
                )}
              </div>
            )}

            {drawerTab === 'attachments' && (
              <div className="space-y-3">
                <div className="flex items-center justify-between gap-2">
                  <span className="text-[var(--text-muted)]">
                    当前范围共 {scopeAttachments.length} 项附件/链接
                  </span>
                  <Button
                    variant="primary"
                    size="xs"
                    disabled={scopeAttachments.every((a) => a.status !== 'verified')}
                    onClick={() => setCopyDialogOpen(true)}
                  >
                    <FolderArchive className="h-3 w-3" />
                    确认整理复制
                  </Button>
                </div>
                {loadingScopeAttachments ? (
                  <div className="py-8 text-center text-[var(--text-muted)]">
                    正在核对当前范围附件…
                  </div>
                ) : scopeAttachments.length === 0 ? (
                  <div className="py-8 text-center text-[var(--text-muted)]">
                    当前锁定范围内未发现文件、图片、视频或链接
                  </div>
                ) : (
                  <div className="space-y-2">
                    {scopeAttachments.map((item) => (
                      <div
                        key={item.entry_id}
                        className="rounded-lg border border-[var(--divider)] bg-[var(--bg-card)] p-2.5"
                      >
                        <div className="flex items-start justify-between gap-2">
                          <span className="truncate font-medium text-[var(--text-primary)]">
                            {item.name}
                          </span>
                          <PillBadge
                            tone={
                              item.status === 'verified'
                                ? 'ok'
                                : item.status === 'link'
                                  ? 'qq'
                                  : item.status === 'uncertain'
                                    ? 'warn'
                                    : 'neutral'
                            }
                          >
                            {item.status === 'verified'
                              ? '已核对'
                              : item.status === 'link'
                                ? '链接'
                                : item.status === 'uncertain'
                                  ? '不确定'
                                  : '待下载'}
                          </PillBadge>
                        </div>
                        <div className="mt-1 flex items-center justify-between text-[10px] text-[var(--text-muted)]">
                          <span>
                            {item.session_title} · {item.is_self ? '我' : item.sender_name}
                          </span>
                          <button
                            type="button"
                            onClick={() =>
                              onJumpToMessage(item.source, item.session_id, item.message_id)
                            }
                            className="text-[var(--accent-primary)] hover:underline cursor-pointer"
                          >
                            回原消息
                          </button>
                        </div>
                      </div>
                    ))}
                  </div>
                )}
              </div>
            )}
          </div>
        </aside>
      )}

      <AttachmentCopyDialog
        open={copyDialogOpen}
        onClose={() => setCopyDialogOpen(false)}
        entries={scopeAttachments}
        defaultDir={defaultExportDir}
        onCopied={(r) => onToast(`已整理复制 ${r.copied_count} 个文件到 ${r.target_dir}`)}
      />
    </div>
  );
}

function TurnStatusBadge({ status }: { status: string }) {
  const s = status.toLowerCase();
  if (s === 'completed') return <PillBadge tone="ok">已完成</PillBadge>;
  if (s === 'in_progress' || s === 'inprogress') return <PillBadge tone="warn">生成中</PillBadge>;
  if (s === 'failed') return <PillBadge tone="err">失败</PillBadge>;
  if (s === 'interrupted') return <PillBadge tone="warn">中断待续</PillBadge>;
  return <PillBadge tone="neutral">已停止</PillBadge>;
}
