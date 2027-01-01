import type { SourceKind } from '@/types/mosu';

export function formatCount(n: number): string {
  return n.toLocaleString('zh-CN');
}

export function formatBytes(bytes?: number | null): string {
  if (bytes == null || Number.isNaN(bytes)) return '未知大小';
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}

export function formatDateTime(tsMs?: number | null): string {
  if (!tsMs) return '—';
  const d = new Date(tsMs);
  if (Number.isNaN(d.getTime())) return '—';
  const y = d.getFullYear();
  const m = String(d.getMonth() + 1).padStart(2, '0');
  const day = String(d.getDate()).padStart(2, '0');
  const hh = String(d.getHours()).padStart(2, '0');
  const mm = String(d.getMinutes()).padStart(2, '0');
  return `${y}-${m}-${day} ${hh}:${mm}`;
}

export function formatShortTime(tsMs?: number | null): string {
  if (!tsMs) return '';
  const d = new Date(tsMs);
  const now = new Date();
  const hh = String(d.getHours()).padStart(2, '0');
  const mm = String(d.getMinutes()).padStart(2, '0');
  if (
    d.getFullYear() === now.getFullYear() &&
    d.getMonth() === now.getMonth() &&
    d.getDate() === now.getDate()
  ) {
    return `${hh}:${mm}`;
  }
  const m = String(d.getMonth() + 1).padStart(2, '0');
  const day = String(d.getDate()).padStart(2, '0');
  if (d.getFullYear() === now.getFullYear()) {
    return `${m}-${day} ${hh}:${mm}`;
  }
  return `${d.getFullYear()}-${m}-${day}`;
}

export function formatDateKey(tsMs: number): string {
  const d = new Date(tsMs);
  const y = d.getFullYear();
  const m = String(d.getMonth() + 1).padStart(2, '0');
  const day = String(d.getDate()).padStart(2, '0');
  return `${y}-${m}-${day}`;
}

export function todayDateKey(): string {
  return formatDateKey(Date.now());
}

export function parseDateStartMs(dateStr: string): number | null {
  const trimmed = dateStr.trim();
  if (!/^\d{4}-\d{2}-\d{2}$/.test(trimmed)) return null;
  const d = new Date(`${trimmed}T00:00:00`);
  return Number.isNaN(d.getTime()) ? null : d.getTime();
}

export function parseDateEndMs(dateStr: string): number | null {
  const start = parseDateStartMs(dateStr);
  if (start === null) return null;
  const next = new Date(start);
  next.setDate(next.getDate() + 1);
  next.setHours(0, 0, 0, 0);
  return next.getTime() - 1;
}

export function sourceLabel(source: SourceKind | string | null | undefined): string {
  if (source === 'wechat') return '微信';
  if (source === 'qqnt') return 'QQ NT';
  return '全平台';
}

export function avatarInitial(name: string): string {
  const clean = name.trim();
  if (!clean) return '墨';
  return Array.from(clean)[0];
}

export function extractUrls(text: string): string[] {
  const matches = text.match(/https?:\/\/[^\s"'<>)\]]+/g);
  return matches ? Array.from(new Set(matches)) : [];
}

export function diaryTargetDate(scope: { start_at_ms?: number | null; end_at_ms?: number | null }) {
  const { start_at_ms: start, end_at_ms: end } = scope;
  return start != null && end != null && formatDateKey(start) === formatDateKey(end)
    ? formatDateKey(start)
    : todayDateKey();
}
