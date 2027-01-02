export type ArtifactStatus = 'draft' | 'saved' | 'analysis';
export type ArtifactKind = 'write' | 'edit' | 'reply';

export interface ArtifactItem {
  id: string;
  conversationId: string;
  title: string;
  path?: string;
  kind: ArtifactKind;
  status: ArtifactStatus;
  oldText?: string;
  content: string;
  updatedAtMs: number;
  approvalRequestId?: string;
}

export interface ChecklistItem {
  id: string;
  lineIndex: number;
  text: string;
  checked: boolean;
}

export interface TimelineNode {
  id: string;
  time: string;
  title: string;
  detail: string;
}

export interface DiffLine {
  type: 'same' | 'remove' | 'add';
  text: string;
}

export function artifactTitleFromPath(path: string): string {
  const parts = path.split(/[\\/]/).filter(Boolean);
  return parts[parts.length - 1] || path || '未命名成果';
}

const CHECKLIST_RE = /^\s*(?:[-*+]|\d+\.)\s+\[([ xX])\]\s+(.+?)\s*$/;

export function extractChecklists(markdown: string): ChecklistItem[] {
  if (!markdown) return [];
  const items: ChecklistItem[] = [];
  const lines = markdown.split(/\r?\n/);
  lines.forEach((line, lineIndex) => {
    const m = CHECKLIST_RE.exec(line);
    if (!m) return;
    items.push({
      id: `chk_${lineIndex}`,
      lineIndex,
      checked: m[1].toLowerCase() === 'x',
      text: m[2],
    });
  });
  return items;
}

const TIMELINE_PATTERNS = [
  /^\s*(?:[-*+]\s+)?\*{0,2}((?:20\d{2}[-年/])?\d{1,2}[-月/]\d{1,2}日?(?:\s+\d{1,2}:\d{2})?)\*{0,2}\s*[:：\-—·]?\s*(.+)$/,
  /^\s*(?:[-*+]\s+)?\*{0,2}((?:周[一二三四五六日天]|星期[一二三四五六日天]|今天|昨天|明天)?\s*\d{1,2}:\d{2})\*{0,2}\s*[:：\-—·]?\s*(.+)$/,
];

export function extractTimelineNodes(markdown: string): TimelineNode[] {
  if (!markdown) return [];
  const nodes: TimelineNode[] = [];
  const lines = markdown.split(/\r?\n/);
  for (let i = 0; i < lines.length; i += 1) {
    const raw = lines[i].trim();
    if (!raw || raw.startsWith('#')) continue;
    for (const re of TIMELINE_PATTERNS) {
      const m = re.exec(raw);
      if (m) {
        const time = m[1].trim();
        const rest = m[2].replace(/\*{2}/g, '').trim();
        if (!rest) break;
        const splitIdx = rest.search(/[，。；：,;]/);
        const title = splitIdx > 0 && splitIdx <= 28 ? rest.slice(0, splitIdx).trim() : rest;
        const detail =
          splitIdx > 0 && splitIdx <= 28 ? rest.slice(splitIdx + 1).trim() : '';
        nodes.push({
          id: `tl_${i}`,
          time,
          title,
          detail,
        });
        break;
      }
    }
    if (nodes.length >= 40) break;
  }
  return nodes;
}

/**
 * Compact LCS line diff capped so large drafts render instantaneously.
 */
export function computeLineDiff(oldText: string, newText: string, maxLines = 240): DiffLine[] {
  const a = oldText ? oldText.split(/\r?\n/) : [];
  const b = newText ? newText.split(/\r?\n/) : [];
  if (a.length === 0) return b.slice(0, maxLines).map((text) => ({ type: 'add', text }));
  if (b.length === 0) return a.slice(0, maxLines).map((text) => ({ type: 'remove', text }));

  if (a.length * b.length > 40_000) {
    const out: DiffLine[] = [];
    for (const text of a.slice(0, Math.floor(maxLines / 2))) out.push({ type: 'remove', text });
    for (const text of b.slice(0, Math.floor(maxLines / 2))) out.push({ type: 'add', text });
    return out;
  }

  const m = a.length;
  const n = b.length;
  const dp: number[][] = Array.from({ length: m + 1 }, () => new Array<number>(n + 1).fill(0));
  for (let i = m - 1; i >= 0; i -= 1) {
    for (let j = n - 1; j >= 0; j -= 1) {
      if (a[i] === b[j]) dp[i][j] = dp[i + 1][j + 1] + 1;
      else dp[i][j] = Math.max(dp[i + 1][j], dp[i][j + 1]);
    }
  }

  const result: DiffLine[] = [];
  let i = 0;
  let j = 0;
  while (i < m && j < n && result.length < maxLines) {
    if (a[i] === b[j]) {
      result.push({ type: 'same', text: a[i] });
      i += 1;
      j += 1;
    } else if (dp[i + 1][j] >= dp[i][j + 1]) {
      result.push({ type: 'remove', text: a[i] });
      i += 1;
    } else {
      result.push({ type: 'add', text: b[j] });
      j += 1;
    }
  }
  while (i < m && result.length < maxLines) {
    result.push({ type: 'remove', text: a[i] });
    i += 1;
  }
  while (j < n && result.length < maxLines) {
    result.push({ type: 'add', text: b[j] });
    j += 1;
  }
  return result;
}

export function hasStructuredArtifact(markdown: string): boolean {
  const trimmed = markdown.trim();
  if (trimmed.length >= 180) return true;
  if (/^#{1,3}\s+/m.test(trimmed)) return true;
  if (extractChecklists(trimmed).length >= 2) return true;
  if (extractTimelineNodes(trimmed).length >= 2) return true;
  return false;
}

export function buildArtifactFromTurn(
  conversationId: string,
  turnId: string,
  titleHint: string,
  markdown: string,
  updatedAtMs: number
): ArtifactItem {
  const headingMatch = /^#{1,3}\s+(.+)$/m.exec(markdown);
  const title = headingMatch?.[1]?.trim() || titleHint.slice(0, 28) || '回答整理';
  return {
    id: `turn_art_${turnId}`,
    conversationId,
    title,
    kind: 'reply',
    status: 'analysis',
    content: markdown,
    updatedAtMs,
  };
}
