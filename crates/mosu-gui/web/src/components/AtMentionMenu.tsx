import { useEffect, useRef } from 'react';
import { AtSign, Clock, FileText, FolderOpen, X } from 'lucide-react';
import type { AtMentionItem } from '@/lib/atMention';
import { SourceBadge } from '@/components/ui';
import { sourceLabel } from '@/lib/format';

export function AtMentionMenu({
  open,
  query,
  items,
  activeIndex,
  onHover,
  onSelect,
  onClose,
}: {
  open: boolean;
  query: string;
  items: AtMentionItem[];
  activeIndex: number;
  onHover: (index: number) => void;
  onSelect: (item: AtMentionItem) => void;
  onClose: () => void;
}) {
  const panelRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;
    const pointer = (event: PointerEvent) => {
      const target = event.target as HTMLElement | null;
      if (panelRef.current?.contains(target)) return;
      if (target?.closest('.agent-input')) return;
      onClose();
    };
    document.addEventListener('pointerdown', pointer);
    return () => document.removeEventListener('pointerdown', pointer);
  }, [open, onClose]);

  useEffect(() => {
    if (!open) return;
    const active = panelRef.current?.querySelector<HTMLElement>('[data-mention-active="true"]');
    active?.scrollIntoView({ block: 'nearest' });
  }, [open, activeIndex]);

  if (!open) return null;

  return (
    <div
      ref={panelRef}
      id="pi-mention-panel"
      role="listbox"
      aria-label="引用上下文"
      className="pi-mention-panel"
    >
      <div className="pi-context-head">
        <span className="pi-mention-title">
          <AtSign size={14} aria-hidden="true" />
          <strong>引用上下文</strong>
          {query && <span className="pi-mention-query">@{query}</span>}
        </span>
        <button
          type="button"
          aria-label="关闭引用列表"
          onMouseDown={(e) => e.preventDefault()}
          onClick={onClose}
        >
          <X size={16} />
        </button>
      </div>
      <div className="pi-context-body pi-mention-body">
        {items.length === 0 ? (
          <div className="pi-context-empty">未找到匹配的会话、工作空间或文件项</div>
        ) : (
          <div className="pi-context-list">
            {items.map((item, idx) => {
              const isActive = idx === activeIndex;
              return (
                <button
                  key={item.key}
                  type="button"
                  role="option"
                  aria-selected={isActive}
                  data-mention-active={isActive ? 'true' : 'false'}
                  className={`pi-context-item${isActive ? ' is-selected' : ''}`}
                  title={
                    item.kind === 'session'
                      ? `${sourceLabel(item.source)} · ${item.title} · ${item.sessionId}`
                      : item.kind === 'workspace'
                        ? item.path
                        : item.title
                  }
                  onMouseEnter={() => onHover(idx)}
                  onMouseDown={(e) => {
                    // Keep textarea focus intact while selecting via mouse.
                    e.preventDefault();
                  }}
                  onClick={() => onSelect(item)}
                >
                  <span className="pi-context-item-main">
                    {item.kind === 'session' ? (
                      <SourceBadge source={item.source} compact />
                    ) : item.kind === 'time' ? (
                      <Clock size={14} aria-hidden="true" />
                    ) : item.kind === 'pick_file' ? (
                      <FileText size={14} aria-hidden="true" />
                    ) : (
                      <FolderOpen size={14} aria-hidden="true" />
                    )}
                    <span className="pi-context-item-title">{item.title}</span>
                  </span>
                  <span
                    className={
                      item.kind === 'workspace'
                        ? 'pi-context-workspace-path pi-mention-meta'
                        : 'pi-context-item-meta'
                    }
                  >
                    {item.meta}
                  </span>
                </button>
              );
            })}
          </div>
        )}
      </div>
      <div className="pi-mention-foot" aria-hidden="true">
        <span>↑↓ 选择</span>
        <span>Enter / Tab 确认</span>
        <span>Esc 关闭</span>
      </div>
    </div>
  );
}
