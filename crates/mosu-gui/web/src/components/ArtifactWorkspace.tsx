import { useEffect, useMemo, useRef, useState } from 'react';
import ReactMarkdown from 'react-markdown';
import remarkGfm from 'remark-gfm';
import {
  ArrowLeft,
  CheckSquare,
  Clock,
  FileDiff,
  FileText,
  Quote,
  X,
} from 'lucide-react';
import {
  computeLineDiff,
  extractChecklists,
  extractTimelineNodes,
  type ArtifactItem,
} from '@/lib/artifact';
import { CopyActionButton } from '@/components/ui';

type ArtifactTab = 'document' | 'diff' | 'timeline' | 'checklist';

export function ArtifactWorkspace({
  artifact,
  modal,
  checkedIds,
  pendingApproval,
  onToggleCheck,
  onClose,
  onQuote,
  onApprove,
  onDeny,
  onCopyNotice,
}: {
  artifact: ArtifactItem | null;
  modal: boolean;
  checkedIds: Record<string, boolean>;
  pendingApproval?: boolean;
  onToggleCheck: (itemId: string, defaultChecked: boolean) => void;
  onClose: () => void;
  onQuote: (snippet: string) => void;
  onApprove?: () => void;
  onDeny?: () => void;
  onCopyNotice?: () => void;
}) {
  const closeRef = useRef<HTMLButtonElement>(null);
  const checklist = useMemo(
    () => (artifact ? extractChecklists(artifact.content) : []),
    [artifact]
  );
  const timeline = useMemo(
    () => (artifact ? extractTimelineNodes(artifact.content) : []),
    [artifact]
  );
  const hasDiff = Boolean(artifact && artifact.oldText !== undefined);
  const diffLines = useMemo(
    () =>
      artifact && artifact.oldText !== undefined
        ? computeLineDiff(artifact.oldText, artifact.content)
        : [],
    [artifact]
  );

  const defaultTab: ArtifactTab = hasDiff
    ? 'diff'
    : timeline.length >= 2
      ? 'timeline'
      : 'document';
  const [tab, setTab] = useState<ArtifactTab>(defaultTab);

  useEffect(() => {
    setTab(defaultTab);
  }, [artifact?.id, defaultTab]);

  useEffect(() => {
    if (!artifact || !modal) return;
    closeRef.current?.focus();
  }, [artifact, modal]);

  useEffect(() => {
    if (!artifact) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault();
        event.stopPropagation();
        onClose();
      }
    };
    document.addEventListener('keydown', onKey);
    return () => document.removeEventListener('keydown', onKey);
  }, [artifact, onClose]);

  const syncedDocumentMarkdown = useMemo(() => {
    if (!artifact || checklist.length === 0) return artifact?.content ?? '';
    const byLine = new Map(checklist.map((item) => [item.lineIndex, item]));
    return artifact.content
      .split(/\r?\n/)
      .map((line, idx) => {
        const item = byLine.get(idx);
        if (!item) return line;
        const checked = checkedIds[item.id] !== undefined ? checkedIds[item.id] : item.checked;
        return line.replace(/\[([ xX])\]/, checked ? '[x]' : '[ ]');
      })
      .join('\n');
  }, [artifact, checklist, checkedIds]);

  if (!artifact) return null;

  const statusText =
    artifact.status === 'draft'
      ? '草稿'
      : artifact.status === 'saved'
        ? '已保存'
        : '整理';

  const checkedCount = checklist.filter((item) =>
    checkedIds[item.id] !== undefined ? checkedIds[item.id] : item.checked
  ).length;

  const panel = (
    <aside
      className={`artifact-workspace${modal ? ' is-modal' : ' is-docked'}`}
      role={modal ? 'dialog' : 'complementary'}
      aria-modal={modal ? 'true' : undefined}
      aria-labelledby="artifact-workspace-title"
      data-status={artifact.status}
    >
      <header className="artifact-head">
        {modal && (
          <button
            type="button"
            className="artifact-icon-btn"
            aria-label="返回对话"
            onClick={onClose}
          >
            <ArrowLeft size={16} />
          </button>
        )}
        <div className="artifact-file">
          <span className="artifact-file-icon" aria-hidden="true">
            <FileText size={16} />
          </span>
          <div className="artifact-file-copy">
            <strong id="artifact-workspace-title" title={artifact.path || artifact.title}>
              {artifact.title}
            </strong>
            <small>
              <span className="artifact-status-badge" data-status={artifact.status}>
                {statusText}
              </span>
              {timeline.length >= 2 && ` · ${timeline.length} 个时间节点`}
              {checklist.length > 0 && ` · ${checkedCount}/${checklist.length} 已勾选`}
            </small>
          </div>
        </div>
        <button
          ref={closeRef}
          type="button"
          className="artifact-icon-btn"
          aria-label="关闭成果工作区"
          onClick={onClose}
        >
          <X size={16} />
        </button>
      </header>

      <div className="artifact-toolbar">
        <div className="artifact-tabs" role="tablist" aria-label="成果视图">
          <button
            type="button"
            role="tab"
            aria-selected={tab === 'document'}
            onClick={() => setTab('document')}
          >
            <FileText size={14} aria-hidden="true" />
            <span>文档</span>
          </button>
          {hasDiff && (
            <button
              type="button"
              role="tab"
              aria-selected={tab === 'diff'}
              onClick={() => setTab('diff')}
            >
              <FileDiff size={14} aria-hidden="true" />
              <span>变更</span>
            </button>
          )}
          {timeline.length >= 2 && (
            <button
              type="button"
              role="tab"
              aria-selected={tab === 'timeline'}
              onClick={() => setTab('timeline')}
            >
              <Clock size={14} aria-hidden="true" />
              <span>时间线</span>
            </button>
          )}
          {checklist.length > 0 && (
            <button
              type="button"
              role="tab"
              aria-selected={tab === 'checklist'}
              onClick={() => setTab('checklist')}
            >
              <CheckSquare size={14} aria-hidden="true" />
              <span>清单</span>
            </button>
          )}
        </div>
        <div className="artifact-actions">
          <CopyActionButton
            text={artifact.content}
            label="复制"
            copiedLabel="已复制"
            size="xs"
            onCopied={onCopyNotice}
          />
          <button
            type="button"
            className="artifact-action-btn"
            onClick={() => {
              const sel = window.getSelection()?.toString().trim();
              const refText = sel
                ? `关于「${artifact.title}」中的片段：\n> ${sel.slice(0, 240)}\n`
                : `关于「${artifact.title}」：`;
              onQuote(refText);
            }}
          >
            <Quote size={13} aria-hidden="true" />
            <span>引用</span>
          </button>
        </div>
      </div>

      <div className="artifact-paper">
        {tab === 'document' && (
          <article className="artifact-doc mosu-prose select-text">
            {artifact.path && (
              <div className="artifact-path-line" title={artifact.path}>
                {artifact.path}
              </div>
            )}
            <ReactMarkdown remarkPlugins={[remarkGfm]}>{syncedDocumentMarkdown}</ReactMarkdown>
          </article>
        )}

        {tab === 'diff' && (
          <div className="artifact-diff-view" aria-label="文件变更对比">
            {diffLines.map((line, idx) => (
              <div key={idx} className="pi-diff-line" data-kind={line.type}>
                <span>{line.type === 'add' ? '+' : line.type === 'remove' ? '-' : ' '}</span>
                <code>{line.text || ' '}</code>
              </div>
            ))}
          </div>
        )}

        {tab === 'timeline' && (
          <ol className="artifact-timeline-list">
            {timeline.map((node) => (
              <li key={node.id}>
                <time>{node.time}</time>
                <div>
                  <strong>{node.title}</strong>
                  {node.detail && <p>{node.detail}</p>}
                </div>
              </li>
            ))}
          </ol>
        )}

        {tab === 'checklist' && (
          <div className="artifact-checklist">
            <div className="artifact-checklist-meta">
              <span>{checkedCount} / {checklist.length} 已勾选</span>
            </div>
            {checklist.map((item) => {
              const checked =
                checkedIds[item.id] !== undefined ? checkedIds[item.id] : item.checked;
              return (
                <label key={item.id} className="artifact-check-row">
                  <input
                    type="checkbox"
                    checked={checked}
                    onChange={() => onToggleCheck(item.id, item.checked)}
                  />
                  <span className={checked ? 'is-checked' : ''}>{item.text}</span>
                </label>
              );
            })}
          </div>
        )}
      </div>

      {pendingApproval && onApprove && onDeny && (
        <footer className="artifact-footer">
          <small>待确认草稿 · 尚未写入磁盘</small>
          <div className="pi-approval-decision">
            <button type="button" className="pi-approval-deny" onClick={onDeny}>
              暂不写入
            </button>
            <button type="button" className="pi-approval-allow" onClick={onApprove}>
              仅允许这一次
            </button>
          </div>
        </footer>
      )}
    </aside>
  );

  if (!modal) return panel;
  return (
    <div className="artifact-modal-backdrop" role="presentation" onClick={onClose}>
      <div className="artifact-modal-wrap" onClick={(e) => e.stopPropagation()}>
        {panel}
      </div>
    </div>
  );
}
