import { useEffect, useState } from 'react';
import { Lock } from 'lucide-react';
import { Button, DialogModal, Input, Textarea } from '@/components/ui';
import { mindloopApi } from '@/lib/mindloop';

export function AbsorbDialog({
  open,
  sourceKey,
  sourceKind,
  initialContent,
  initialTitle = '',
  onClose,
  onAbsorbed,
  onToast,
}: {
  open: boolean;
  sourceKey: string;
  sourceKind: 'diary_draft' | 'memory_candidate' | 'chat_excerpt';
  initialContent: string;
  initialTitle?: string;
  onClose: () => void;
  onAbsorbed: () => void;
  onToast: (msg: string) => void;
}) {
  const [targetKind, setTargetKind] = useState<'reflection' | 'belief' | 'todo' | 'gap'>('reflection');
  const [domain, setDomain] = useState<'behavior' | 'career' | 'social' | 'intimacy'>('behavior');
  const [title, setTitle] = useState(initialTitle);
  const [note, setNote] = useState('');
  const [beliefKey, setBeliefKey] = useState('');
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (open) {
      setTitle(initialTitle);
      setNote('');
      setBeliefKey('');
    }
  }, [open, initialTitle, initialContent]);

  async function handleConfirm() {
    if (!initialContent.trim()) return;
    setBusy(true);
    try {
      const res = await mindloopApi.absorb({
        source_key: sourceKey,
        source_kind: sourceKind,
        target_kind: targetKind,
        domain,
        title: title.trim(),
        // Preserve original text verbatim so raw_sources never suffers lossy edits.
        content: initialContent,
        belief_key: beliefKey.trim(),
        evidence: note.trim(),
      });
      onToast(res.already_imported ? '该条记录此前已吸收过' : '原文已原样封存并单向沉淀到外脑');
      onAbsorbed();
    } catch (e) {
      onToast(`吸收失败：${String(e)}`);
    } finally {
      setBusy(false);
    }
  }

  return (
    <DialogModal
      open={open}
      onClose={onClose}
      title="沉淀到数字孪生外脑"
      subtitle="原文将被一字不改封存进 raw_sources（单向写入 MindLoop 私有域，绝不修改墨溯源库）。"
      footer={
        <>
          <Button variant="ghost" size="sm" onClick={onClose}>
            取消
          </Button>
          <Button variant="primary" size="sm" disabled={busy || !initialContent.trim()} onClick={() => void handleConfirm()}>
            原样封存并沉淀
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-3">
        <div className="flex flex-wrap gap-2">
          {(
            [
              ['reflection', '碎碎念'],
              ['belief', '版本认知'],
              ['todo', '今日待办'],
              ['gap', '研究缺口'],
            ] as const
          ).map(([id, label]) => (
            <button
              key={id}
              type="button"
              onClick={() => setTargetKind(id)}
              className={`rounded-md border px-3 py-1 text-xs cursor-pointer ${
                targetKind === id
                  ? 'border-[var(--accent-primary)] bg-[var(--surface-selected)] font-medium text-[var(--accent-primary)]'
                  : 'border-[var(--divider)] bg-[var(--bg-input)] text-[var(--text-secondary)]'
              }`}
            >
              {label}
            </button>
          ))}
        </div>

        {(targetKind === 'reflection' || targetKind === 'belief') && (
          <div className="flex flex-wrap gap-2">
            {(
              [
                ['behavior', '行为'],
                ['career', '事业'],
                ['social', '人际'],
                ['intimacy', '亲密'],
              ] as const
            ).map(([id, label]) => (
              <button
                key={id}
                type="button"
                onClick={() => setDomain(id)}
                className={`rounded-md px-2.5 py-1 text-xs cursor-pointer ${
                  domain === id
                    ? 'bg-[var(--bg-card-elevated)] font-medium text-[var(--text-primary)]'
                    : 'text-[var(--text-muted)] hover:text-[var(--text-primary)]'
                }`}
              >
                {label}
              </button>
            ))}
          </div>
        )}

        {(targetKind === 'todo' || targetKind === 'gap') && (
          <Input value={title} onChange={(e) => setTitle(e.target.value)} placeholder="标题" />
        )}
        {targetKind === 'belief' && (
          <Input value={beliefKey} onChange={(e) => setBeliefKey(e.target.value)} placeholder="认知键名（如：verify_before_build）" />
        )}

        <div className="rounded-lg border border-[var(--divider-subtle)] bg-[var(--bg-input)] p-3">
          <div className="mb-1.5 flex items-center gap-1.5 text-[11px] font-medium text-[var(--text-muted)]">
            <Lock className="h-3 w-3" />
            原文锁定（只读 · 不改写不截断）
          </div>
          <pre className="max-h-36 overflow-y-auto whitespace-pre-wrap break-words text-xs leading-relaxed text-[var(--text-primary)] font-sans">
            {initialContent}
          </pre>
        </div>

        <Textarea
          rows={2}
          value={note}
          onChange={(e) => setNote(e.target.value)}
          placeholder="补充说明 / 为什么重要（可选，不会覆盖上方原文）…"
        />
      </div>
    </DialogModal>
  );
}
