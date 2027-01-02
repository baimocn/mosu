import { FileDiff, FilePlus2, FolderKey, ShieldAlert, Terminal, Wrench } from 'lucide-react';
import type { PiApprovalRequest } from '@/types/mosu';
import { computeLineDiff } from '@/lib/artifact';

function ApprovalIcon({ kind }: { kind: PiApprovalRequest['kind'] }) {
  if (kind === 'shell') return <Terminal size={16} aria-hidden="true" />;
  if (kind === 'edit') return <FileDiff size={16} aria-hidden="true" />;
  if (kind === 'write') return <FilePlus2 size={16} aria-hidden="true" />;
  if (kind === 'grant') return <FolderKey size={16} aria-hidden="true" />;
  if (kind === 'mcp') return <Wrench size={16} aria-hidden="true" />;
  return <ShieldAlert size={16} aria-hidden="true" />;
}

export function PiApprovalCard({
  request,
  busy = false,
  onApprove,
  onDeny,
  onPreview,
}: {
  request: PiApprovalRequest;
  busy?: boolean;
  onApprove: (request: PiApprovalRequest) => void;
  onDeny: (request: PiApprovalRequest) => void;
  onPreview?: (request: PiApprovalRequest) => void;
}) {
  const hasDiff = Boolean(request.old_text !== undefined && request.old_text !== null) || Boolean(request.new_text);
  const diffPreview = hasDiff
    ? computeLineDiff(request.old_text ?? '', request.new_text ?? '', 12)
    : [];
  const isHighRisk = request.risk === 'high' || request.kind === 'shell';

  return (
    <section
      className="pi-approval-card"
      data-risk={isHighRisk ? 'high' : 'medium'}
      aria-label="等待确认的操作"
    >
      <div className="pi-approval-head">
        <span className="pi-approval-icon">
          <ApprovalIcon kind={request.kind} />
        </span>
        <div className="pi-approval-copy">
          <div className="pi-approval-title-row">
            <strong>{request.title}</strong>
            <span className="pi-approval-badge">
              {isHighRisk ? '高风险 · 待确认' : '待你确认'}
            </span>
          </div>
          <p>{request.summary}</p>
        </div>
      </div>

      {request.path && (
        <div className="pi-approval-path" title={request.path}>
          {request.path}
        </div>
      )}

      {request.command && (
        <pre className="pi-approval-command">
          <code>{request.command}</code>
        </pre>
      )}

      {diffPreview.length > 0 && (
        <div className="pi-approval-diff" aria-label="变更摘要">
          {diffPreview.slice(0, 8).map((line, idx) => (
            <div key={idx} className="pi-diff-line" data-kind={line.type}>
              <span>{line.type === 'add' ? '+' : line.type === 'remove' ? '-' : ' '}</span>
              <code>{line.text || ' '}</code>
            </div>
          ))}
        </div>
      )}

      <div className="pi-approval-actions">
        {hasDiff && onPreview && (
          <button
            type="button"
            className="pi-approval-link"
            onClick={() => onPreview(request)}
          >
            查看变更
          </button>
        )}
        <div className="pi-approval-decision">
          <button
            type="button"
            className="pi-approval-deny"
            disabled={busy}
            onClick={() => onDeny(request)}
          >
            暂不写入
          </button>
          <button
            type="button"
            className="pi-approval-allow"
            disabled={busy}
            onClick={() => onApprove(request)}
          >
            仅允许这一次
          </button>
        </div>
      </div>
    </section>
  );
}
