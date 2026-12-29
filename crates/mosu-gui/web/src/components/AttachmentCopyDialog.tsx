import { useEffect, useState } from 'react';
import { CheckCircle2, FolderOpen, AlertTriangle } from 'lucide-react';
import type {
  AttachmentEntry,
  CopyExecutionReport,
  CopyPlanPreview,
} from '@/types/mosu';
import { api, pickDirectory } from '@/lib/ipc';
import { Button, DialogModal, Input, PillBadge } from '@/components/ui';

export function AttachmentCopyDialog({
  open,
  onClose,
  entries,
  defaultDir,
  onCopied,
}: {
  open: boolean;
  onClose: () => void;
  entries: AttachmentEntry[];
  defaultDir: string;
  onCopied?: (report: CopyExecutionReport) => void;
}) {
  const [targetDir, setTargetDir] = useState(defaultDir);
  const [preview, setPreview] = useState<CopyPlanPreview | null>(null);
  const [report, setReport] = useState<CopyExecutionReport | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!open) return;
    setReport(null);
    setError(null);
    setTargetDir((prev) => prev || defaultDir);
  }, [open, defaultDir]);

  useEffect(() => {
    if (!open || !targetDir.trim() || entries.length === 0) {
      setPreview(null);
      return;
    }
    let cancelled = false;
    setLoading(true);
    setError(null);
    api
      .previewAttachmentCopy(entries, targetDir)
      .then((res) => {
        if (!cancelled) setPreview(res);
      })
      .catch((e) => {
        if (!cancelled) setError(String(e));
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [open, entries, targetDir]);

  const handleBrowse = async () => {
    try {
      const picked = await pickDirectory('选择附件整理目标目录');
      if (picked) setTargetDir(picked);
    } catch (e) {
      setError(`打开目录选择器失败：${String(e)}`);
    }
  };

  const handleExecute = async () => {
    if (!targetDir.trim()) return;
    setLoading(true);
    setError(null);
    try {
      const res = await api.executeAttachmentCopy(entries, targetDir);
      setReport(res);
      onCopied?.(res);
    } catch (e) {
      setError(String(e));
    } finally {
      setLoading(false);
    }
  };

  return (
    <DialogModal
      open={open}
      onClose={onClose}
      title="确认整理复制附件到本机目录"
      subtitle="只复制到目标目录，绝不修改或删除微信/QQ 源文件；目标已存在同名同内容文件将自动跳过。"
      maxWidthClass="max-w-2xl"
      footer={
        report ? (
          <Button variant="primary" onClick={onClose}>
            完成
          </Button>
        ) : (
          <>
            <Button variant="secondary" onClick={onClose}>
              取消
            </Button>
            <Button
              variant="primary"
              disabled={loading || !preview || preview.copyable_count === 0}
              onClick={handleExecute}
            >
              {loading
                ? '正在处理…'
                : `确认复制 ${preview?.copyable_count ?? 0} 个已核对文件`}
            </Button>
          </>
        )
      }
    >
      <div className="space-y-4">
        <div className="space-y-1.5">
          <label className="text-xs font-medium text-[var(--text-secondary)]">
            目标整理目录
          </label>
          <div className="flex gap-2">
            <Input
              value={targetDir}
              onChange={(e) => setTargetDir(e.target.value)}
              placeholder="~/Documents/mosu-attachments"
              className="font-mono-code text-xs"
            />
            <Button variant="secondary" onClick={handleBrowse}>
              <FolderOpen className="h-3.5 w-3.5" />
              选择目录
            </Button>
          </div>
        </div>

        {error && (
          <div className="rounded-lg border border-[var(--status-err)]/30 bg-[var(--status-err)]/10 px-3 py-2 text-xs text-[var(--status-err)]">
            {error}
          </div>
        )}

        {report ? (
          <div className="space-y-3 rounded-xl border border-[var(--status-ok)]/30 bg-[var(--status-ok)]/8 p-4">
            <div className="flex items-center gap-2 text-sm font-medium text-[var(--status-ok)]">
              <CheckCircle2 className="h-4 w-4" />
              整理复制已完成
            </div>
            <div className="grid grid-cols-3 gap-2 text-xs">
              <div className="rounded-lg bg-[var(--bg-card)] p-2.5">
                <div className="text-[var(--text-muted)]">已复制新文件</div>
                <div className="mt-0.5 text-lg font-semibold text-[var(--status-ok)]">
                  {report.copied_count}
                </div>
              </div>
              <div className="rounded-lg bg-[var(--bg-card)] p-2.5">
                <div className="text-[var(--text-muted)]">已存在跳过</div>
                <div className="mt-0.5 text-lg font-semibold text-[var(--text-primary)]">
                  {report.skipped_existing_count}
                </div>
              </div>
              <div className="rounded-lg bg-[var(--bg-card)] p-2.5">
                <div className="text-[var(--text-muted)]">不可用/非实体跳过</div>
                <div className="mt-0.5 text-lg font-semibold text-[var(--text-muted)]">
                  {report.skipped_unavailable_count}
                </div>
              </div>
            </div>
            <div className="font-mono-code break-all text-[11px] text-[var(--text-secondary)]">
              输出目录：{report.target_dir}
            </div>
            {report.errors.length > 0 && (
              <div className="space-y-1 text-xs text-[var(--status-err)]">
                {report.errors.map((err, i) => (
                  <div key={i}>• {err}</div>
                ))}
              </div>
            )}
          </div>
        ) : (
          preview && (
            <div className="space-y-3">
              <div className="flex flex-wrap items-center gap-2 text-xs">
                <PillBadge tone="neutral">已选 {preview.total_selected} 项</PillBadge>
                <PillBadge tone="ok">将复制 {preview.copyable_count} 项</PillBadge>
                <PillBadge tone="warn">将跳过 {preview.skipped_count} 项</PillBadge>
              </div>
              <div className="max-h-72 divide-y divide-[var(--divider)] overflow-y-auto rounded-lg border border-[var(--divider)]">
                {preview.items.map((item) => (
                  <div
                    key={item.entry_id}
                    className="flex items-start justify-between gap-3 px-3 py-2 text-xs"
                  >
                    <div className="min-w-0 flex-1">
                      <div className="truncate font-medium text-[var(--text-primary)]">
                        {item.source_name}
                      </div>
                      {item.will_copy && item.target_path ? (
                        <div className="font-mono-code mt-0.5 truncate text-[11px] text-[var(--status-ok)]">
                          → {item.target_path}
                        </div>
                      ) : (
                        <div className="mt-0.5 flex items-center gap-1 text-[11px] text-[var(--status-warn)]">
                          <AlertTriangle className="h-3 w-3 shrink-0" />
                          <span>{item.skip_reason || '跳过'}</span>
                        </div>
                      )}
                    </div>
                    <PillBadge tone={item.will_copy ? 'ok' : 'neutral'}>
                      {item.will_copy ? '复制' : '跳过'}
                    </PillBadge>
                  </div>
                ))}
              </div>
            </div>
          )
        )}
      </div>
    </DialogModal>
  );
}
