import { useEffect, useState } from 'react';
import { ArrowUpRight, Calendar, Search, X } from 'lucide-react';
import type { MessageKind, SearchResult, Session, SourceKind } from '@/types/mosu';
import { api } from '@/lib/ipc';
import { formatDateTime, parseDateEndMs, parseDateStartMs } from '@/lib/format';
import { maskContent, maskName } from '@/lib/demo';
import { Button, Input, PillBadge, SessionCombobox, SourceBadge } from '@/components/ui';

export function SearchModal({
  open,
  onClose,
  sessions,
  demoMode,
  initialSession,
  onJumpToMessage,
}: {
  open: boolean;
  onClose: () => void;
  sessions: Session[];
  demoMode: boolean;
  initialSession?: { source: SourceKind; id: string } | null;
  onJumpToMessage: (source: SourceKind, sessionId: string, messageId: string) => void;
}) {
  const [keyword, setKeyword] = useState('');
  const [source, setSource] = useState<SourceKind | null>(initialSession?.source ?? null);
  const [session, setSession] = useState<{ source: SourceKind; id: string } | null>(
    initialSession ?? null
  );
  const [kindFilter, setKindFilter] = useState<'all' | 'text' | 'file' | 'image' | 'voice'>('all');
  const [startDate, setStartDate] = useState('');
  const [endDate, setEndDate] = useState('');
  const [result, setResult] = useState<SearchResult | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (open) {
      setSession(initialSession ?? null);
      setSource(initialSession?.source ?? null);
    }
  }, [open, initialSession]);

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onClose();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [open, onClose]);

  const runSearch = async (offset = 0) => {
    setLoading(true);
    setError(null);
    try {
      const kinds: MessageKind[] = kindFilter === 'all' ? [] : [kindFilter];
      const res = await api.searchMessages({
        keyword: keyword.trim(),
        source: session ? session.source : source,
        session_id: session ? session.id : null,
        start_ts_ms: parseDateStartMs(startDate),
        end_ts_ms: parseDateEndMs(endDate),
        kinds,
        limit: 50,
        offset,
      });
      setResult(res);
    } catch (e) {
      setError(String(e));
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    if (!open) return;
    const timer = setTimeout(() => {
      void runSearch(0);
    }, 180);
    return () => clearTimeout(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, keyword, source, session, kindFilter, startDate, endDate]);

  if (!open) return null;

  const sessionMap = new Map(sessions.map((s) => [`${s.source}:${s.id}`, s.title]));

  return (
    <div
      className="fixed inset-0 z-50 flex items-start justify-center bg-black/45 px-4 pt-[7vh]"
      onClick={onClose}
    >
      <div
        className="flex max-h-[82vh] w-full max-w-3xl flex-col overflow-hidden rounded-xl border border-[var(--divider)] bg-[var(--bg-card)]"
        style={{ boxShadow: 'var(--shadow-popover)' }}
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center gap-2.5 border-b border-[var(--divider)] px-4 py-3">
          <Search className="h-4 w-4 shrink-0 text-[var(--accent-primary)]" />
          <input
            autoFocus
            value={keyword}
            onChange={(e) => setKeyword(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter') void runSearch(0);
            }}
            placeholder={
              session
                ? '在当前会话中全文检索…（点下方清除可扩至全库）'
                : '跨微信与 QQ NT 全文检索消息、发送者或文件名…'
            }
            className="w-full bg-transparent text-sm text-[var(--text-primary)] placeholder:text-[var(--text-muted)] focus:outline-none"
          />
          {session && (
            <Button
              variant="ghost"
              size="xs"
              onClick={() => {
                setSession(null);
                setSource(null);
              }}
            >
              扩至全库
            </Button>
          )}
          <button
            type="button"
            onClick={onClose}
            className="rounded-md p-1 text-[var(--text-muted)] hover:bg-[var(--surface-hover)] cursor-pointer"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="flex flex-wrap items-center gap-2 border-b border-[var(--divider)] bg-[var(--bg-card-elevated)]/55 px-4 py-2.5 text-xs">
          <div className="inline-flex rounded-lg border border-[var(--divider)] bg-[var(--bg-card)] p-0.5">
            {([null, 'wechat', 'qqnt'] as (SourceKind | null)[]).map((src) => (
              <button
                key={src ?? 'all'}
                type="button"
                onClick={() => {
                  setSource(src);
                  if (src && session && session.source !== src) setSession(null);
                }}
                className={`rounded-md px-2 py-1 text-[11px] font-medium cursor-pointer ${
                  source === src
                    ? 'bg-[var(--surface-selected)] text-[var(--text-primary)]'
                    : 'text-[var(--text-muted)] hover:text-[var(--text-primary)]'
                }`}
              >
                {src === null ? '全部平台' : src === 'wechat' ? '微信' : 'QQ NT'}
              </button>
            ))}
          </div>

          <SessionCombobox
            sessions={sessions}
            value={session}
            onChange={(next) => {
              setSession(next);
              if (next) setSource(next.source);
            }}
            demoMode={demoMode}
            sourceFilter={source}
            placeholder="限定会话（默认全库）"
          />

          <select
            value={kindFilter}
            onChange={(e) => setKindFilter(e.target.value as typeof kindFilter)}
            className="h-8 rounded-lg border border-[var(--divider)] bg-[var(--bg-input)] px-2 text-xs text-[var(--text-primary)] focus:border-[var(--accent-primary)] focus:outline-none"
          >
            <option value="all">全部类型</option>
            <option value="text">文字</option>
            <option value="file">文件</option>
            <option value="image">图片</option>
            <option value="voice">语音</option>
          </select>

          <div className="flex items-center gap-1.5">
            <Calendar className="h-3.5 w-3.5 text-[var(--text-muted)]" />
            <Input
              type="date"
              value={startDate}
              onChange={(e) => setStartDate(e.target.value)}
              className="w-[130px] text-xs"
            />
            <span className="text-[var(--text-muted)]">至</span>
            <Input
              type="date"
              value={endDate}
              onChange={(e) => setEndDate(e.target.value)}
              className="w-[130px] text-xs"
            />
          </div>
        </div>

        <div className="flex items-center justify-between border-b border-[var(--divider)] px-4 py-1.5 text-[11px] text-[var(--text-muted)]">
          <span>
            {loading
              ? '正在检索…'
              : result
                ? `命中 ${result.total.toLocaleString('zh-CN')} 条（当前展示第 ${
                    result.offset + 1
                  }–${result.offset + result.hits.length} 条）`
                : '输入关键词或筛选条件开始检索'}
          </span>
          {result && result.total > result.limit && (
            <div className="flex items-center gap-1.5">
              <Button
                variant="ghost"
                size="xs"
                disabled={result.offset === 0 || loading}
                onClick={() => void runSearch(Math.max(0, result.offset - result.limit))}
              >
                上一页
              </Button>
              <Button
                variant="ghost"
                size="xs"
                disabled={!result.truncated || loading}
                onClick={() => void runSearch(result.offset + result.limit)}
              >
                下一页
              </Button>
            </div>
          )}
        </div>

        <div className="flex-1 overflow-y-auto divide-y divide-[var(--divider)]">
          {error && (
            <div className="p-4 text-xs text-[var(--status-err)]">{error}</div>
          )}
          {result && result.hits.length === 0 && !loading && (
            <div className="py-12 text-center text-sm text-[var(--text-muted)]">
              没有找到匹配的消息记录，试试放宽日期或切换到全库检索。
            </div>
          )}
          {result?.hits.map((hit) => {
            const m = hit.message;
            const title = sessionMap.get(`${m.source}:${m.session_id}`) || m.session_id;
            return (
              <button
                key={`${m.source}:${m.session_id}:${m.id}`}
                type="button"
                onClick={() => {
                  onJumpToMessage(m.source, m.session_id, m.id);
                  onClose();
                }}
                className="group flex w-full flex-col gap-1 px-4 py-3 text-left transition-colors hover:bg-[var(--surface-hover)] cursor-pointer"
              >
                <div className="flex items-center justify-between gap-2 text-xs">
                  <div className="flex items-center gap-1.5 min-w-0">
                    <SourceBadge source={m.source} compact />
                    <span className="truncate font-medium text-[var(--text-primary)]">
                      {maskName(title, demoMode)}
                    </span>
                    <span className="text-[var(--text-muted)]">·</span>
                    <span className="truncate text-[var(--text-secondary)]">
                      {m.is_self ? '我' : maskName(m.sender_name, demoMode)}
                    </span>
                  </div>
                  <div className="flex shrink-0 items-center gap-2 text-[11px] text-[var(--text-muted)]">
                    <span>{formatDateTime(m.timestamp_ms)}</span>
                    <span className="inline-flex items-center gap-0.5 text-[var(--accent-primary)] opacity-0 transition-opacity group-hover:opacity-100">
                      回到原文
                      <ArrowUpRight className="h-3 w-3" />
                    </span>
                  </div>
                </div>
                <div className="line-clamp-2 text-[13px] text-[var(--text-secondary)]">
                  {highlightText(maskContent(m.content, demoMode), keyword.trim())}
                </div>
              </button>
            );
          })}
        </div>
      </div>
    </div>
  );
}

function highlightText(text: string, kw: string): React.ReactNode {
  if (!kw) return text;
  const escaped = kw.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  const parts = text.split(new RegExp(`(${escaped})`, 'gi'));
  return parts.map((part, i) =>
    part.toLowerCase() === kw.toLowerCase() ? (
      <mark
        key={i}
        className="rounded bg-[var(--accent-primary)]/20 px-0.5 text-[var(--text-primary)]"
      >
        {part}
      </mark>
    ) : (
      <span key={i}>{part}</span>
    )
  );
}
