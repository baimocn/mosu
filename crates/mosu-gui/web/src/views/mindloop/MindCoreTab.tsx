import * as echarts from 'echarts';
import { useEffect, useRef, useState } from 'react';
import { Brain, FileText, Inbox, MessageSquareWarning, Moon, ShieldCheck } from 'lucide-react';
import { Button, Card, DialogModal, Input, PillBadge, SubTabs, Textarea } from '@/components/ui';
import {
  mindloopApi,
  type MindLoopMindPayload,
  type MosuInboxItem,
  type MosuTelemetryResponse,
  type RawSourceDetail,
  type RawSourceMeta,
  type SourceCitation,
} from '@/lib/mindloop';
import { AbsorbDialog } from '@/views/mindloop/AbsorbDialog';

const SOURCE_KIND_LABELS: Record<string, string> = {
  self_narrative: '自述原文',
  uploaded_doc: '上传文档',
  chat_transcript: '对话原文',
  reflection: '碎碎念',
  user_correction: '本人纠偏',
  diary_draft: '墨溯日记',
  memory_candidate: '记忆候选',
  chat_excerpt: '聊天摘录',
  external_note: '外部笔记',
};

const WINDOW_THRESHOLD = 24000;
const WINDOW_PAD = 2400;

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

  const [sourceQuery, setSourceQuery] = useState('');
  const [sources, setSources] = useState<RawSourceMeta[]>([]);
  const [activeSource, setActiveSource] = useState<RawSourceDetail | null>(null);
  const [sourceRange, setSourceRange] = useState<{ start: number | null; end: number | null }>({ start: null, end: null });
  const [sourceShowAll, setSourceShowAll] = useState(false);
  const [sourceFind, setSourceFind] = useState('');
  const [showAddSource, setShowAddSource] = useState(false);
  const [newSourceTitle, setNewSourceTitle] = useState('');
  const [newSourceKind, setNewSourceKind] = useState('self_narrative');
  const [newSourceOrigin, setNewSourceOrigin] = useState('');
  const [newSourceText, setNewSourceText] = useState('');

  const [deltaTarget, setDeltaTarget] = useState<{
    target_table: string;
    target_key: string;
    topic: string;
    ai_view: string;
  } | null>(null);
  const [deltaText, setDeltaText] = useState('');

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
      setSources(m.snapshot.raw_sources ?? []);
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

  async function openSource(sourceId: string, start: number | null = null, end: number | null = null) {
    try {
      const res = await mindloopApi.getSource(sourceId);
      setActiveSource(res.source);
      setSourceRange({ start, end });
      setSourceShowAll(res.source.raw_text.length <= WINDOW_THRESHOLD);
      setSourceFind('');
    } catch (e) {
      onToast(`打开原文失败：${String(e)}`);
    }
  }

  async function handleSearchSources() {
    try {
      const res = await mindloopApi.listSources(sourceQuery.trim(), 'all', 50);
      setSources(res.items ?? []);
    } catch (e) {
      onToast(`检索原文失败：${String(e)}`);
    }
  }

  async function handleArchiveSource() {
    if (!newSourceText.trim()) return;
    setBusy(true);
    try {
      const res = await mindloopApi.archiveSource({
        title: newSourceTitle.trim() || undefined,
        source_kind: newSourceKind,
        origin_ref: newSourceOrigin.trim() || 'mosu:manual',
        raw_text: newSourceText,
      });
      setNewSourceTitle('');
      setNewSourceOrigin('');
      setNewSourceText('');
      setShowAddSource(false);
      onToast(res.already_existed ? '相同原文此前已封存（SHA-256 幂等去重）' : `已原样封存（SHA:${res.source.sha256.slice(0, 8)}）`);
      await loadAll();
    } catch (e) {
      onToast(`封存失败：${String(e)}`);
    } finally {
      setBusy(false);
    }
  }

  async function handleSubmitDelta() {
    if (!deltaTarget || !deltaText.trim()) return;
    setBusy(true);
    try {
      await mindloopApi.submitDelta({
        ...deltaTarget,
        user_correction: deltaText,
      });
      setDeltaTarget(null);
      setDeltaText('');
      onToast('已原样封存纠偏并写入 self_deltas');
      await loadAll();
    } catch (e) {
      onToast(`提交纠偏失败：${String(e)}`);
    } finally {
      setBusy(false);
    }
  }

  function renderCiteBar(table: string, key: string, topic: string, aiView: string) {
    const cites: SourceCitation[] = payload?.snapshot.citations?.[`${table}:${key}`] ?? [];
    return (
      <div className="mt-2 flex flex-wrap items-center gap-1.5 border-t border-dashed border-[var(--divider-subtle)] pt-2">
        {cites.map((c) =>
          c.source_id ? (
            <button
              key={c.id}
              type="button"
              onClick={() => void openSource(c.source_id!, c.char_start, c.char_end)}
              className={`rounded border px-2 py-0.5 text-[11px] tabular-nums-strict cursor-pointer ${
                c.provenance === 'user_verbatim'
                  ? 'border-[var(--accent-primary)]/40 bg-[var(--bg-card)] text-[var(--accent-primary)] hover:bg-[var(--surface-selected)]'
                  : 'border-[var(--accent-seal)]/40 bg-[var(--bg-card)] text-[var(--accent-seal)]'
              }`}
            >
              {c.provenance === 'user_verbatim' ? '原话锚点' : '推断待核'}
              {c.char_start !== null && c.char_end !== null ? ` [${c.char_start}:${c.char_end}]` : ''}
            </button>
          ) : (
            <PillBadge key={c.id} tone="warn">
              {c.note || 'AI 推断，待核实'}
            </PillBadge>
          )
        )}
        <button
          type="button"
          onClick={() => {
            setDeltaTarget({ target_table: table, target_key: key, topic, ai_view: aiView });
            setDeltaText('');
          }}
          className="rounded border border-[var(--divider)] bg-[var(--bg-card)] px-2 py-0.5 text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] cursor-pointer"
        >
          不对，我是这样的
        </button>
      </div>
    );
  }

  function renderSourceBody() {
    if (!activeSource) return null;
    const raw = activeSource.raw_text;
    const { start, end } = sourceRange;
    const hasRange = start !== null && end !== null && end > start;
    let sliceStart = 0;
    let sliceEnd = raw.length;
    if (!sourceShowAll && raw.length > WINDOW_THRESHOLD) {
      if (hasRange) {
        sliceStart = Math.max(0, start - WINDOW_PAD);
        sliceEnd = Math.min(raw.length, end + WINDOW_PAD);
      } else {
        sliceEnd = WINDOW_THRESHOLD;
      }
    }
    return (
      <pre className="max-h-[55vh] overflow-y-auto whitespace-pre-wrap break-words rounded-lg border border-[var(--divider-subtle)] bg-[var(--bg-input)] p-4 text-xs leading-relaxed text-[var(--text-primary)] font-sans">
        {sliceStart > 0 && (
          <span className="text-[var(--text-muted)]">
            {`…（已定位到第 ${sliceStart.toLocaleString()} 字附近）…\n\n`}
          </span>
        )}
        {hasRange && start >= sliceStart && end <= sliceEnd ? (
          <>
            {raw.slice(sliceStart, start)}
            <mark className="rounded bg-[var(--accent-seal)]/20 px-0.5 text-[var(--text-primary)] underline decoration-[var(--accent-seal)]">
              {raw.slice(start, end)}
            </mark>
            {raw.slice(end, sliceEnd)}
          </>
        ) : (
          raw.slice(sliceStart, sliceEnd)
        )}
        {sliceEnd < raw.length && (
          <span className="text-[var(--text-muted)]">
            {`\n\n…（共 ${raw.length.toLocaleString()} 字，点击「展开全部全文」查看完整原文）…`}
          </span>
        )}
      </pre>
    );
  }

  const guards = payload?.snapshot.guards ?? payload?.snapshot.detour_rules ?? [];
  const selfDeltas = payload?.snapshot.self_deltas ?? [];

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
          <PillBadge tone="neutral">
            原文存证 {payload?.snapshot.raw_sources_count ?? sources.length}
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
                  {renderCiteBar('life_chapters', ch.code, `${ch.code} ${ch.title}`, ch.summary)}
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
                  {renderCiteBar('entities', ent.entity_key, ent.alias, `${ent.relationship_status} / ${ent.boundary_note}`)}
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
                  {b.evidence && (
                    <p className="mt-1 text-[var(--text-muted)]">依据：{b.evidence}</p>
                  )}
                  {renderCiteBar('self_beliefs', String(b.id), `${b.belief_key} v${b.version}`, b.statement)}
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
                  {renderCiteBar('detour_rules', g.code, `${g.code} ${g.title}`, g.old_assumption)}
                </div>
              ))}
            </div>
          </Card>

          <Card className="p-5">
            <div className="mb-3 flex items-center gap-2">
              <MessageSquareWarning className="h-4 w-4 text-[var(--accent-seal)]" />
              <h3 className="font-serif-cjk text-base font-semibold text-[var(--text-primary)]">
                我的纠偏记录
              </h3>
            </div>
            <div className="flex max-h-56 flex-col gap-2 overflow-y-auto pr-1 text-xs">
              {selfDeltas.length === 0 ? (
                <p className="text-[var(--text-muted)]">
                  尚未提交过纠偏；点任意卡片的「不对，我是这样的」即可保留原话并校准。
                </p>
              ) : (
                selfDeltas.map((d) => (
                  <div
                    key={d.id}
                    className="rounded-lg border border-[var(--divider-subtle)] bg-[var(--bg-input)] p-3"
                  >
                    <div className="flex items-center justify-between gap-2">
                      <span className="font-medium text-[var(--text-primary)]">
                        {d.topic || '自我纠偏'}
                      </span>
                      <PillBadge tone="warn">{d.status}</PillBadge>
                    </div>
                    {d.ai_view && (
                      <p className="mt-1 text-[var(--text-muted)]">AI 原表述：{d.ai_view}</p>
                    )}
                    <p className="mt-1 text-[var(--text-secondary)]">你的原话：{d.user_correction}</p>
                  </div>
                ))
              )}
            </div>
          </Card>
        </div>
      </div>

      {/* Verbatim Immutable Raw Source Archive */}
      <Card className="p-5">
        <div className="mb-3 flex flex-wrap items-center justify-between gap-3">
          <div className="flex items-center gap-2">
            <FileText className="h-4 w-4 text-[var(--accent-primary)]" />
            <div>
              <h3 className="font-serif-cjk text-base font-semibold text-[var(--text-primary)]">
                不可变原文存证档案室
              </h3>
              <p className="text-xs text-[var(--text-muted)]">
                只追加、禁改写/删除，SHA-256 实时校验；所有派生判断均可回溯原话。
              </p>
            </div>
          </div>
          <div className="flex flex-wrap items-center gap-2">
            <Input
              value={sourceQuery}
              onChange={(e) => setSourceQuery(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === 'Enter') void handleSearchSources();
              }}
              placeholder="搜索标题或原文关键词…"
              className="w-56"
            />
            <Button variant="secondary" size="xs" onClick={() => void handleSearchSources()}>
              搜索
            </Button>
            <Button variant="primary" size="xs" onClick={() => setShowAddSource((v) => !v)}>
              {showAddSource ? '收起' : '追加原文存证'}
            </Button>
          </div>
        </div>

        {showAddSource && (
          <div className="mb-4 flex flex-col gap-2 rounded-lg border border-[var(--divider)] bg-[var(--bg-input)] p-3">
            <div className="grid grid-cols-1 gap-2 sm:grid-cols-3">
              <Input
                value={newSourceTitle}
                onChange={(e) => setNewSourceTitle(e.target.value)}
                placeholder="标题（如：2027-01 自我复盘原文）"
              />
              <Input
                value={newSourceOrigin}
                onChange={(e) => setNewSourceOrigin(e.target.value)}
                placeholder="来源备注（可选）"
              />
              <div className="flex gap-1.5">
                {(
                  [
                    ['self_narrative', '自述'],
                    ['chat_transcript', '对话'],
                    ['external_note', '笔记'],
                  ] as const
                ).map(([id, label]) => (
                  <button
                    key={id}
                    type="button"
                    onClick={() => setNewSourceKind(id)}
                    className={`flex-1 rounded-md border text-xs cursor-pointer ${
                      newSourceKind === id
                        ? 'border-[var(--accent-primary)] bg-[var(--surface-selected)] font-medium text-[var(--accent-primary)]'
                        : 'border-[var(--divider)] bg-[var(--bg-card)] text-[var(--text-secondary)]'
                    }`}
                  >
                    {label}
                  </button>
                ))}
              </div>
            </div>
            <Textarea
              rows={4}
              value={newSourceText}
              onChange={(e) => setNewSourceText(e.target.value)}
              placeholder="粘贴一字不改的原文（不截断、不润色，自动计算 SHA-256）…"
            />
            <div className="flex justify-end gap-2">
              <Button variant="ghost" size="xs" onClick={() => setShowAddSource(false)}>
                取消
              </Button>
              <Button
                variant="primary"
                size="xs"
                disabled={busy || !newSourceText.trim()}
                onClick={() => void handleArchiveSource()}
              >
                原样封存
              </Button>
            </div>
          </div>
        )}

        <div className="flex flex-col gap-2">
          {sources.length === 0 ? (
            <p className="text-xs text-[var(--text-muted)]">未命中原文存证。</p>
          ) : (
            sources.map((s) => (
              <div
                key={s.source_id}
                className="flex flex-wrap items-start justify-between gap-3 rounded-lg border border-[var(--divider-subtle)] bg-[var(--bg-input)] p-3 text-xs"
              >
                <div className="min-w-0 flex-1">
                  <div className="flex flex-wrap items-center gap-2">
                    <PillBadge tone="neutral">{SOURCE_KIND_LABELS[s.source_kind] ?? s.source_kind}</PillBadge>
                    <span className="font-medium text-[var(--text-primary)]">{s.title}</span>
                  </div>
                  <div className="mt-1 text-[var(--text-muted)] tabular-nums-strict">
                    {s.captured_at.slice(0, 19)} · 来源：{s.origin_ref || '-'} · {s.char_len.toLocaleString()} 字 · 引用 {s.citation_count} · SHA:{s.sha256.slice(0, 8)}
                  </div>
                  <p className="mt-1 line-clamp-2 text-[var(--text-secondary)]">
                    {s.preview.replace(/\s+/g, ' ')}
                  </p>
                </div>
                <Button variant="secondary" size="xs" onClick={() => void openSource(s.source_id)}>
                  查阅全文
                </Button>
              </div>
            ))
          )}
        </div>
      </Card>

      <DialogModal
        open={Boolean(activeSource)}
        onClose={() => setActiveSource(null)}
        title={activeSource?.title ?? '原文查阅'}
        subtitle={
          activeSource
            ? `${activeSource.source_id} · ${activeSource.char_len.toLocaleString()} 字 / ${activeSource.byte_len.toLocaleString()} bytes · SHA-256: ${activeSource.sha256}`
            : ''
        }
        footer={
          <Button variant="ghost" size="sm" onClick={() => setActiveSource(null)}>
            关闭
          </Button>
        }
      >
        {activeSource && (
          <div className="flex flex-col gap-3">
            <div className="flex flex-wrap items-center gap-2">
              <PillBadge tone={activeSource.integrity_ok ? 'ok' : 'err'}>
                {activeSource.integrity_ok ? 'SHA-256 复算一致' : '校验异常'}
              </PillBadge>
              <Input
                value={sourceFind}
                onChange={(e) => setSourceFind(e.target.value)}
                placeholder="在当前原文中检索…"
                className="w-52"
              />
              <Button
                variant="secondary"
                size="xs"
                onClick={() => {
                  const needle = sourceFind.trim();
                  if (!needle) {
                    setSourceRange({ start: null, end: null });
                    return;
                  }
                  const pos = activeSource.raw_text.indexOf(needle);
                  if (pos < 0) {
                    onToast('当前原文未检索到该词');
                    return;
                  }
                  setSourceRange({ start: pos, end: pos + needle.length });
                }}
              >
                定位匹配
              </Button>
              {activeSource.raw_text.length > WINDOW_THRESHOLD && !sourceShowAll && (
                <Button variant="secondary" size="xs" onClick={() => setSourceShowAll(true)}>
                  展开全部全文
                </Button>
              )}
            </div>
            {activeSource.citations.length > 0 && (
              <div className="flex flex-wrap items-center gap-1.5 text-[11px]">
                <span className="text-[var(--text-muted)]">挂接判断：</span>
                {activeSource.citations.slice(0, 12).map((c) => (
                  <button
                    key={c.id}
                    type="button"
                    onClick={() => setSourceRange({ start: c.char_start, end: c.char_end })}
                    className="rounded border border-[var(--divider)] bg-[var(--bg-input)] px-1.5 py-0.5 text-[var(--accent-primary)] tabular-nums-strict cursor-pointer"
                  >
                    {c.target_table}:{c.target_key}
                  </button>
                ))}
              </div>
            )}
            {renderSourceBody()}
          </div>
        )}
      </DialogModal>

      <DialogModal
        open={Boolean(deltaTarget)}
        onClose={() => setDeltaTarget(null)}
        title="不对，我是这样的（纠偏）"
        subtitle={deltaTarget ? `对照对象：${deltaTarget.target_table}:${deltaTarget.target_key}` : ''}
        footer={
          <>
            <Button variant="ghost" size="sm" onClick={() => setDeltaTarget(null)}>
              取消
            </Button>
            <Button
              variant="primary"
              size="sm"
              disabled={busy || !deltaText.trim()}
              onClick={() => void handleSubmitDelta()}
            >
              原样封存并提交纠偏
            </Button>
          </>
        }
      >
        <div className="flex flex-col gap-3">
          <div className="rounded-lg border border-[var(--divider-subtle)] bg-[var(--bg-input)] p-3 text-xs text-[var(--text-secondary)]">
            <div className="mb-1 text-[var(--text-muted)]">当前系统表述（保留作对照）</div>
            {deltaTarget?.ai_view || '（无）'}
          </div>
          <Textarea
            rows={4}
            value={deltaText}
            onChange={(e) => setDeltaText(e.target.value)}
            placeholder="写下你的原话纠正（将先一字不改封存进 raw_sources）…"
          />
        </div>
      </DialogModal>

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
