import { Eye, Lock } from 'lucide-react';
import { Button } from '@/components/ui';

export function PrivacyOverlay({ onUnlock }: { onUnlock: () => void }) {
  return (
    <div className="fixed inset-0 z-[100] flex flex-col items-center justify-center bg-[var(--bg-rail)] text-[var(--text-on-rail)] select-none">
      <div className="flex flex-col items-center gap-4 text-center">
        <div className="flex h-16 w-16 items-center justify-center rounded-2xl bg-white/10">
          <Lock className="h-7 w-7 text-[var(--rail-accent)]" />
        </div>
        <div>
          <h2 className="font-serif-cjk text-2xl font-medium tracking-wide">Mosu</h2>
          <p className="mt-1.5 text-xs text-[var(--text-on-rail-muted)]">
            已遮挡全部窗口内容 · 按 Ctrl+L 或点击下方按钮恢复
          </p>
        </div>
        <Button
          variant="primary"
          size="md"
          onClick={onUnlock}
          className="mt-2 bg-[var(--rail-accent)] text-[#0E241C] hover:opacity-90"
        >
          <Eye className="h-4 w-4" />
          恢复显示
        </Button>
      </div>
    </div>
  );
}
