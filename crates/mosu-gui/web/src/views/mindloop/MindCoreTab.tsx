import * as echarts from 'echarts';
import { useEffect, useRef, useState } from 'react';
import { Brain, Inbox, Moon, ShieldCheck } from 'lucide-react';
import { Button, Card, Input, PillBadge, SubTabs, Textarea } from '@/components/ui';
import {
  mindloopApi,
  type MindLoopMindPayload,
  type MosuInboxItem,
  type MosuTelemetryResponse,
} from '@/lib/mindloop';
import { AbsorbDialog } from '@/views/mindloop/AbsorbDialog';

export function MindCoreTab({
  theme,
  onToast,
}: {
  theme: 'light' | 'dark';
  onToast: (msg: string) => void;
}) {
  const [domain, setDomain] = useState<'all' | 'career' | 'social' | 'intimacy' | 'behavior'>('all');
  const [showHistory, setShowHistory] = useState(false);
  const [payload, setPayload] = useState<MindLoopMindPayload | null>(null);
  const [telemetry, setTelemetry] = useState<MosuTelemetryResponse | null>(null);
  const [inbox, setInbox] = useState<MosuInboxItem[]>([]);
  const [absorbTarget, setAbsorbTarget] = useState<MosuInboxItem | null>(null);

  const [energy, setEnergy] = useState(3);
  const [mood, setMood] = useState('');
  const [gap, setGap] = useState('');
  const [sliceNote, setSliceNote] = useState('');
  const [busy, setBusy] = useState(false);

  const chartRef = useRef<HTMLDivElement | null>(null);

  async function loadAll(nextDomain = domain, nextHistory = showHistory) {
    try {
      const [m, t, ib] = await Promise.all([
        mindloopApi.getMind(nextDomain, '', nextHistory),
        mindloopApi.getTelemetry(14).catch(() => null),
        mindloopApi.getInbox(20).catch(() => ({ ok: true, items: [], imported_count: 0, errors: [] })),
      ]);
      setPayload(m);
      setTelemetry(t);
      setInbox(ib.items ?? []);
    } catch (e) {
      onToast(`加载 Mind Core 失败：${String(e)}`);
    }
  }

  useEffect(() => {
    void loadAll(domain, showHistory);
  }, [domain, showHistory]);

  useEffect(() => {
    const el = chartRef.current;
    if (!el || !telemetry?.days?.length) return;
    const chart = echarts.init(el);
    const styles = getComputedStyle(document.documentElement);
    const textMuted = styles.getPropertyValue('--text-muted').trim() || 'gray';
    const divider = styles.getPropertyValue('--divider').trim() || 'lightgray';
    const primary = styles.getPropertyValue('--accent-primary').trim() || 'teal';
    const seal = styles.getPropertyValue('--accent-seal').trim() || 'crimson';
    const qqColor = styles.getPropertyValue('--brand-qq').trim() || 'steelblue';

    chart.setOption({
      grid: { left: 32, right: 16, top: 28, bottom: 28 },
      tooltip: { trigger: 'axis' },
      legend: { top: 0, textStyle: { color: textMuted, fontSize: 11 } },
      xAxis: {
        type: 'category',
        data: telemetry.days.map((d) => d.day.slice(5)),
        axisLabel: { color: textMuted, fontSize: 10 },
        axisLine: { lineStyle: { color: divider } },
      },
      yAxis: {
        type: 'value',
        splitLine: { lineStyle: { color: divider } },
        axisLabel: { color: textMuted, fontSize: 10 },
      },
      series: [
        {
          name: '发出消息',
          type: 'bar',
          data: telemetry.days.map((d) => d.self_msg_count),
          itemStyle: { color: primary, borderRadius: [4, 4, 0, 0] },
        },
        {
          name: '私聊人数',
          type: 'line',
          smooth: true,
          data: telemetry.days.map((d) => d.peer_dm_count),
          lineStyle: { color: qqColor, width: 2 },
          itemStyle: { color: qqColor },
        },
        {
          name: '熬夜发言',
          type: 'bar',
          data: telemetry.days.map((d) => d.late_night_msgs),
          itemStyle: { color: seal, borderRadius: [4, 4, 0, 0] },
        },
      ],
    });
    const onResize = () => chart.resize();
    window.addEventListener('resize', onResize);
    return () => {
      window.removeEventListener('resize', onResize);
      chart.dispose();
    };
  }, [telemetry, theme]);

  async function handleSleep() {
    setBusy(true);
    try {
      await mindloopApi.sleepConsolidate(true);
      onToast('已完成睡眠整合');
      await loadAll();
    } catch (e) {
      onToast(String(e));
    } finally {
      setBusy(false);
    }
  }

  async function handleLogSlice() {
    setBusy(true);
    try {
      await mindloopApi.logSlice({
        energy_level: energy,
        mood_tag: mood.trim(),
        say_do_gap: gap.trim(),
        note: sliceNote.trim(),
      });
      setMood('');
      setGap('');
      setSliceNote('');
      onToast('已记录今日状态切片');
      await loadAll();
    } catch (e) {
      onToast(String(e));
    } finally {
      setBusy(false);
    }
  }

  async function handleDismissInbox(sourceKey: string) {
    try {
      await mindloopApi.absorb({ source_key: sourceKey, target_kind: 'dismissed' });
      onToast('已忽略该条候选');
      await loadAll();
    } catch (e) {
      onToast(String(e));
    }
  }

  const guards = payload?.snapshot.guards ?? payload?.snapshot.detour_rules ?? [];

  return (
    <div className="flex flex-col gap-4">
      {/* Top Toolbar */}
      <Card className="flex flex-wrap items-center justify-between gap-3 p-4">
        <div className="flex flex-wrap items-center gap-2">
          <ShieldCheck className="h-4 w-4 text-[var(--status-ok)]" />
          <span className="font-serif-cjk text-sm font-semibold text-[var(--text-primary)]">
            第二个我 · 最高隐私域
          </span>
          <PillBadge tone={payload?.privacy_audit.ok ? 'ok' : 'err'}>
            {payload?.privacy_audit.ok ? 'mind_private_self.db 已隔离' : '隔离待核查'}
          </PillBadge>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <SubTabs
            value={domain}
            onChange={setDomain}
            tabs={[
              { id: 'all', label: '全部' },
              { id: 'career', label: '事业' },
              { id: 'social', label: '人际' },
              { id: 'intimacy', label: '亲密' },
              { id: 'behavior', label: '行为' },
            ]}
          />
          <Button variant="secondary" size="xs" onClick={() => setShowHistory((v) => !v)}>
            {showHistory ? '仅看当前认知' : '含历史版本'}
          </Button>
          <Button variant="primary" size="xs" disabled={busy} onClick={() => void handleSleep()}>
            <Moon className="h-3.5 w-3.5" />
            睡眠整合
          </Button>
        </div>
      </Card>

      <div className="grid grid-cols-1 gap-4 xl:grid-cols-12">
        {/* Left: Chapters, Entities, Beliefs */}
        <div className="flex flex-col gap-4 xl:col-span-7">
          <Card className="p-5">
            <h3 className="mb-3 font-serif-cjk text-base font-semibold text-[var(--text-primary)]">
              生命年轮与转折点
            </h3>
            <div className="flex flex-col gap-3">
              {(payload?.snapshot.chapters ?? []).map((ch) => (
                <div
                  key={ch.code}
                  className="rounded-lg border border-[var(--divider-subtle)] bg-[var(--bg-input)] p-3"
                >
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <span className="font-medium text-[var(--text-primary)]">
                      {ch.code} · {ch.title}
                    </span>
                    <span className="text-xs text-[var(--text-muted)] tabular-nums-strict">
                      {ch.timespan}
                    </span>
                  </div>
                  <p className="mt-1 text-xs leading-relaxed text-[var(--text-secondary)]">
                    {ch.summary}
                  </p>
                  {ch.turning_point && (
                    <p className="mt-1 text-xs text-[var(--accent-primary)]">
                      转折：{ch.turning_point}
                    </p>
                  )}
                </div>
              ))}
            </div>
          </Card>

          <Card className="p-5">
            <h3 className="mb-3 font-serif-cjk text-base font-semibold text-[var(--text-primary)]">
              零串台实体卡片
            </h3>
            <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
              {(payload?.snapshot.entities ?? []).map((ent) => (
                <div
                  key={ent.entity_key}
                  className="rounded-lg border border-[var(--divider-subtle)] bg-[var(--bg-input)] p-3 text-xs"
                >
                  <div className="flex items-center justify-between gap-2">
                    <span className="font-medium text-[var(--text-primary)]">{ent.alias}</span>
                    <PillBadge tone="neutral">{ent.chapter_code}</PillBadge>
                  </div>
                  <div className="mt-1 text-[var(--text-muted)]">
                    {ent.domain} · {ent.circle} · {ent.relationship_status}
                  </div>
                  {ent.boundary_note && (
                    <p className="mt-1 text-[var(--text-secondary)]">{ent.boundary_note}</p>
                  )}
                </div>
              ))}
            </div>
          </Card>

          <Card className="p-5">
            <div className="mb-3 flex items-center gap-2">
              <Brain className="h-4 w-4 text-[var(--accent-primary)]" />
              <h3 className="font-serif-cjk text-base font-semibold text-[var(--text-primary)]">
                版本化认知库
              </h3>
            </div>
            <div className="flex flex-col gap-2">
              {(payload?.snapshot.beliefs ?? []).map((b) => (
                <div
                  key={b.id}
                  className="rounded-lg border border-[var(--divider-subtle)] bg-[var(--bg-input)] p-3 text-xs"
                >
                  <div className="flex items-center justify-between gap-2">
                    <span className="font-medium text-[var(--text-primary)]">{b.belief_key}</span>
                    <PillBadge tone={b.is_current ? 'ok' : 'neutral'}>
                      v{b.version}{b.is_current ? ' · 当前' : ''}
                    </PillBadge>
                  </div>
                  <p className="mt-1 text-[var(--text-secondary)]">{b.statement}</p>
                </div>
              ))}
            </div>
          </Card>
        </div>

        {/* Right: ECharts Behavioral Rhythm + Check-in + Mosu Absorption Inbox + Guards */}
        <div className="flex flex-col gap-4 xl:col-span-5">
          <Card className="p-5">
            <div className="mb-2 flex items-center justify-between gap-2">
              <h3 className="font-serif-cjk text-base font-semibold text-[var(--text-primary)]">
                近 14 天行为节律（墨溯只读）
              </h3>
              <span className="text-xs text-[var(--text-muted)] tabular-nums-strict">
                熬夜 {telemetry?.summary.late_night_total ?? 0} 条
              </span>
            </div>
            <div ref={chartRef} className="h-52 w-full" />
            <p className="mt-2 text-xs text-[var(--text-muted)]">
              仅聚合数量与时间戳，不读取、不存储任何私聊正文。
            </p>
          </Card>

          <Card className="p-5">
            <div className="mb-3 flex items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                <Inbox className="h-4 w-4 text-[var(--accent-primary)]" />
                <h3 className="font-serif-cjk text-base font-semibold text-[var(--text-primary)]">
                  来自墨溯的吸收箱
                </h3>
              </div>
              <PillBadge tone="neutral">{inbox.length} 待处理</PillBadge>
            </div>
            <div className="flex max-h-60 flex-col gap-2 overflow-y-auto pr-1">
              {inbox.length === 0 ? (
                <p className="text-xs text-[var(--text-muted)]">日记草稿与记忆候选已全部吸收。</p>
              ) : (
                inbox.map((item) => (
                  <div
                    key={item.source_key}
                    className="rounded-lg border border-[var(--divider-subtle)] bg-[var(--bg-input)] p-3 text-xs"
                  >
                    <div className="flex items-center justify-between gap-2">
                      <span className="truncate font-medium text-[var(--text-primary)]">
                        {item.title}
                      </span>
                      <span className="shrink-0 text-[var(--text-muted)] tabular-nums-strict">
                        {item.date}
                      </span>
                    </div>
                    <p className="mt-1 line-clamp-2 text-[var(--text-secondary)]">{item.preview}</p>
                    <div className="mt-2 flex items-center justify-end gap-2">
                      <Button variant="ghost" size="xs" onClick={() => void handleDismissInbox(item.source_key)}>
                        忽略
                      </Button>
                      <Button variant="secondary" size="xs" onClick={() => setAbsorbTarget(item)}>
                        吸收进外脑
                      </Button>
                    </div>
                  </div>
                ))
              )}
            </div>
          </Card>

          <Card className="p-5">
            <h3 className="mb-3 font-serif-cjk text-base font-semibold text-[var(--text-primary)]">
              每日状态打卡
            </h3>
            <div className="flex flex-col gap-2">
              <div className="flex items-center gap-2 text-xs text-[var(--text-secondary)]">
                <span>精力值</span>
                {[1, 2, 3, 4, 5].map((lv) => (
                  <button
                    key={lv}
                    type="button"
                    onClick={() => setEnergy(lv)}
                    className={`h-7 w-7 rounded-md border text-xs tabular-nums-strict cursor-pointer ${
                      energy === lv
                        ? 'border-[var(--accent-primary)] bg-[var(--surface-selected)] font-semibold text-[var(--accent-primary)]'
                        : 'border-[var(--divider)] bg-[var(--bg-input)] text-[var(--text-muted)]'
                    }`}
                  >
                    {lv}
                  </button>
                ))}
              </div>
              <Input value={mood} onChange={(e) => setMood(e.target.value)} placeholder="情绪关键词（如：笃定、略焦虑）" />
              <Input value={gap} onChange={(e) => setGap(e.target.value)} placeholder="言行偏差（想做却拖延了什么）" />
              <Textarea rows={2} value={sliceNote} onChange={(e) => setSliceNote(e.target.value)} placeholder="一句话记录今日状态…" />
              <div className="flex justify-end">
                <Button variant="secondary" size="sm" disabled={busy} onClick={() => void handleLogSlice()}>
                  记录切片
                </Button>
              </div>
            </div>
          </Card>

          <Card className="p-5">
            <h3 className="mb-3 font-serif-cjk text-base font-semibold text-[var(--text-primary)]">
              弯路守卫
            </h3>
            <div className="flex flex-col gap-2">
              {guards.map((g) => (
                <div
                  key={g.code}
                  className="rounded-lg border border-[var(--divider-subtle)] bg-[var(--bg-input)] p-3 text-xs"
                >
                  <div className="flex items-center justify-between gap-2">
                    <span className="font-medium text-[var(--text-primary)]">
                      {g.code} · {g.title}
                    </span>
                    <span className="text-[var(--text-muted)] tabular-nums-strict">
                      触发 {g.hit_count}
                    </span>
                  </div>
                  <p className="mt-1 text-[var(--text-secondary)]">{g.guard_action}</p>
                </div>
              ))}
            </div>
          </Card>
        </div>
      </div>

      <AbsorbDialog
        open={Boolean(absorbTarget)}
        sourceKey={absorbTarget?.source_key ?? ''}
        sourceKind={absorbTarget?.source_kind ?? 'chat_excerpt'}
        initialContent={absorbTarget?.content ?? ''}
        initialTitle={absorbTarget?.title ?? ''}
        onClose={() => setAbsorbTarget(null)}
        onAbsorbed={() => {
          setAbsorbTarget(null);
          void loadAll();
        }}
        onToast={onToast}
      />
    </div>
  );
}
