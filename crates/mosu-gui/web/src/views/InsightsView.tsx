import type { DiaryWorkspace } from '@/lib/useDiaryWorkspace';
import { DiaryReview } from './DiaryReview';
import { DiaryMemories } from './DiaryMemories';
import { DiaryStudio } from './DiaryStudio';
import { RoleInfo } from '@/components/ModelRoutes';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import * as echarts from 'echarts/core';
import { BarChart, LineChart } from 'echarts/charts';
import { GridComponent, TooltipComponent } from 'echarts/components';
import { CanvasRenderer } from 'echarts/renderers';
import {
  ArrowUpRight,
  Calendar,
  ChevronLeft,
  ChevronRight,
  Download,
  FileImage,
  Play,
  Save,
  Sparkles,
  Trash2,
} from 'lucide-react';
import type {
  AnalyticsSnapshot,
  DiaryDay,
  DuoInteractionReport,
  MomentPage,
  NotebookLoadResult,
  Session,
  SourceKind,
} from '@/types/mosu';
import { api } from '@/lib/ipc';
import {
  formatCount,
  formatDateKey,
  formatDateTime,
  parseDateEndMs,
  parseDateStartMs,
  todayDateKey,
} from '@/lib/format';
import { maskContent, maskName } from '@/lib/demo';
import {
  Button,
  Card,
  Input,
  PillBadge,
  SessionCombobox,
  SourceBadge,
  SubTabs,
} from '@/components/ui';
import { MomentsFeedView } from '@/components/MomentsFeedView';

echarts.use([BarChart, LineChart, TooltipComponent, GridComponent, CanvasRenderer]);

export function InsightsView({
  initialSubTab = 'analytics',
  diaryWorkspace,
  onSubTab,
  initialReport,
  initialMoments,
  sessions,
  notebook,
  theme,
  demoMode,
  onNotebookUpdated,
  onJumpToMessage,
  onAskAgentForDay,
  onOpenLightbox,
  onAbsorbToMindLoop,
  onToast,
}: {
  diaryWorkspace: DiaryWorkspace;
  onSubTab?: (tab: 'analytics' | 'duo' | 'moments' | 'diary') => void;
  initialSubTab?: 'analytics' | 'duo' | 'moments' | 'diary';
  initialReport: AnalyticsSnapshot;
  initialMoments: MomentPage;
  sessions: Session[];
  notebook: NotebookLoadResult;
  theme: 'light' | 'dark';
  demoMode: boolean;
  onNotebookUpdated: (nb: NotebookLoadResult) => void;
  onJumpToMessage: (source: SourceKind, sessionId: string, messageId: string) => void;
  onAskAgentForDay: (date: string) => void;
  onOpenLightbox?: (url: string, title: string, meta: string) => void;
  onAbsorbToMindLoop?: (payload: {
    sourceKey: string;
    sourceKind: 'diary_draft' | 'memory_candidate' | 'chat_excerpt';
    title: string;
    content: string;
  }) => void;
  onToast: (msg: string) => void;
}) {
  const [subTab, setSubTab] = useState<'analytics' | 'duo' | 'moments' | 'diary'>(initialSubTab);

  useEffect(() => {
    setSubTab(initialSubTab);
  }, [initialSubTab]);

  return (
    <div className="section-view flex h-full flex-col overflow-hidden bg-[var(--bg-canvas)]">
      <div className="section-navigation">
        <SubTabs
          value={subTab}
          onChange={(tab) => {
            setSubTab(tab);
            onSubTab?.(tab);
          }}
          tabs={[
            { id: 'analytics', label: '统计与年报' },
            { id: 'duo', label: '双人报告' },
            { id: 'moments', label: '朋友圈', badge: initialMoments.items.length || undefined },
            {
              id: 'diary',
              label: '日记与摘录',
              badge:
                Object.keys(notebook.book.notes).length + notebook.book.clips.length || undefined,
            },
          ]}
        />
      </div>

      <div className="flex-1 overflow-hidden">
        {subTab === 'analytics' && (
          <AnalyticsSubView
            initialReport={initialReport}
            sessions={sessions}
            theme={theme}
            demoMode={demoMode}
            onToast={onToast}
          />
        )}
        {subTab === 'duo' && (
          <DuoReportSubView sessions={sessions} demoMode={demoMode} onToast={onToast} />
        )}
        {subTab === 'moments' && (
          <MomentsFeedView
            initialPage={initialMoments}
            demoMode={demoMode}
            onOpenLightbox={onOpenLightbox}
            onToast={onToast}
          />
        )}
        {subTab === 'diary' && (
          <DiarySubView
            workspace={diaryWorkspace}
            notebook={notebook}
            demoMode={demoMode}
            onNotebookUpdated={onNotebookUpdated}
            onJumpToMessage={onJumpToMessage}
            onAskAgentForDay={onAskAgentForDay}
            onAbsorbToMindLoop={onAbsorbToMindLoop}
            onToast={onToast}
          />
        )}
      </div>
    </div>
  );
}

function DuoReportSubView({
  sessions,
  demoMode,
  onToast,
}: {
  sessions: Session[];
  demoMode: boolean;
  onToast: (msg: string) => void;
}) {
  const directSessions = useMemo(
    () => sessions.filter((s) => s.kind === 'direct' && s.message_count > 0),
    [sessions]
  );
  const [selected, setSelected] = useState<{ source: SourceKind; id: string } | null>(() =>
    directSessions[0] ? { source: directSessions[0].source, id: directSessions[0].id } : null
  );
  const [report, setReport] = useState<DuoInteractionReport | null>(null);
  const [loading, setLoading] = useState(false);
  const [exporting, setExporting] = useState(false);

  const selectedObj = useMemo(
    () =>
      selected
        ? (sessions.find((s) => s.source === selected.source && s.id === selected.id) ?? null)
        : null,
    [selected, sessions]
  );

  const latestDuo = useRef(0);
  const runCompute = async (target = selectedObj) => {
    const request = ++latestDuo.current;
    if (!target) return;
    setLoading(true);
    try {
      const rep = await api.computeDuoReport(target.source, target.id, target.title);
      if (request === latestDuo.current) setReport(rep);
    } catch (e) {
      onToast(`生成双人报告失败：${String(e)}`);
    } finally {
      if (request === latestDuo.current) setLoading(false);
    }
  };

  useEffect(() => {
    setReport(null);
    setLoading(false);
    ++latestDuo.current;
    if (selectedObj) {
      void runCompute(selectedObj);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [selectedObj?.id, selectedObj?.source]);

  const fmtReply = (secs?: number | null) => {
    if (!secs) return '暂无样本';
    if (secs < 60) return `${secs} 秒`;
    if (secs < 3600) return `${(secs / 60).toFixed(1)} 分钟`;
    return `${(secs / 3600).toFixed(1)} 小时`;
  };

  const total = Math.max(1, report?.total_messages ?? 1);
  const myPct = report ? Math.round((report.my_messages / total) * 100) : 50;
  const maxMonth = Math.max(1, ...(report?.monthly.map((m) => m.my_count + m.peer_count) ?? [1]));

  return (
    <div className="report-body h-full overflow-y-auto px-6 py-5">
      <div className="mx-auto max-w-5xl space-y-5">
        <Card className="p-4">
          <div className="flex flex-wrap items-center gap-3">
            <span className="text-xs font-medium text-[var(--text-secondary)]">选择好友私聊：</span>
            <SessionCombobox
              sessions={directSessions.length > 0 ? directSessions : sessions}
              value={selected}
              onChange={setSelected}
              demoMode={demoMode}
            />
            <Button
              variant="primary"
              size="sm"
              disabled={!selectedObj || loading}
              onClick={() => void runCompute(selectedObj)}
            >
              <Sparkles className="h-3.5 w-3.5" />
              {loading ? '正在统计…' : '生成双人互动报告'}
            </Button>
            {report && (
              <Button
                variant="secondary"
                size="sm"
                className="ml-auto"
                disabled={exporting}
                onClick={async () => {
                  setExporting(true);
                  try {
                    const out = await api.exportDuoReportHtml(report);
                    onToast(`双人离线纪念页 HTML 已导出：${out}`);
                  } catch (e) {
                    onToast(String(e));
                  } finally {
                    setExporting(false);
                  }
                }}
              >
                <Download className="h-3.5 w-3.5" />
                {exporting ? '正在生成…' : '导出离线纪念页 HTML'}
              </Button>
            )}
          </div>
        </Card>

        {!report ? (
          <Card className="p-10 text-center text-xs text-[var(--text-muted)]">
            {loading
              ? '正在全本地计算双人互动节奏与共同词汇…'
              : '请选择一位好友生成专属双人互动报告。'}
          </Card>
        ) : (
          <>
            <div className="rounded-2xl bg-[var(--bg-hero)] p-6 text-[var(--text-on-hero)]">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <span className="text-[11px] uppercase tracking-[0.2em] text-[var(--rail-accent)]">
                  MOSU · 双人互动纪念卡
                </span>
                <SourceBadge source={report.source} />
              </div>
              <h2 className="font-serif-cjk mt-2 text-2xl font-semibold">
                与「{maskName(report.title, demoMode)}」的 {formatCount(report.total_messages)}{' '}
                条对话
              </h2>
              <p className="mt-1 text-xs opacity-80">
                时间跨度：
                {report.first_message_ts_ms
                  ? formatDateKey(report.first_message_ts_ms)
                  : '—'} 至{' '}
                {report.last_message_ts_ms ? formatDateKey(report.last_message_ts_ms) : '—'} ·
                共同交流 {report.active_days} 天
              </p>
              <div className="mt-4">
                <div className="mb-1 flex justify-between text-xs opacity-90">
                  <span>
                    我 · {formatCount(report.my_messages)} 条（{myPct}%）
                  </span>
                  <span>
                    对方 · {formatCount(report.peer_messages)} 条（{100 - myPct}%）
                  </span>
                </div>
                <div className="flex h-2.5 overflow-hidden rounded-full bg-white/15">
                  <div className="bg-[var(--rail-accent)]" style={{ width: `${myPct}%` }} />
                  <div className="bg-[#55B8DF]" style={{ width: `${100 - myPct}%` }} />
                </div>
              </div>
            </div>

            <div className="grid grid-cols-2 gap-4 md:grid-cols-4">
              <Card className="p-4">
                <div className="text-xs text-[var(--text-muted)]">开启新话题（&gt;4h）</div>
                <div className="font-serif-cjk mt-1 text-xl font-semibold">
                  {report.my_initiations} : {report.peer_initiations}
                </div>
                <div className="mt-0.5 text-[11px] text-[var(--text-muted)]">我先开口 vs 对方</div>
              </Card>
              <Card className="p-4">
                <div className="text-xs text-[var(--text-muted)]">平均回复速度</div>
                <div className="mt-1 text-sm font-semibold text-[var(--text-primary)]">
                  我 {fmtReply(report.my_avg_reply_secs)}
                </div>
                <div className="mt-0.5 text-[11px] text-[var(--text-muted)]">
                  对方 {fmtReply(report.peer_avg_reply_secs)}
                </div>
              </Card>
              <Card className="p-4">
                <div className="text-xs text-[var(--text-muted)]">深夜对话 (23:00–05:00)</div>
                <div className="font-serif-cjk mt-1 text-xl font-semibold">
                  {formatCount(report.late_night_messages)}
                </div>
                <div className="mt-0.5 text-[11px] text-[var(--text-muted)]">条夜间消息</div>
              </Card>
              <Card className="p-4">
                <div className="text-xs text-[var(--text-muted)]">最热聊天日</div>
                <div className="font-mono-code mt-1 text-sm font-semibold text-[var(--text-primary)]">
                  {report.peak_day || '—'}
                </div>
                <div className="mt-0.5 text-[11px] text-[var(--text-muted)]">
                  单日 {formatCount(report.peak_day_count)} 条
                </div>
              </Card>
            </div>

            <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
              <Card className="p-4 space-y-3">
                <div className="text-sm font-semibold text-[var(--text-primary)]">共同高频词</div>
                {report.top_keywords.length === 0 ? (
                  <div className="text-xs text-[var(--text-muted)]">暂无足够文本样本</div>
                ) : (
                  <div className="flex flex-wrap gap-2">
                    {report.top_keywords.map(([word, cnt]) => (
                      <span
                        key={word}
                        className="inline-flex items-center gap-1.5 rounded-full border border-[var(--divider)] bg-[var(--bg-card-elevated)] px-3 py-1 text-xs"
                      >
                        <span className="font-medium text-[var(--text-primary)]">{word}</span>
                        <span className="font-mono-code text-[11px] text-[var(--accent-primary)]">
                          {cnt}
                        </span>
                      </span>
                    ))}
                  </div>
                )}
                <div className="border-t border-[var(--divider)] pt-3">
                  <div className="mb-2 text-xs text-[var(--text-muted)]">消息类型分布</div>
                  <div className="flex flex-wrap gap-2 text-xs">
                    {report.kind_breakdown.map(([k, v]) => (
                      <PillBadge key={k} tone="neutral">
                        {k} {formatCount(v)}
                      </PillBadge>
                    ))}
                  </div>
                </div>
              </Card>

              <Card className="p-4 space-y-2.5">
                <div className="text-sm font-semibold text-[var(--text-primary)]">
                  近期月度互动走势
                </div>
                <div className="space-y-2">
                  {report.monthly.slice(-12).map((m) => {
                    const sum = m.my_count + m.peer_count;
                    const pct = Math.max(4, Math.round((sum / maxMonth) * 100));
                    return (
                      <div
                        key={m.month}
                        className="grid grid-cols-[64px_1fr_54px] items-center gap-2 text-xs"
                      >
                        <span className="font-mono-code text-[11px] text-[var(--text-muted)]">
                          {m.month}
                        </span>
                        <div className="h-2 overflow-hidden rounded-full bg-[var(--bg-card-elevated)]">
                          <div
                            className="h-full rounded-full bg-[var(--accent-primary)]"
                            style={{ width: `${pct}%` }}
                          />
                        </div>
                        <span className="text-right font-mono-code text-[11px] text-[var(--text-secondary)]">
                          {formatCount(sum)}
                        </span>
                      </div>
                    );
                  })}
                </div>
              </Card>
            </div>
          </>
        )}
      </div>
    </div>
  );
}

function AnalyticsSubView({
  initialReport,
  sessions,
  theme,
  demoMode,
  onToast,
}: {
  initialReport: AnalyticsSnapshot;
  sessions: Session[];
  theme: 'light' | 'dark';
  demoMode: boolean;
  onToast: (msg: string) => void;
}) {
  const [report, setReport] = useState<AnalyticsSnapshot>(initialReport);
  const [source, setSource] = useState<SourceKind | null>(null);
  const [session, setSession] = useState<{ source: SourceKind; id: string } | null>(null);
  const [startDate, setStartDate] = useState('');
  const [endDate, setEndDate] = useState('');
  const [running, setRunning] = useState(false);
  const summaryRequest = useRef(0);
  const [aiSummary, setAiSummary] = useState<string | null>(null);
  const [summarizing, setSummarizing] = useState(false);
  const [year, setYear] = useState(String(new Date().getFullYear()));

  const hourlyRef = useRef<HTMLDivElement>(null);
  const monthlyRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    ++summaryRequest.current;
    setAiSummary(null);
    setSummarizing(false);
    setReport(initialReport);
  }, [initialReport]);

  // ECharts interactive charts (reads live Xuan-Paper / Pine-Smoke tokens from CSS)
  useEffect(() => {
    if (!hourlyRef.current) return;
    const chart = echarts.init(hourlyRef.current);
    const css = getComputedStyle(document.documentElement);
    const tok = (name: string) => css.getPropertyValue(name).trim();
    const textColor = tok('--text-secondary'),
      gridColor = tok('--divider'),
      cardBg = tok('--bg-card'),
      primaryInk = tok('--text-primary');
    const lineColor = tok('--accent-primary');
    chart.setOption({
      animation: false,
      tooltip: {
        trigger: 'axis',
        backgroundColor: cardBg,
        borderColor: gridColor,
        textStyle: { color: primaryInk, fontSize: 12 },
      },
      grid: { left: 4, right: 12, top: 16, bottom: 8, containLabel: true },
      xAxis: {
        type: 'category',
        data: report.time_distribution.hourly.map((h) => `${String(h.hour).padStart(2, '0')}:00`),
        axisLabel: { color: textColor, fontSize: 12, hideOverlap: true },
        axisLine: { lineStyle: { color: gridColor } },
      },
      yAxis: {
        type: 'value',
        minInterval: 1,
        axisLabel: { color: textColor, fontSize: 12, hideOverlap: true },
        splitLine: { lineStyle: { color: gridColor, type: 'dashed' } },
      },
      series: [
        {
          name: '消息数',
          type: 'bar',
          data: report.time_distribution.hourly.map((h) => h.count),
          itemStyle: { color: lineColor, borderRadius: [4, 4, 0, 0] },
          barMaxWidth: 20,
        },
      ],
    });
    const observer = new ResizeObserver(() => chart.resize());
    observer.observe(chart.getDom());
    return () => {
      observer.disconnect();
      chart.dispose();
    };
  }, [report, theme]);

  useEffect(() => {
    if (!monthlyRef.current) return;
    const chart = echarts.init(monthlyRef.current);
    const css = getComputedStyle(document.documentElement);
    const tok = (name: string) => css.getPropertyValue(name).trim();
    const textColor = tok('--text-secondary'),
      gridColor = tok('--divider'),
      cardBg = tok('--bg-card'),
      primaryInk = tok('--text-primary');
    const lineColor = tok('--brand-qq');
    chart.setOption({
      animation: false,
      tooltip: {
        trigger: 'axis',
        backgroundColor: cardBg,
        borderColor: gridColor,
        textStyle: { color: primaryInk, fontSize: 12 },
      },
      grid: { left: 46, right: 16, top: 20, bottom: 28 },
      xAxis: {
        type: 'category',
        data: report.time_distribution.monthly.map((m) => m.month),
        axisLabel: { color: textColor, fontSize: 12, hideOverlap: true },
        axisLine: { lineStyle: { color: gridColor } },
      },
      yAxis: {
        type: 'value',
        minInterval: 1,
        axisLabel: { color: textColor, fontSize: 12, hideOverlap: true },
        splitLine: { lineStyle: { color: gridColor, type: 'dashed' } },
      },
      series: [
        {
          name: '月度消息量',
          type: 'line',
          smooth: 0.25,
          data: report.time_distribution.monthly.map((m) => m.count),
          lineStyle: { color: lineColor, width: 2 },
          itemStyle: { color: lineColor },
          areaStyle: {
            color: lineColor,
            opacity: 0.12,
          },
        },
      ],
    });
    const observer = new ResizeObserver(() => chart.resize());
    observer.observe(chart.getDom());
    return () => {
      observer.disconnect();
      chart.dispose();
    };
  }, [report, theme]);

  const handleRun = async () => {
    setRunning(true);
    try {
      const next = await api.computeAnalytics(
        session ? session.source : source,
        session ? session.id : null,
        parseDateStartMs(startDate),
        parseDateEndMs(endDate),
        []
      );
      ++summaryRequest.current;
      setSummarizing(false);
      setReport(next);
      setAiSummary(null);
      onToast(`分析完成，采样 ${formatCount(next.sampled_messages)} 条消息`);
    } catch (e) {
      onToast(`分析失败：${String(e)}`);
    } finally {
      setRunning(false);
    }
  };

  const peakHour = useMemo(() => {
    const best = report.time_distribution.hourly.reduce(
      (acc, cur) => (cur.count > acc.count ? cur : acc),
      { hour: 0, count: 0 }
    );
    return best.count > 0 ? `${String(best.hour).padStart(2, '0')}:00` : '—';
  }, [report]);

  return (
    <div className="report-body h-full overflow-y-auto px-6 py-5">
      <div className="mx-auto max-w-6xl space-y-5">
        {/* Filter Bar */}
        <Card className="p-4">
          <div className="flex flex-wrap items-center gap-2.5">
            <select
              value={source ?? 'all'}
              onChange={(e) => {
                const v = e.target.value === 'all' ? null : (e.target.value as SourceKind);
                setSource(v);
                if (v && session && session.source !== v) setSession(null);
              }}
              className="h-8 rounded-lg border border-[var(--divider)] bg-[var(--bg-input)] px-2.5 text-xs"
            >
              <option value="all">全部平台</option>
              <option value="wechat">微信 WeChat</option>
              <option value="qqnt">QQ NT</option>
            </select>
            <SessionCombobox
              sessions={sessions}
              value={session}
              onChange={(s) => {
                setSession(s);
                if (s) setSource(s.source);
              }}
              demoMode={demoMode}
              sourceFilter={source}
            />
            <Input
              type="date"
              value={startDate}
              onChange={(e) => setStartDate(e.target.value)}
              className="w-[136px] text-xs"
            />
            <span className="text-xs text-[var(--text-muted)]">至</span>
            <Input
              type="date"
              value={endDate}
              onChange={(e) => setEndDate(e.target.value)}
              className="w-[136px] text-xs"
            />
            <Button variant="primary" size="sm" disabled={running} onClick={() => void handleRun()}>
              <Play className="h-3.5 w-3.5" />
              {running ? '计算中…' : '运行分析'}
            </Button>
            <div className="ml-auto flex items-center gap-1.5">
              <Input
                value={year}
                onChange={(e) => setYear(e.target.value)}
                className="w-20 font-mono-code text-xs"
                placeholder="年份"
              />
              <Button
                variant="secondary"
                size="sm"
                onClick={async () => {
                  try {
                    const out = await api.exportAnnualReport(year || '2026', report);
                    onToast(`年度回顾 HTML 已导出：${out}`);
                  } catch (e) {
                    onToast(String(e));
                  }
                }}
              >
                <Download className="h-3.5 w-3.5" />
                导出年度回顾
              </Button>
            </div>
          </div>
        </Card>

        {/* Editorial Hairline Metric Ledger */}
        <Card className="grid grid-cols-2 divide-y divide-[var(--divider-subtle)] overflow-hidden md:grid-cols-4 md:divide-x md:divide-y-0">
          <div className="px-5 py-4">
            <div className="text-xs text-[var(--text-muted)]">消息总数</div>
            <div className="font-serif-cjk mt-1 text-2xl font-semibold tabular-nums-strict text-[var(--text-primary)]">
              {formatCount(report.overview.total_messages)}
            </div>
          </div>
          <div className="px-5 py-4">
            <div className="text-xs text-[var(--text-muted)]">活跃会话</div>
            <div className="font-serif-cjk mt-1 text-2xl font-semibold tabular-nums-strict text-[var(--text-primary)]">
              {formatCount(report.overview.total_sessions)}
            </div>
          </div>
          <div className="px-5 py-4">
            <div className="text-xs text-[var(--text-muted)]">峰值时段</div>
            <div className="font-serif-cjk mt-1 text-2xl font-semibold tabular-nums-strict text-[var(--text-primary)]">
              {peakHour}
            </div>
          </div>
          <div className="px-5 py-4">
            <div className="text-xs text-[var(--text-muted)]">情绪正向占比</div>
            <div className="font-serif-cjk mt-1 text-2xl font-semibold tabular-nums-strict text-[var(--text-primary)]">
              {report.sentiment_summary.positive +
                report.sentiment_summary.neutral +
                report.sentiment_summary.negative >
              0
                ? `${Math.round(report.sentiment_summary.positive_rate * 100)}%`
                : '—'}
            </div>
          </div>
        </Card>

        {/* Interactive ECharts */}
        <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
          <Card className="p-4">
            <div className="mb-2 flex items-center justify-between">
              <h3 className="font-serif-cjk text-base font-semibold">24 小时活跃分布</h3>
              <span className="text-xs text-[var(--text-muted)]">按小时统计消息数</span>
            </div>
            <div
              ref={hourlyRef}
              role="img"
              aria-label={'24 小时消息分布，最活跃时段 ' + peakHour}
              className="h-64 w-full"
            />
          </Card>
          <Card className="p-4">
            <div className="mb-2 flex items-center justify-between">
              <h3 className="font-serif-cjk text-base font-semibold">月度消息趋势</h3>
              <span className="text-xs text-[var(--text-muted)]">按自然月统计</span>
            </div>
            <div ref={monthlyRef} role="img" aria-label="月度消息量趋势" className="h-64 w-full" />
          </Card>
        </div>

        {/* Rankings + Keywords + AI Insight */}
        <div className="grid grid-cols-1 gap-4 lg:grid-cols-12">
          <Card className="p-4 lg:col-span-5">
            <h3 className="font-serif-cjk text-base font-semibold">活跃会话排行</h3>
            <div className="mt-3 space-y-2">
              {report.top_sessions.slice(0, 10).map((s, idx) => (
                <div
                  key={`${s.source}:${s.session_id}`}
                  className="flex items-center justify-between gap-2 text-xs"
                >
                  <div className="flex min-w-0 items-center gap-2">
                    <span className="w-5 font-mono-code text-[var(--text-muted)]">{idx + 1}.</span>
                    <SourceBadge source={s.source} compact />
                    <span className="truncate font-medium">{maskName(s.title, demoMode)}</span>
                  </div>
                  <span className="shrink-0 font-mono-code text-[var(--text-secondary)]">
                    {formatCount(s.message_count)}
                  </span>
                </div>
              ))}
            </div>
          </Card>

          <Card className="p-4 lg:col-span-4">
            <h3 className="font-serif-cjk text-base font-semibold">高频词</h3>
            <div className="mt-3 flex flex-wrap gap-1.5">
              {report.top_keywords.slice(0, 24).map((kw) => (
                <PillBadge key={kw.word} tone="neutral">
                  {maskContent(kw.word, demoMode)} · {kw.count}
                </PillBadge>
              ))}
            </div>
          </Card>

          <Card className="p-4 lg:col-span-3">
            <div className="flex items-center justify-between">
              <h3 className="font-serif-cjk text-base font-semibold">AI 统计洞察</h3>
              <Button
                variant="secondary"
                size="xs"
                disabled={summarizing || demoMode}
                onClick={async () => {
                  const id = ++summaryRequest.current;
                  setSummarizing(true);
                  try {
                    const text = await api.summarizeAnalytics(
                      report,
                      session ? session.id : '全库范围'
                    );
                    if (id === summaryRequest.current) setAiSummary(text);
                  } catch (e) {
                    onToast(String(e));
                  } finally {
                    if (id === summaryRequest.current) setSummarizing(false);
                  }
                }}
              >
                <Sparkles className="h-3 w-3 text-[var(--accent-primary)]" />
                {summarizing ? '生成中…' : '生成摘要'}
              </Button>
            </div>
            <div className="mt-3 text-xs leading-relaxed text-[var(--text-secondary)] whitespace-pre-wrap">
              <RoleInfo field="analytics_model" />
              {aiSummary
                ? maskContent(aiSummary, demoMode)
                : '基于当前筛选结果的离线统计指标生成中文洞察，不上传原始聊天正文。'}
            </div>
          </Card>
        </div>
      </div>
    </div>
  );
}

function DiarySubView({
  workspace,
  notebook,
  demoMode,
  onNotebookUpdated,
  onJumpToMessage,
  onAskAgentForDay,
  onAbsorbToMindLoop,
  onToast,
}: {
  workspace: DiaryWorkspace;
  notebook: NotebookLoadResult;
  demoMode: boolean;
  onNotebookUpdated: (nb: NotebookLoadResult) => void;
  onJumpToMessage: (source: SourceKind, sessionId: string, messageId: string) => void;
  onAskAgentForDay: (date: string) => void;
  onAbsorbToMindLoop?: (payload: {
    sourceKey: string;
    sourceKind: 'diary_draft' | 'memory_candidate' | 'chat_excerpt';
    title: string;
    content: string;
  }) => void;
  onToast: (msg: string) => void;
}) {
  const { selectedDate, setSelectedDate, edits, setEdits } = workspace;
  const [calYear, setCalYear] = useState(new Date().getFullYear());
  const [calMonth, setCalMonth] = useState(new Date().getMonth());
  const [draftDates, setDraftDates] = useState<string[]>([]);
  const refreshDates = useCallback(() => {
    let active = true;
    if (!demoMode)
      api
        .diaryDates()
        .then((d) => {
          if (active) setDraftDates(d);
        })
        .catch(() => {});
    return () => {
      active = false;
    };
  }, [demoMode]);
  useEffect(refreshDates, [refreshDates]);
  const [reading, setReading] = useState(false);
  const saved = notebook.book.notes[selectedDate] ?? '';
  const edit = edits[selectedDate];
  const body = edit?.value ?? saved;
  const changedElsewhere = !!edit && edit.base !== saved && body !== saved;
  const setBody = (next: string | ((s: string) => string)) => {
    setEdits((prev) => {
      const value = typeof next === 'string' ? next : next(prev[selectedDate]?.value ?? saved);
      return { ...prev, [selectedDate]: { value, base: prev[selectedDate]?.base ?? saved } };
    });
    setReading(false);
  };
  function clearEdit(date: string) {
    setEdits((prev) => {
      const next = { ...prev };
      delete next[date];
      return next;
    });
  }
  const [page, setPage] = useState<{
    date: string;
    offset: number;
    result?: DiaryDay;
    error?: string;
  }>();
  const [request, setRequest] = useState({ date: '', offset: 0 });
  const offset = request.date === selectedDate ? request.offset : 0;
  const current = !demoMode && page?.date === selectedDate && page.offset === offset ? page : null;
  const day = current?.result;
  const dayMessages = day?.messages ?? [];
  const [showAll, setShowAll] = useState(false);
  const [clipFilter, setClipFilter] = useState('');
  const [confirmDelete, setConfirmDelete] = useState(false);

  useEffect(() => {
    setReading(false);
    const month = new Date(selectedDate + 'T12:00:00');
    setCalYear(month.getFullYear());
    setCalMonth(month.getMonth());
    setConfirmDelete(false);
  }, [selectedDate]);

  useEffect(() => {
    if (demoMode) return;
    let cancelled = false;
    setPage(undefined);
    api
      .diaryDay(selectedDate, offset)
      .then((result) => {
        if (!cancelled) setPage({ date: selectedDate, offset, result });
      })
      .catch((err) => {
        if (!cancelled) setPage({ date: selectedDate, offset, error: String(err) });
      });
    return () => {
      cancelled = true;
    };
  }, [selectedDate, offset, request, demoMode]);

  const calendarDays = useMemo(() => {
    const firstDay = new Date(calYear, calMonth, 1);
    const startWeekday = (firstDay.getDay() + 6) % 7;
    const daysInMonth = new Date(calYear, calMonth + 1, 0).getDate();
    const cells: (number | null)[] = Array(startWeekday).fill(null);
    for (let d = 1; d <= daysInMonth; d++) cells.push(d);
    return cells;
  }, [calYear, calMonth]);

  const filteredClips = useMemo(() => {
    const q = clipFilter.trim().toLowerCase();
    return notebook.book.clips.filter(
      (c) => !q || c.body.toLowerCase().includes(q) || c.who.toLowerCase().includes(q)
    );
  }, [notebook.book.clips, clipFilter]);

  return (
    <div className="diary-layout flex h-full overflow-hidden">
      {/* Left: Calendar + Clips */}
      <aside className="flex w-[300px] shrink-0 flex-col border-r border-[var(--divider)] bg-[var(--bg-sidebar)] overflow-y-auto p-4 space-y-5">
        <div>
          <div className="mb-2 flex items-center justify-between">
            <button
              type="button"
              onClick={() => {
                if (calMonth === 0) {
                  setCalYear((y) => y - 1);
                  setCalMonth(11);
                } else setCalMonth((m) => m - 1);
              }}
              className="rounded p-1 hover:bg-[var(--surface-hover)] cursor-pointer"
            >
              <ChevronLeft className="h-4 w-4" />
            </button>
            <span className="font-serif-cjk text-sm font-semibold">
              {calYear} 年 {String(calMonth + 1).padStart(2, '0')} 月
            </span>
            <button
              type="button"
              onClick={() => {
                if (calMonth === 11) {
                  setCalYear((y) => y + 1);
                  setCalMonth(0);
                } else setCalMonth((m) => m + 1);
              }}
              className="rounded p-1 hover:bg-[var(--surface-hover)] cursor-pointer"
            >
              <ChevronRight className="h-4 w-4" />
            </button>
          </div>
          <div className="grid grid-cols-7 gap-1 text-center text-[11px] text-[var(--text-muted)]">
            {['一', '二', '三', '四', '五', '六', '日'].map((w) => (
              <div key={w} className="py-1">
                {w}
              </div>
            ))}
            {calendarDays.map((day, idx) => {
              if (!day) return <div key={idx} />;
              const dateKey = `${calYear}-${String(calMonth + 1).padStart(2, '0')}-${String(
                day
              ).padStart(2, '0')}`;
              const active = dateKey === selectedDate;
              const hasNote = !demoMode && Boolean(notebook.book.notes[dateKey]?.trim());
              const hasDraft = !demoMode && draftDates.includes(dateKey);
              return (
                <button
                  key={dateKey}
                  title={dateKey + (hasNote ? ' · 已存档' : '') + (hasDraft ? ' · 有草稿' : '')}
                  type="button"
                  onClick={() => setSelectedDate(dateKey)}
                  className={`relative flex h-8 items-center justify-center rounded-lg text-xs cursor-pointer ${
                    active
                      ? 'bg-[var(--accent-action)] font-semibold text-white'
                      : 'hover:bg-[var(--surface-hover)] text-[var(--text-primary)]'
                  }`}
                >
                  {day}
                  {hasDraft && !active && (
                    <span className="absolute right-1 top-1 h-1.5 w-1.5 rounded-full border border-[var(--accent-primary)]" />
                  )}
                  {hasNote && !active && (
                    <span className="absolute bottom-1 h-1 w-1 rounded-full bg-[var(--accent-primary)]" />
                  )}
                </button>
              );
            })}
          </div>
        </div>

        {!demoMode && draftDates.length > 0 && (
          <div className="space-y-2 border-t border-[var(--divider)] pt-4">
            <h3 className="text-xs font-medium">最近的日记草稿</h3>
            <div className="flex flex-wrap gap-1">
              {draftDates.slice(0, 5).map((date) => (
                <Button variant="ghost" size="xs" key={date} onClick={() => setSelectedDate(date)}>
                  {date}
                </Button>
              ))}
            </div>
          </div>
        )}
        <div className="space-y-2 border-t border-[var(--divider)] pt-4">
          <div className="flex items-center justify-between text-xs font-medium">
            <span>摘录库 ({notebook.book.clips.length})</span>
          </div>
          <Input
            value={clipFilter}
            onChange={(e) => setClipFilter(e.target.value)}
            placeholder="检索摘录内容或发送者…"
            className="text-xs"
          />
          <div className="space-y-2 max-h-[340px] overflow-y-auto">
            {filteredClips.map((clip) => (
              <div
                key={`${clip.source}:${clip.session}:${clip.id}`}
                className="rounded-lg border border-[var(--divider)] bg-[var(--bg-card)] p-2.5 text-xs"
              >
                <div className="flex items-center justify-between text-[10px] text-[var(--text-muted)]">
                  <span>{maskName(clip.who, demoMode)}</span>
                  <span className="font-mono-code">{formatDateKey(clip.at)}</span>
                </div>
                <div className="mt-1 line-clamp-3 text-[var(--text-primary)]">
                  {maskContent(clip.body, demoMode)}
                </div>
                <div className="mt-1.5 flex items-center justify-between">
                  <button
                    type="button"
                    onClick={() => onJumpToMessage(clip.source, clip.session, clip.id)}
                    className="inline-flex items-center gap-0.5 text-[11px] text-[var(--accent-primary)] hover:underline cursor-pointer"
                  >
                    回原文
                    <ArrowUpRight className="h-3 w-3" />
                  </button>
                  <button
                    type="button"
                    onClick={async () => {
                      const next = await api.removeClip(clip.source, clip.session, clip.id);
                      onNotebookUpdated(next);
                    }}
                    className="text-[11px] text-[var(--text-muted)] hover:text-[var(--status-err)] cursor-pointer"
                  >
                    删除
                  </button>
                </div>
              </div>
            ))}
          </div>
        </div>
      </aside>

      {/* Right: Editor & Day Messages */}
      <div className="flex-1 overflow-y-auto p-6">
        <div className="mx-auto max-w-3xl space-y-5">
          {notebook.problem && (
            <div className="rounded-xl border border-[var(--status-err)]/30 bg-[var(--status-err)]/10 p-3 text-xs text-[var(--status-err)]">
              {notebook.problem}
            </div>
          )}

          <Card className="p-5 space-y-4">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex flex-wrap items-center gap-2.5">
                <Calendar className="h-4 w-4 text-[var(--accent-primary)]" />
                <h2 className="font-serif-cjk text-xl font-semibold">{selectedDate}</h2>
                <PillBadge tone="neutral">
                  {body !== saved ? '未保存' : saved ? '已存档' : '新日记'}
                </PillBadge>
              </div>
              <div className="flex items-center gap-1.5">
                <Input
                  type="date"
                  value={selectedDate}
                  onChange={(e) => e.target.value && setSelectedDate(e.target.value)}
                  className="w-[136px] text-xs"
                />
                <Button variant="ghost" size="xs" onClick={() => setSelectedDate(todayDateKey())}>
                  今天
                </Button>
              </div>
            </div>

            {!demoMode && (
              <DiaryStudio
                onChange={refreshDates}
                key={selectedDate}
                date={selectedDate}
                onJump={onJumpToMessage}
                onAbsorbDraft={
                  onAbsorbToMindLoop
                    ? (draftId, draftDate, text) =>
                        onAbsorbToMindLoop({
                          sourceKey: `diary_draft:${draftId}`,
                          sourceKind: 'diary_draft',
                          title: `日记草稿 · ${draftDate}`,
                          content: text,
                        })
                    : undefined
                }
                onToast={onToast}
                onInsert={(text) => {
                  setBody((prev) => (prev.trim() ? prev + '\n\n' + text : text));
                  onToast('已追加到编辑区，保存后生效');
                }}
              />
            )}
            {!demoMode && changedElsewhere && (
              <div className="space-y-2 text-xs text-[var(--status-warn)]" role="alert">
                <p>这一天的正文已在其他地方更新。可以复制当前编辑内容，或合并最新正文。</p>
                <Button
                  variant="secondary"
                  size="xs"
                  onClick={() =>
                    setEdits((prev) => ({
                      ...prev,
                      [selectedDate]: { base: saved, value: saved + '\n\n' + body },
                    }))
                  }
                >
                  保留两份正文
                </Button>
                <Button variant="ghost" size="xs" onClick={() => clearEdit(selectedDate)}>
                  放弃本次编辑
                </Button>
              </div>
            )}
            {!demoMode && (
              <DiaryMemories
                key={'mem-' + selectedDate}
                date={selectedDate}
                events={day?.events ?? []}
                onJump={onJumpToMessage}
                onAbsorbMemory={
                  onAbsorbToMindLoop
                    ? (memoryId, memDate, text, category) =>
                        onAbsorbToMindLoop({
                          sourceKey: `memory_candidate:${memoryId}`,
                          sourceKind: 'memory_candidate',
                          title: `记忆 · ${category} · ${memDate}`,
                          content: text,
                        })
                    : undefined
                }
              />
            )}
            {!demoMode && (
              <DiaryReview
                notes={notebook.book.notes}
                key={'review-' + selectedDate}
                date={selectedDate}
                onDay={setSelectedDate}
                onToast={onToast}
              />
            )}
            {reading || demoMode ? (
              <article className="diary-prose">
                {demoMode ? '演示模式下隐藏日记正文' : body || '还没有正文'}
              </article>
            ) : (
              <textarea
                aria-label="日记正文"
                rows={7}
                value={body}
                onChange={(e) => setBody(e.target.value)}
                placeholder="记录这一天的聊天回忆、复盘或想法…"
                className="w-full rounded-xl border border-[var(--divider)] bg-[var(--bg-input)] p-3.5 text-sm leading-relaxed text-[var(--text-primary)] placeholder:text-[var(--text-muted)] focus:border-[var(--accent-primary)] focus:outline-none"
              />
            )}

            {!demoMode && (
              <div className="flex flex-wrap items-center gap-2">
                <Button
                  variant="primary"
                  disabled={changedElsewhere || !!notebook.problem}
                  size="sm"
                  onClick={async () => {
                    try {
                      const next = await api.saveDiaryNote(selectedDate, body, saved);
                      setEdits((prev) => {
                        const updated = { ...prev };
                        if (updated[selectedDate]?.value === body) delete updated[selectedDate];
                        return updated;
                      });
                      onNotebookUpdated(next);
                      onToast(`已保存 ${selectedDate} 日记`);
                    } catch (e) {
                      onToast(String(e));
                    }
                  }}
                >
                  <Save className="h-3.5 w-3.5" />
                  保存日记
                </Button>
                <Button variant="ghost" size="sm" onClick={() => setReading(!reading)}>
                  {reading ? '继续编辑' : '阅读'}
                </Button>
                <Button
                  variant="secondary"
                  size="sm"
                  disabled={!body.trim()}
                  onClick={async () => {
                    try {
                      const out = await api.exportDiaryMarkdown(selectedDate, body);
                      onToast(`已导出 Markdown：${out}`);
                    } catch (e) {
                      onToast(String(e));
                    }
                  }}
                >
                  <Download className="h-3.5 w-3.5" />
                  导出 Markdown
                </Button>
                <Button
                  variant="secondary"
                  size="sm"
                  disabled={!body.trim()}
                  onClick={async () => {
                    try {
                      const out = await api.exportDiarySvg(selectedDate, body);
                      onToast(`已导出日记 SVG：${out}`);
                    } catch (e) {
                      onToast(String(e));
                    }
                  }}
                >
                  <FileImage className="h-3.5 w-3.5" />
                  导出 SVG 海报
                </Button>
                {notebook.book.notes[selectedDate] &&
                  (confirmDelete ? (
                    <Button
                      variant="danger"
                      size="sm"
                      onClick={async () => {
                        const next = await api.deleteDiaryNote(selectedDate);
                        onNotebookUpdated(next);
                        clearEdit(selectedDate);
                        setConfirmDelete(false);
                        onToast('已删除该日日记');
                      }}
                    >
                      确认永久删除
                    </Button>
                  ) : (
                    <Button variant="ghost" size="sm" onClick={() => setConfirmDelete(true)}>
                      <Trash2 className="h-3.5 w-3.5" />
                      删除
                    </Button>
                  ))}
              </div>
            )}
          </Card>

          <Card className="p-4 space-y-3">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div>
                <h3 className="font-serif-cjk text-sm font-semibold">当天聊天素材</h3>
              </div>
              <div className="flex flex-wrap items-center gap-2">
                <Button
                  variant="secondary"
                  size="xs"
                  disabled={dayMessages.length === 0}
                  onClick={() => {
                    const excerpt = dayMessages
                      .slice(0, 6)
                      .map(
                        (m) =>
                          `> ${m.is_self ? '我' : maskName(m.sender_name, demoMode)}（${formatDateTime(
                            m.timestamp_ms
                          ).slice(11)}）：${maskContent(m.content, demoMode)}`
                      )
                      .join('\n');
                    setBody((prev) => (prev.trim() ? `${prev}\n\n${excerpt}` : excerpt));
                    onToast('已插入最多 6 条当天原文');
                  }}
                >
                  插入本页前 6 条
                </Button>
                <Button
                  variant="secondary"
                  size="xs"
                  onClick={() => onAskAgentForDay(selectedDate)}
                >
                  <Sparkles className="h-3.5 w-3.5 text-[var(--accent-primary)]" />
                  请管家整理当天线索
                </Button>
              </div>
            </div>
            <div className="flex flex-wrap items-center justify-between gap-2 text-xs text-[var(--text-secondary)]">
              <span role="status">
                {demoMode
                  ? '演示模式下隐藏聊天素材'
                  : current?.error ||
                    (!day
                      ? '正在读取本地索引…'
                      : `微信 ${day.wechat} · QQ ${day.qqnt} · ${day.sessions} 个会话 · 我发出 ${day.sent} 条`)}
              </span>
              {!demoMode && (
                <div className="flex flex-wrap items-center gap-2">
                  {day && day.total > 0 && (
                    <span>
                      {offset + 1}–{offset + dayMessages.length} / {day.total}
                    </span>
                  )}
                  <Button
                    variant="ghost"
                    size="xs"
                    disabled={!offset}
                    onClick={() =>
                      setRequest({ date: selectedDate, offset: Math.max(0, offset - 50) })
                    }
                  >
                    上一页
                  </Button>
                  <Button
                    variant="ghost"
                    size="xs"
                    disabled={!day || offset + dayMessages.length >= day.total}
                    onClick={() => setRequest({ date: selectedDate, offset: offset + 50 })}
                  >
                    下一页
                  </Button>
                  <Button
                    variant="ghost"
                    size="xs"
                    onClick={() => setRequest({ date: selectedDate, offset: 0 })}
                  >
                    刷新
                  </Button>
                </div>
              )}
            </div>
            {day && day.events.length > 0 && (
              <section className="space-y-2">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <h4 className="text-sm font-medium">本地筛选 · {day.events.length} 条候选线索</h4>
                  {day.events.length > 4 && (
                    <Button size="xs" variant="ghost" onClick={() => setShowAll(!showAll)}>
                      {showAll ? '收起' : '展开全部'}
                    </Button>
                  )}
                </div>
                {day.events.slice(0, showAll ? undefined : 4).map(({ label, evidence: m }) => (
                  <button
                    type="button"
                    key={m.source + m.id}
                    onClick={() => onJumpToMessage(m.source, m.session_id, m.id)}
                    title="查看聊天原文"
                    className="flex w-full items-baseline gap-2 rounded-md py-2 text-left text-sm hover:bg-[var(--surface-hover)]"
                  >
                    <span className="shrink-0 text-xs tabular-nums text-[var(--text-secondary)]">
                      {formatDateTime(m.timestamp_ms).slice(11)}
                    </span>
                    <span className="shrink-0 text-xs text-[var(--accent-primary)]">{label}</span>
                    <span className="min-w-0 break-all line-clamp-2">
                      {m.is_self ? '我' : m.sender_name} · {m.content}
                    </span>
                    <ArrowUpRight className="ml-auto h-4 w-4 shrink-0" />
                  </button>
                ))}
              </section>
            )}
            <div className="divide-y divide-[var(--divider)]">
              {dayMessages.map((m) => (
                <div
                  key={`${m.source}:${m.id}`}
                  className="flex items-start justify-between gap-3 py-2 text-xs"
                >
                  <div className="min-w-0">
                    <div className="flex items-center gap-1.5 text-xs text-[var(--text-muted)]">
                      <SourceBadge source={m.source} compact />
                      <span className="font-medium text-[var(--text-secondary)]">
                        {m.is_self ? '我' : maskName(m.sender_name, demoMode)}
                      </span>
                      <span className="font-mono-code">
                        {formatDateTime(m.timestamp_ms).slice(11)}
                      </span>
                    </div>
                    <div className="mt-0.5 break-all text-[var(--text-primary)]">
                      {maskContent(m.content, demoMode)}
                    </div>
                  </div>
                  <button
                    type="button"
                    onClick={() => onJumpToMessage(m.source, m.session_id, m.id)}
                    className="shrink-0 text-xs text-[var(--accent-primary)] hover:underline cursor-pointer"
                  >
                    回原文
                  </button>
                </div>
              ))}
              {day?.total === 0 && (
                <div className="py-6 text-center text-xs text-[var(--text-muted)]">
                  {selectedDate} 当天索引中没有聊天记录
                </div>
              )}
            </div>
          </Card>
        </div>
      </div>
    </div>
  );
}
