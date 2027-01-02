import { RefreshCw, Unplug } from 'lucide-react';
import { Button, Card, SubTabs } from '@/components/ui';
import type { MindLoopProbeResult, MindLoopSubTab } from '@/lib/mindloop';
import { TodayTab } from '@/views/mindloop/TodayTab';
import { GigDeskTab } from '@/views/mindloop/GigDeskTab';
import { MailPptTab } from '@/views/mindloop/MailPptTab';
import { MindCoreTab } from '@/views/mindloop/MindCoreTab';

export function MindLoopView({
  status,
  subTab,
  onSubTabChange,
  onRecheck,
  checking,
  theme,
  onOpenLightbox,
  onToast,
}: {
  status: MindLoopProbeResult;
  subTab: MindLoopSubTab;
  onSubTabChange: (next: MindLoopSubTab) => void;
  onRecheck: () => void;
  checking: boolean;
  theme: 'light' | 'dark';
  onOpenLightbox: (url: string, title?: string, meta?: string) => void;
  onToast: (msg: string) => void;
}) {
  if (!status.online) {
    return (
      <div className="flex h-full items-center justify-center p-6">
        <Card className="max-w-md p-6 text-center">
          <Unplug className="mx-auto h-7 w-7 text-[var(--text-muted)]" />
          <h3 className="mt-3 font-serif-cjk text-base font-semibold text-[var(--text-primary)]">
            未检测到本地 MindLoop 外脑服务
          </h3>
          <p className="mt-1 text-xs text-[var(--text-secondary)]">
            仅在本地回环服务启动后自动开启；开源版用户无需启动此服务。
          </p>
          <div className="mt-4">
            <Button variant="secondary" size="sm" disabled={checking} onClick={onRecheck}>
              <RefreshCw className="h-3.5 w-3.5" />
              重新探测
            </Button>
          </div>
        </Card>
      </div>
    );
  }

  return (
    <div className="flex h-full flex-col overflow-hidden">
      <div className="flex flex-wrap items-center justify-between gap-3 border-b border-[var(--divider)] bg-[var(--bg-canvas)] px-5 py-3">
        <SubTabs
          value={subTab}
          onChange={onSubTabChange}
          tabs={[
            { id: 'today', label: '今日中枢' },
            { id: 'gigs', label: '接单台' },
            { id: 'mail', label: '邮箱与 PPT' },
            { id: 'mind', label: '第二个我' },
          ]}
        />
        <Button variant="ghost" size="xs" disabled={checking} onClick={onRecheck}>
          <RefreshCw className="h-3.5 w-3.5" />
          探活刷新
        </Button>
      </div>

      <div className="min-h-0 flex-1 overflow-y-auto p-5">
        {subTab === 'today' && <TodayTab onToast={onToast} />}
        {subTab === 'gigs' && <GigDeskTab onToast={onToast} />}
        {subTab === 'mail' && (
          <MailPptTab onOpenLightbox={onOpenLightbox} onToast={onToast} />
        )}
        {subTab === 'mind' && <MindCoreTab theme={theme} onToast={onToast} />}
      </div>
    </div>
  );
}
