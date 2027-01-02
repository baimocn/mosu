import { useEffect, useMemo, useRef, useState } from 'react';
import { Clock, FileText, FolderOpen, Plus, Search, X } from 'lucide-react';
import type { Session, SourceKind } from '@/types/mosu';
import { maskName } from '@/lib/demo';
import { sourceLabel } from '@/lib/format';
import type { PiWorkspaceRegistry } from '@/lib/piAccess';
import { SourceBadge } from '@/components/ui';

export type ContextTimePreset = 'today' | '7d' | '30d';

export type ContextSelection =
  | { kind: 'session'; source: SourceKind; sessionId: string }
  | { kind: 'file'; path: string }
  | { kind: 'directory'; path: string }
  | { kind: 'workspace'; path: string }
  | { kind: 'time'; preset: ContextTimePreset; startMs: number; endMs: number };

export const CONTEXT_TIME_PRESETS: Array<{ id: ContextTimePreset; label: string; days: number }> = [
  { id: 'today', label: '今天', days: 0 },
  { id: '7d', label: '近 7 天', days: 6 },
  { id: '30d', label: '近 30 天', days: 29 },
];

export function contextTimeRange(preset: ContextTimePreset): { startMs: number; endMs: number } {
  const days = CONTEXT_TIME_PRESETS.find((item) => item.id === preset)?.days ?? 0;
  const now = new Date();
  const start = new Date(now.getFullYear(), now.getMonth(), now.getDate() - days);
  const end = new Date(now.getFullYear(), now.getMonth(), now.getDate() + 1);
  return { startMs: start.getTime(), endMs: end.getTime() - 1 };
}

/** Shared session result list for the composer context menu and future @ mentions. */
export function SessionContextList({
  sessions,
  query,
  demoMode,
  selected,
  onSelect,
  limit = 60,
}: {
  sessions: Session[];
  query: string;
  demoMode: boolean;
  selected?: { source: SourceKind; id: string } | null;
  onSelect: (session: Session) => void;
  limit?: number;
}) {
  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    return sessions
      .filter((s) => {
        if (!q) return true;
        return (
          maskName(s.title, demoMode).toLowerCase().includes(q) ||
          s.title.toLowerCase().includes(q) ||
          s.id.toLowerCase().includes(q) ||
          sourceLabel(s.source).toLowerCase().includes(q)
        );
      })
      .slice(0, limit);
  }, [sessions, query, demoMode, limit]);

  if (filtered.length === 0) {
    return <div className="pi-context-empty">未找到匹配的聊天会话</div>;
  }

  return (
    <div className="pi-context-list pi-context-sessions" role="listbox" aria-label="聊天会话">
      {filtered.map((s) => {
        const active = selected?.source === s.source && selected?.id === s.id;
        const title = maskName(s.title, demoMode);
        return (
          <button
            key={`${s.source}:${s.id}`}
            type="button"
            role="option"
            aria-selected={active}
            className={`pi-context-item${active ? ' is-selected' : ''}`}
            title={`${sourceLabel(s.source)} · ${title} · ${s.id}`}
            onClick={() => onSelect(s)}
          >
            <span className="pi-context-item-main">
              <SourceBadge source={s.source} compact />
              <span className="pi-context-item-title">{title}</span>
            </span>
            <span className="pi-context-item-meta">{s.message_count} 条</span>
          </button>
        );
      })}
    </div>
  );
}

export function ContextPicker({
  disabled,
  open,
  onOpenChange,
  sessions,
  demoMode,
  selectedSession,
  activePath,
  registry,
  onSelect,
  onPickFile,
  onPickDirectory,
}: {
  disabled: boolean;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  sessions: Session[];
  demoMode: boolean;
  selectedSession?: { source: SourceKind; id: string } | null;
  activePath?: string;
  registry: PiWorkspaceRegistry | null;
  onSelect: (selection: ContextSelection) => void;
  onPickFile: () => void;
  onPickDirectory: () => void;
}) {
  const [query, setQuery] = useState('');
  const box = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const search = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (disabled && open) onOpenChange(false);
  }, [disabled, open, onOpenChange]);

  useEffect(() => {
    if (!open) {
      setQuery('');
      return;
    }
    search.current?.focus();
    const pointer = (event: PointerEvent) => {
      if (!box.current?.contains(event.target as Node)) onOpenChange(false);
    };
    const key = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.stopPropagation();
        onOpenChange(false);
        trigger.current?.focus();
      }
    };
    document.addEventListener('pointerdown', pointer);
    document.addEventListener('keydown', key);
    return () => {
      document.removeEventListener('pointerdown', pointer);
      document.removeEventListener('keydown', key);
    };
  }, [open, onOpenChange]);

  const workspaces = useMemo(() => {
    const q = query.trim().toLowerCase();
    return (registry?.workspaces ?? []).filter((w) => !q || w.path.toLowerCase().includes(q));
  }, [registry, query]);

  const close = () => onOpenChange(false);

  return (
    <div className="pi-context" ref={box}>
      <button
        ref={trigger}
        type="button"
        className="pi-context-trigger"
        disabled={disabled}
        aria-expanded={open}
        aria-controls="pi-context-panel"
        title="添加上下文"
        onClick={() => onOpenChange(!open)}
      >
        <Plus size={16} />
        <span>上下文</span>
      </button>
      {open && (
        <div id="pi-context-panel" role="dialog" aria-label="添加上下文" className="pi-context-panel">
          <div className="pi-context-head">
            <strong>添加上下文</strong>
            <button
              type="button"
              aria-label="关闭上下文菜单"
              onClick={() => {
                close();
                trigger.current?.focus();
              }}
            >
              <X size={16} />
            </button>
          </div>
          <div className="pi-context-search">
            <Search size={14} aria-hidden="true" />
            <input
              ref={search}
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder="搜索聊天会话或工作空间…"
              aria-label="搜索上下文"
            />
          </div>
          <div className="pi-context-body">
            <section className="pi-context-section" aria-label="时间范围">
              <div className="pi-context-label">时间范围</div>
              <div className="pi-context-chips">
                {CONTEXT_TIME_PRESETS.map((preset) => (
                  <button
                    key={preset.id}
                    type="button"
                    className="pi-context-chip"
                    onClick={() => {
                      const range = contextTimeRange(preset.id);
                      onSelect({ kind: 'time', preset: preset.id, ...range });
                      close();
                    }}
                  >
                    <Clock size={14} aria-hidden="true" />
                    <span>{preset.label}</span>
                  </button>
                ))}
              </div>
            </section>

            <section className="pi-context-section" aria-label="聊天会话">
              <div className="pi-context-label">聊天会话</div>
              <SessionContextList
                sessions={sessions}
                query={query}
                demoMode={demoMode}
                selected={selectedSession}
                onSelect={(session) => {
                  onSelect({ kind: 'session', source: session.source, sessionId: session.id });
                  close();
                }}
              />
            </section>

            <section className="pi-context-section" aria-label="本机文件与目录">
              <div className="pi-context-label">本机文件</div>
              <div className="pi-context-actions">
                <button
                  type="button"
                  className="pi-context-action"
                  onClick={() => {
                    onPickFile();
                    close();
                  }}
                >
                  <FileText size={15} aria-hidden="true" />
                  <span>选择文件</span>
                </button>
                <button
                  type="button"
                  className="pi-context-action"
                  onClick={() => {
                    onPickDirectory();
                    close();
                  }}
                >
                  <FolderOpen size={15} aria-hidden="true" />
                  <span>选择目录</span>
                </button>
              </div>
            </section>

            <section className="pi-context-section" aria-label="已授权工作空间">
              <div className="pi-context-label">已授权工作空间</div>
              {workspaces.length === 0 ? (
                <div className="pi-context-empty">暂无匹配的工作空间</div>
              ) : (
                <div className="pi-context-list">
                  {workspaces.map((w) => {
                    const active = activePath === w.path;
                    return (
                      <button
                        key={w.id}
                        type="button"
                        className={`pi-context-item${active ? ' is-selected' : ''}`}
                        title={w.path}
                        onClick={() => {
                          onSelect({ kind: 'workspace', path: w.path });
                          close();
                        }}
                      >
                        <span className="pi-context-item-main">
                          <FolderOpen size={15} aria-hidden="true" />
                          <span className="pi-context-workspace-path">{w.path}</span>
                        </span>
                      </button>
                    );
                  })}
                </div>
              )}
            </section>
          </div>
        </div>
      )}
    </div>
  );
}
