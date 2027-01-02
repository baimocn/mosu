import { useEffect, useState } from 'react';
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
  const [content, setContent] = useState(initialContent);
  const [beliefKey, setBeliefKey] = useState('');
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (open) {
      setTitle(initialTitle);
      setContent(initialContent);
      setBeliefKey('');
    }
  }, [open, initialTitle, initialContent]);

  async function handleConfirm() {
    if (!content.trim()) return;
    setBusy(true);
    try {
      const res = await mindloopApi.absorb({
        source_key: sourceKey,
        source_kind: sourceKind,
        target_kind: targetKind,
        domain,
        title: title.trim(),
        content: content.trim(),
        belief_key: beliefKey.trim(),
      });
      onToast(res.already_imported ? '该条记录此前已吸收过' : '已单向沉淀到外脑');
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
      subtitle="单向写入 MindLoop 私有域 / 待办库，绝不修改墨溯原始数据库。"
      footer={
        <>
          <Button variant="ghost" size="sm" onClick={onClose}>
            取消
          </Button>
          <Button variant="primary" size="sm" disabled={busy || !content.trim()} onClick={() => void handleConfirm()}>
            确认沉淀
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
        <Textarea rows={4} value={content} onChange={(e) => setContent(e.target.value)} />
      </div>
    </DialogModal>
  );
}
