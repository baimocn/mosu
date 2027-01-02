import { useEffect, useState } from 'react';
import { Power, ShieldCheck } from 'lucide-react';
import { Button, Card, Input, PillBadge, RollingMetric } from '@/components/ui';
import { mindloopApi, type MindLoopGigs } from '@/lib/mindloop';

export function GigDeskTab({ onToast }: { onToast: (msg: string) => void }) {
  const [data, setData] = useState<MindLoopGigs | null>(null);
  const [selectedChat, setSelectedChat] = useState<string>('');
  const [floors, setFloors] = useState<Record<string, string>>({});
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);

  async function loadAll() {
    setLoading(true);
    try {
      const res = await mindloopApi.getGigs();
      setData(res);
      if (!selectedChat && res.sessions.length > 0) {
        setSelectedChat(res.sessions[0].chat_id);
      }
      const nextFloors: Record<string, string> = {};
      for (const svc of res.catalog.services ?? []) {
        nextFloors[svc.id] = String(svc.floor_yuan);
      }
      setFloors(nextFloors);
    } catch (e) {
      onToast(`加载接单台失败：${String(e)}`);
    } finally {
      setLoading(false);
    }
  }

  useEffect(() => {
    void loadAll();
  }, []);

  async function handleToggle(target: 'xianyu' | 'qq' | 'global', nextStopped: boolean) {
    setBusy(true);
    try {
      await mindloopApi.toggleBot(target, nextStopped);
      onToast(`${target} 已${nextStopped ? '暂停' : '恢复'}`);
      await loadAll();
    } catch (e) {
      onToast(String(e));
    } finally {
      setBusy(false);
    }
  }

  async function handleSaveCatalog() {
    const services = Object.entries(floors).map(([id, raw]) => ({
      id,
      floor_yuan: Number(raw),
    }));
    setBusy(true);
    try {
      const res = await mindloopApi.saveCatalog(services);
      onToast(`已保存底价（更新 ${res.changed} 项）`);
      await loadAll();
    } catch (e) {
      onToast(String(e));
    } finally {
      setBusy(false);
    }
  }

  async function handleToggleRule(id: number, active: boolean) {
    try {
      await mindloopApi.toggleWorkRule(id, active);
      onToast(active ? '已启用业务规则' : '已撤销业务规则');
      await loadAll();
    } catch (e) {
      onToast(String(e));
    }
  }

  if (loading && !data) {
    return (
      <div role="status" className="p-6 text-sm text-[var(--text-muted)]">
        正在载入闲鱼与 QQ 接单台…
      </div>
    );
  }

  const activeSession =
    data?.sessions.find((s) => s.chat_id === selectedChat) ?? data?.sessions[0] ?? null;

  return (
    <div className="flex flex-col gap-4">
      {/* Isolation Banner + 3 Physical Switches */}
      <Card className="flex flex-wrap items-center justify-between gap-3 p-4">
        <div className="flex items-center gap-2 text-xs text-[var(--text-secondary)]">
          <ShieldCheck className="h-4 w-4 text-[var(--status-ok)]" />
          <span>仅消费 mind_public.db 对外业务人设，与聊天记录及私有认知库物理隔离。</span>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <Button
            variant={data?.switches.xianyu_stopped ? 'secondary' : 'primary'}
            size="xs"
            disabled={busy}
            onClick={() => void handleToggle('xianyu', !data?.switches.xianyu_stopped)}
          >
            <Power className="h-3.5 w-3.5" />
            闲鱼：{data?.switches.xianyu_stopped ? '已暂停' : '运行中'}
          </Button>
          <Button
            variant="secondary"
            size="xs"
            disabled={busy}
            onClick={() => void handleToggle('qq', !data?.switches.qq_stopped)}
          >
            <Power className="h-3.5 w-3.5" />
            QQ：{data?.switches.qq_stopped ? '已暂停' : '运行中'}
          </Button>
          <Button
            variant={data?.switches.global_stopped ? 'secondary' : 'danger'}
            size="xs"
            disabled={busy}
            onClick={() => void handleToggle('global', !data?.switches.global_stopped)}
          >
            {data?.switches.global_stopped ? '解除全局急停' : '全局急停'}
          </Button>
        </div>
      </Card>

      {/* Revenue Strip */}
      <div className="grid grid-cols-2 gap-3 lg:grid-cols-4">
        <Card className="p-4">
          <div className="text-xs text-[var(--text-muted)]">累计实收</div>
          <div className="mt-1 font-serif-cjk text-2xl font-semibold text-[var(--text-primary)]">
            <span className="mr-0.5 text-base font-normal">¥</span>
            <RollingMetric value={Math.round(data?.ledger.paid_yuan ?? 0)} />
          </div>
        </Card>
        <Card className="p-4">
          <div className="text-xs text-[var(--text-muted)]">综合时薪</div>
          <div className="mt-1 font-serif-cjk text-2xl font-semibold text-[var(--text-primary)]">
            <span className="mr-0.5 text-base font-normal">¥</span>
            <RollingMetric value={Math.round(data?.ledger.hourly_yuan ?? 0)} />
            <span className="ml-1 text-xs font-normal text-[var(--text-muted)]">/ 小时</span>
          </div>
        </Card>
        <Card className="p-4">
          <div className="text-xs text-[var(--text-muted)]">进行中线索</div>
          <div className="mt-1 font-serif-cjk text-2xl font-semibold text-[var(--text-primary)]">
            <RollingMetric value={data?.ledger.active ?? 0} />
          </div>
        </Card>
        <Card className="p-4">
          <div className="text-xs text-[var(--text-muted)]">学术违规已拦截</div>
          <div className="mt-1 font-serif-cjk text-2xl font-semibold text-[var(--accent-seal)]">
            <RollingMetric value={data?.ledger.blocked ?? 0} />
          </div>
        </Card>
      </div>

      {/* Multi-turn Sessions + Bubbles */}
      <div className="grid grid-cols-1 gap-4 xl:grid-cols-12">
        <Card className="flex flex-col p-4 xl:col-span-4">
          <h3 className="mb-3 font-serif-cjk text-base font-semibold text-[var(--text-primary)]">
            多轮买家会话
          </h3>
          <div className="flex max-h-80 flex-col gap-2 overflow-y-auto pr-1">
            {(data?.sessions ?? []).length === 0 ? (
              <p className="text-xs text-[var(--text-muted)]">暂无会话记录。</p>
            ) : (
              data?.sessions.map((s) => {
                const selected = s.chat_id === activeSession?.chat_id;
                return (
                  <button
                    key={s.chat_id}
                    type="button"
                    onClick={() => setSelectedChat(s.chat_id)}
                    className={`flex flex-col items-start rounded-lg border px-3 py-2 text-left transition-colors cursor-pointer ${
                      selected
                        ? 'border-[var(--accent-primary)] bg-[var(--surface-selected)]'
                        : 'border-[var(--divider-subtle)] bg-[var(--bg-input)] hover:bg-[var(--surface-hover)]'
                    }`}
                  >
                    <div className="flex w-full items-center justify-between gap-2">
                      <span className="truncate text-[13px] font-medium text-[var(--text-primary)]">
                        {s.buyer || s.chat_id}
                      </span>
                      <PillBadge tone="neutral">{s.messages.length} 条</PillBadge>
                    </div>
                    <span className="mt-0.5 text-xs text-[var(--text-muted)]">
                      {s.source || 'channel'} · {s.status || 'active'}
                    </span>
                  </button>
                );
              })
            )}
          </div>
        </Card>

        <Card className="flex flex-col p-4 xl:col-span-8">
          <h3 className="mb-3 font-serif-cjk text-base font-semibold text-[var(--text-primary)]">
            会话记录 · {activeSession?.buyer || activeSession?.chat_id || '未选择'}
          </h3>
          <div className="flex max-h-80 flex-col gap-2 overflow-y-auto pr-1">
            {!activeSession ? (
              <p className="text-xs text-[var(--text-muted)]">从左侧选择一条买家会话查看对话详情。</p>
            ) : (
              activeSession.messages.map((m) => {
                const self = m.role === 'assistant' || m.role === 'seller';
                return (
                  <div
                    key={m.id}
                    className={`flex ${self ? 'justify-end' : 'justify-start'}`}
                  >
                    <div
                      className="max-w-[78%] rounded-xl border border-[var(--divider-subtle)] px-3 py-2 text-[13px] text-[var(--text-primary)]"
                      style={{
                        backgroundColor: self ? 'var(--bubble-self)' : 'var(--bubble-other)',
                      }}
                    >
                      <div className="whitespace-pre-wrap">{m.content}</div>
                      <div className="mt-1 text-[10px] text-[var(--text-muted)] tabular-nums-strict">
                        {m.role} · {m.created_at}
                      </div>
                    </div>
                  </div>
                );
              })
            )}
          </div>
        </Card>
      </div>

      {/* Floor Prices + Work Rules */}
      <div className="grid grid-cols-1 gap-4 xl:grid-cols-12">
        <Card className="p-5 xl:col-span-7">
          <div className="mb-3 flex items-center justify-between gap-2">
            <h3 className="font-serif-cjk text-base font-semibold text-[var(--text-primary)]">
              主力服务底价锁
            </h3>
            <Button variant="secondary" size="xs" disabled={busy} onClick={() => void handleSaveCatalog()}>
              保存底价
            </Button>
          </div>
          <div className="overflow-x-auto">
            <table className="w-full border-collapse text-left text-xs">
              <thead>
                <tr className="border-b border-[var(--divider)] text-[var(--text-muted)]">
                  <th className="py-2 pr-3 font-medium">服务项</th>
                  <th className="py-2 pr-3 font-medium">典型报价</th>
                  <th className="py-2 font-medium">底价（元）</th>
                </tr>
              </thead>
              <tbody>
                {(data?.catalog.services ?? []).map((svc) => (
                  <tr key={svc.id} className="border-b border-[var(--divider-subtle)]">
                    <td className="py-2 pr-3 font-medium text-[var(--text-primary)]">{svc.name}</td>
                    <td className="py-2 pr-3 text-[var(--text-secondary)] tabular-nums-strict">
                      {svc.typical_yuan || '—'}
                    </td>
                    <td className="py-2">
                      <Input
                        type="number"
                        className="w-24 tabular-nums-strict"
                        value={floors[svc.id] ?? ''}
                        onChange={(e) =>
                          setFloors((prev) => ({ ...prev, [svc.id]: e.target.value }))
                        }
                      />
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </Card>

        <Card className="p-5 xl:col-span-5">
          <h3 className="mb-3 font-serif-cjk text-base font-semibold text-[var(--text-primary)]">
            可撤销对外业务规则
          </h3>
          <div className="flex max-h-72 flex-col gap-2 overflow-y-auto pr-1">
            {(data?.work_rules ?? []).map((rule) => (
              <div
                key={rule.id}
                className="flex items-start justify-between gap-2 rounded-lg border border-[var(--divider-subtle)] bg-[var(--bg-input)] px-3 py-2 text-xs"
              >
                <div className="min-w-0 flex-1">
                  <span className="font-medium text-[var(--accent-primary)]">[{rule.category}]</span>{' '}
                  <span className="text-[var(--text-primary)]">{rule.rule_text}</span>
                </div>
                <Button
                  variant="ghost"
                  size="xs"
                  onClick={() => void handleToggleRule(rule.id, rule.active === 0)}
                >
                  {rule.active === 0 ? '恢复' : '撤销'}
                </Button>
              </div>
            ))}
          </div>
        </Card>
      </div>
    </div>
  );
}
