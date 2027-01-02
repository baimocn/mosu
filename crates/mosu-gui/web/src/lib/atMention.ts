import type { Session, SourceKind } from '../types/mosu.ts';
import type { PiWorkspaceRegistry } from './piAccess.ts';

export type AtTimePreset = 'today' | '7d' | '30d';

export const AT_TIME_PRESETS: Array<{ id: AtTimePreset; label: string }> = [
  { id: 'today', label: '今天' },
  { id: '7d', label: '近 7 天' },
  { id: '30d', label: '近 30 天' },
];

export type AtMentionMatch = {
  start: number;
  end: number;
  query: string;
};

export type AtMentionItem =
  | {
      key: string;
      kind: 'session';
      source: SourceKind;
      sessionId: string;
      title: string;
      meta: string;
    }
  | {
      key: string;
      kind: 'workspace';
      path: string;
      title: string;
      meta: string;
    }
  | {
      key: string;
      kind: 'time';
      preset: AtTimePreset;
      title: string;
      meta: string;
    }
  | {
      key: string;
      kind: 'pick_file' | 'pick_directory';
      title: string;
      meta: string;
    };

const VALID_PREFIX_RE = /[\s,.;:!?()[\]{}，。、：；！？（）【】「」『』]/;
const MAX_MENTION_QUERY_LEN = 40;

function sourceText(source: SourceKind): string {
  return source === 'qqnt' ? 'QQ' : '微信';
}

/**
 * Detect an active `@query` mention token ending at `caret`.
 * Rejects email-like tokens (`user@host`) and tokens containing whitespace/newlines.
 */
export function findAtMention(text: string, caret: number): AtMentionMatch | null {
  if (!text || caret <= 0 || caret > text.length) return null;
  const before = text.slice(0, caret);
  const atIndex = before.lastIndexOf('@');
  if (atIndex < 0) return null;
  if (atIndex > 0 && !VALID_PREFIX_RE.test(before[atIndex - 1])) {
    return null;
  }
  const query = before.slice(atIndex + 1);
  if (query.length > MAX_MENTION_QUERY_LEN) return null;
  if (/[\s\r\n@]/.test(query)) return null;
  return { start: atIndex, end: caret, query };
}

/**
 * Remove the matched `@query` token cleanly once a context chip is attached,
 * preserving surrounding user text and returning the new caret offset.
 */
export function stripAtMention(
  text: string,
  match: AtMentionMatch
): { nextText: string; nextCaret: number } {
  const before = text.slice(0, match.start);
  const after = text.slice(match.end);
  if (before.endsWith(' ') && after.startsWith(' ')) {
    const nextText = `${before}${after.slice(1)}`;
    return { nextText, nextCaret: before.length };
  }
  const nextText = `${before}${after}`;
  return { nextText, nextCaret: before.length };
}

export function buildAtMentionItems({
  query,
  sessions,
  displayName,
  registry,
  sessionLimit = 24,
}: {
  query: string;
  sessions: Session[];
  displayName?: (title: string) => string;
  registry: PiWorkspaceRegistry | null;
  sessionLimit?: number;
}): AtMentionItem[] {
  const q = query.trim().toLowerCase();
  const items: AtMentionItem[] = [];

  // 1. Chat sessions (distinguishing WeChat vs QQ same-name sessions)
  let sessionCount = 0;
  for (const s of sessions) {
    if (sessionCount >= sessionLimit) break;
    const display = displayName ? displayName(s.title) : s.title;
    if (
      !q ||
      display.toLowerCase().includes(q) ||
      s.title.toLowerCase().includes(q) ||
      s.id.toLowerCase().includes(q) ||
      sourceText(s.source).toLowerCase().includes(q)
    ) {
      items.push({
        key: `session:${s.source}:${s.id}`,
        kind: 'session',
        source: s.source,
        sessionId: s.id,
        title: display,
        meta: `${s.message_count} 条`,
      });
      sessionCount += 1;
    }
  }

  // 2. Saved Pi workspaces
  for (const w of registry?.workspaces ?? []) {
    const tail = w.path.split(/[\\/]/).filter(Boolean).at(-1) || w.path;
    if (
      !q ||
      w.path.toLowerCase().includes(q) ||
      tail.toLowerCase().includes(q) ||
      '工作空间'.includes(q) ||
      'workspace'.includes(q)
    ) {
      items.push({
        key: `workspace:${w.id}`,
        kind: 'workspace',
        path: w.path,
        title: tail,
        meta: w.path,
      });
    }
  }

  // 3. Time presets
  for (const preset of AT_TIME_PRESETS) {
    if (
      !q ||
      preset.label.toLowerCase().includes(q) ||
      preset.id.includes(q) ||
      '时间'.includes(q)
    ) {
      items.push({
        key: `time:${preset.id}`,
        kind: 'time',
        preset: preset.id,
        title: preset.label,
        meta: '时间范围',
      });
    }
  }

  // 4. Native file / directory pickers
  if (!q || '文件'.includes(q) || 'file'.includes(q) || '本机'.includes(q)) {
    items.push({
      key: 'action:pick_file',
      kind: 'pick_file',
      title: '选择本机文件',
      meta: '只读',
    });
  }
  if (
    !q ||
    '目录'.includes(q) ||
    '文件夹'.includes(q) ||
    'dir'.includes(q) ||
    'folder'.includes(q) ||
    '本机'.includes(q)
  ) {
    items.push({
      key: 'action:pick_directory',
      kind: 'pick_directory',
      title: '选择本机目录',
      meta: '询问修改',
    });
  }

  return items;
}
