import { useMemo, useState } from 'react';
import {
  AlertCircle,
  ArrowRight,
  ArrowUpRight,
  Bookmark,
  Camera,
  CheckCircle2,
  Clock,
  HeartHandshake,
  MessageSquare,
  RefreshCw,
  Search,
  Shield,
  Sparkles,
} from 'lucide-react';
import type {
  ChatMessage,
  GlobalUiState,
  LoadedSnapshot,
  PrimaryWorkspace,
  SourceFreshness,
  SourceKind,
} from '@/types/mosu';
import { formatCount, formatDateTime, formatShortTime } from '@/lib/format';
import { maskContent, maskName } from '@/lib/demo';
import { ContactAvatar } from '@/components/ContactAvatar';
import { Button, PillBadge, RollingMetric, SourceBadge } from '@/components/ui';

export function HomeView({
  snapshot,
  ui,
  onNavigate,
  onOpenSearch,
  onOpenSession,
  onJumpToMessage,
  onClipMessage,
  onToggleDemo,
}: {
  snapshot: LoadedSnapshot;
  ui: GlobalUiState;
  onNavigate: (tab: PrimaryWorkspace, sub?: string) => void;
  onOpenSearch: () => void;
  onOpenSession: (source: SourceKind, sessionId: string) => void;
  onJumpToMessage: (source: SourceKind, sessionId: string, messageId: string) => void;
  onClipMessage: (msg: ChatMessage) => void;
  onToggleDemo: () => void;
}) {
  const [memoryIdx, setMemoryIdx] = useState(0);
  const [sessionFilter, setSessionFilter] = useState<'all' | SourceKind>('all');

  const textMemories = useMemo(
    () =>
      snapshot.all_messages.filter(
        (m) => m.kind === 'text' && m.content.trim().length >= 6
      ),
    [snapshot.all_messages]
  );

  const currentMemory =
    textMemories.length > 0 ? textMemories[memoryIdx % textMemories.length] : null;

  const overview = snapshot.report.overview;
  const total = Math.max(1, overview.total_messages);
  const selfRatio = ((overview.my_messages / total) * 100).toFixed(1);
  const wechatPct = Math.round((overview.by_source.wechat / total) * 100);
  const qqPct = Math.max(0, 100 - wechatPct);

  const recentSessions = useMemo(() => {
    const filtered =
      sessionFilter === 'all'
        ? snapshot.sessions
        : snapshot.sessions.filter((s) => s.source === sessionFilter);
    return filtered.slice(0, 9);
  }, [snapshot.sessions, sessionFilter]);

  return (
    <div className="h-full overflow-y-auto px-6 py-6">
      <div className="mx-auto max-w-6xl space-y-7">
        {ui.archive_error && (
          <div className="flex flex-wrap items-center justify-between gap-3 rounded-2xl border border-[var(--status-err)]/35 bg-[var(--status-err)]/10 px-4 py-3 text-xs text-[var(--status-err)]">
            <div className="flex items-start gap-2 min-w-0">
              <AlertCircle className="mt-0.5 h-4 w-4 shrink-0" />
              <div className="min-w-0">
                <div className="font-semibold">
                  本地索引读取失败（未回退为演示数据，以保护原归档状态）
                </div>
                <div className="mt-0.5 break-all opacity-90">
                  {ui.demo_mode ? '请关闭演示脱敏后前往数据中心排查索引文件。' : ui.archive_error}
                </div>
              </div>
            </div>
            <Button variant="secondary" size="xs" onClick={() => onNavigate('data', 'sync')}>
              前往数据中心排查
            </Button>
          </div>
        )}

        {/* Magazine Editorial Masthead: Memory Folio + Integrated Archive Monument */}
        <section
          className="mosu-hero-surface relative overflow-hidden rounded-2xl border border-white/10 p-6 sm:p-7"
          style={{ boxShadow: 'var(--shadow-elevated)' }}
        >
          <div className="grid grid-cols-1 gap-7 lg:grid-cols-12">
            {/* Left: Editorial Memory Folio with Vertical Cinnabar Seal */}
            <div className="flex gap-4 lg:col-span-7">
              <div
                aria-hidden="true"
                className="mosu-vertical-seal hidden h-fit shrink-0 rounded-md px-1 py-2 font-serif-cjk text-[11px] font-semibold sm:block"
              >
                卷宗拾遗
              </div>
              <div className="flex min-w-0 flex-1 flex-col justify-between">
                <div>
                  <div className="flex flex-wrap items-center gap-2 text-xs text-[var(--text-on-hero-muted)]">
                    <span className="font-mono-code tabular-nums-strict">
                      {currentMemory ? formatDateTime(currentMemory.timestamp_ms) : '本地个人档案'}
                    </span>
                    {currentMemory && (
                      <>
                        <span className="opacity-45">·</span>
                        <span className="font-medium text-[var(--text-on-hero)]">
                          {currentMemory.is_self
                            ? '我'
                            : maskName(currentMemory.sender_name, ui.demo_mode)}
                        </span>
                      </>
                    )}
                  </div>
                  <blockquote className="font-serif-cjk mt-3.5 max-w-[38ch] text-2xl leading-[1.6] font-medium text-[var(--text-on-hero)]">
                    {currentMemory
                      ? `“${maskContent(currentMemory.content, ui.demo_mode)}”`
                      : '接入你的微信或 QQ NT 本地索引，让重要对话、图片与文件随时可回溯。'}
                  </blockquote>
                </div>

                <div className="mt-6 flex flex-wrap items-center gap-2">
                  {currentMemory && (
                    <>
                      <button
                        type="button"
                        onClick={() =>
                          onJumpToMessage(
                            currentMemory.source,
                            currentMemory.session_id,
                            currentMemory.id
                          )
                        }
                        className="inline-flex h-8 items-center gap-1.5 rounded-full bg-[var(--rail-accent)] px-4 text-xs font-semibold text-[var(--bg-hero-deep)] transition-opacity hover:opacity-92 active:scale-[0.98] cursor-pointer"
                      >
                        回到原文
                        <ArrowUpRight className="h-3.5 w-3.5" />
                      </button>
                      <button
                        type="button"
                        onClick={() => setMemoryIdx((i) => i + 1)}
                        className="inline-flex h-8 items-center gap-1.5 rounded-full border border-white/15 bg-white/8 px-3.5 text-xs font-medium text-[var(--text-on-hero)] transition-colors hover:bg-white/16 cursor-pointer"
                      >
                        <RefreshCw className="h-3.5 w-3.5" />
                        换一页
                      </button>
                      <button
                        type="button"
                        onClick={() => onClipMessage(currentMemory)}
                        className="inline-flex h-8 items-center gap-1.5 rounded-full border border-white/12 bg-white/6 px-3.5 text-xs font-medium text-[var(--text-on-hero)] transition-colors hover:bg-white/14 cursor-pointer"
                      >
                        <Bookmark className="h-3.5 w-3.5" />
                        摘录
                      </button>
                    </>
                  )}
                  {ui.using_demo_fallback && (
                    <button
                      type="button"
                      onClick={() => onNavigate('data', 'sync')}
                      className="inline-flex h-8 items-center gap-1.5 rounded-full border border-white/25 px-3.5 text-xs font-medium text-[var(--text-on-hero)] hover:bg-white/10 cursor-pointer"
                    >
                      接入真实记录
                    </button>
                  )}
                </div>
              </div>
            </div>

            {/* Right: Integrated Archive Monument (replaces redundant KPI card wall) */}
            <div className="flex flex-col justify-between rounded-2xl border border-white/10 bg-black/22 p-5 backdrop-blur-xs lg:col-span-5">
              <div>
                <div className="flex items-baseline justify-between gap-2">
                  <span className="text-xs text-[var(--text-on-hero-muted)]">统一归档总量</span>
                  <span className="font-mono-code text-[11px] tabular-nums-strict text-[var(--text-on-hero-muted)]">
                    最新 {formatDateTime(overview.last_ts_ms)}
                  </span>
                </div>
                <div className="mt-1 flex items-baseline gap-2">
                  <span className="font-serif-cjk text-4xl font-semibold tracking-tight text-[var(--text-on-hero)]">
                    <RollingMetric value={overview.total_messages} formatter={formatCount} />
                  </span>
                  <span className="text-xs text-[var(--text-on-hero-muted)]">条跨平台记录</span>
                </div>

                {/* Single Sleek Stacked Source Bar */}
                <div className="mt-4 space-y-1.5">
                  <div className="flex h-2 w-full overflow-hidden rounded-full bg-white/12">
                    <div
                      className="h-full bg-[var(--rail-accent)] transition-[width] duration-300"
                      style={{ width: `${wechatPct}%` }}
                    />
                    <div
                      className="h-full bg-[var(--brand-qq)] transition-[width] duration-300"
                      style={{ width: `${qqPct}%` }}
                    />
                  </div>
                  <div className="flex items-center justify-between text-[11px] text-[var(--text-on-hero-muted)]">
                    <span className="flex items-center gap-1.5">
                      <span className="h-2 w-2 rounded-full bg-[var(--rail-accent)]" />
                      微信 {formatCount(overview.by_source.wechat)} ({wechatPct}%)
                    </span>
                    <span className="flex items-center gap-1.5">
                      <span className="h-2 w-2 rounded-full bg-[var(--brand-qq)]" />
                      QQ NT {formatCount(overview.by_source.qqnt)} ({qqPct}%)
                    </span>
                  </div>
                </div>
              </div>

              {/* Integrated 3-Metric Hairline Strip */}
              <div className="mt-5 grid grid-cols-3 divide-x divide-white/12 border-t border-white/10 pt-3.5">
                <div className="pr-3">
                  <div className="text-[11px] text-[var(--text-on-hero-muted)]">本人发出</div>
                  <div className="mt-0.5 font-mono-code text-base font-semibold tabular-nums-strict text-[var(--text-on-hero)]">
                    <RollingMetric value={overview.my_messages} formatter={formatCount} />
                  </div>
                  <div className="text-[10px] text-[var(--text-on-hero-muted)]">{selfRatio}%</div>
                </div>
                <div className="px-3">
                  <div className="text-[11px] text-[var(--text-on-hero-muted)]">会话总数</div>
                  <div className="mt-0.5 font-mono-code text-base font-semibold tabular-nums-strict text-[var(--text-on-hero)]">
                    <RollingMetric value={overview.total_sessions} formatter={formatCount} />
                  </div>
                  <div className="text-[10px] text-[var(--text-on-hero-muted)]">私聊与群聊</div>
                </div>
                <div className="pl-3">
                  <div className="text-[11px] text-[var(--text-on-hero-muted)]">联系人</div>
                  <div className="mt-0.5 font-mono-code text-base font-semibold tabular-nums-strict text-[var(--text-on-hero)]">
                    <RollingMetric value={overview.total_contacts} formatter={formatCount} />
                  </div>
                  <div className="text-[10px] text-[var(--text-on-hero-muted)]">本地建档</div>
                </div>
              </div>
            </div>
          </div>
        </section>

        {/* Open Two-Column Editorial Workspace (No boxed-card clutter) */}
        <div className="grid grid-cols-1 items-start gap-8 lg:grid-cols-12">
          {/* Left 7 Cols: Recent Conversations Stream */}
          <section className="lg:col-span-7">
            <div className="mb-3 flex flex-wrap items-center justify-between gap-2 px-1">
              <div className="flex items-center gap-3">
                <h2 className="font-serif-cjk text-lg font-semibold text-[var(--text-primary)]">
                  最近对话
                </h2>
                <div className="inline-flex items-center gap-0.5 rounded-full border border-[var(--divider)] bg-[var(--bg-card-elevated)] p-0.5 text-[11px]">
                  {(['all', 'wechat', 'qqnt'] as const).map((src) => (
                    <button
                      key={src}
                      type="button"
                      onClick={() => setSessionFilter(src)}
                      className={`h-6 rounded-full px-2.5 font-medium transition-colors cursor-pointer ${
                        sessionFilter === src
                          ? 'bg-[var(--bg-card)] text-[var(--text-primary)] shadow-xs'
                          : 'text-[var(--text-muted)] hover:text-[var(--text-primary)]'
                      }`}
                    >
                      {src === 'all' ? '全部' : src === 'wechat' ? '微信' : 'QQ'}
                    </button>
                  ))}
                </div>
              </div>
              <button
                type="button"
                onClick={() => onNavigate('chat')}
                className="inline-flex items-center gap-1 text-xs font-medium text-[var(--accent-primary)] hover:underline cursor-pointer"
              >
                进入聊天档案
                <ArrowRight className="h-3.5 w-3.5" />
              </button>
            </div>

            <div className="space-y-1">
              {recentSessions.map((sess) => (
                <button
                  key={`${sess.source}:${sess.id}`}
                  type="button"
                  onClick={() => onOpenSession(sess.source, sess.id)}
                  className="group flex w-full items-center justify-between gap-3 rounded-xl border border-transparent px-3.5 py-2.5 text-left transition-[background-color,border-color] duration-150 hover:border-[var(--divider)] hover:bg-[var(--bg-card)] cursor-pointer"
                >
                  <div className="flex min-w-0 items-center gap-3">
                    <ContactAvatar
                      source={sess.source}
                      username={sess.id}
                      name={sess.title}
                      demoMode={ui.demo_mode}
                      size="md"
                      tone={sess.source === 'qqnt' ? 'qqnt' : 'wechat'}
                    />
                    <div className="min-w-0">
                      <div className="flex items-center gap-2">
                        <span className="truncate text-[14px] font-medium text-[var(--text-primary)]">
                          {maskName(sess.title, ui.demo_mode)}
                        </span>
                        <SourceBadge source={sess.source} compact />
                      </div>
                      {sess.last_message_preview && (
                        <div className="mt-0.5 truncate text-xs text-[var(--text-muted)]">
                          {maskContent(sess.last_message_preview, ui.demo_mode)}
                        </div>
                      )}
                    </div>
                  </div>
                  <div className="flex shrink-0 flex-col items-end gap-0.5 text-xs">
                    <span className="font-mono-code text-[11px] tabular-nums-strict text-[var(--text-muted)]">
                      {formatShortTime(sess.last_message_ts_ms)}
                    </span>
                    <span className="font-mono-code text-[10px] tabular-nums-strict text-[var(--text-muted)] opacity-75">
                      {formatCount(sess.message_count)} 条
                    </span>
                  </div>
                </button>
              ))}
              {recentSessions.length === 0 && (
                <div className="rounded-2xl border border-dashed border-[var(--divider)] py-12 text-center text-xs text-[var(--text-muted)]">
                  暂无会话记录，前往「数据同步」接入微信或 QQ NT 本地数据库。
                </div>
              )}
            </div>
          </section>

          {/* Right 5 Cols: 2x2 Action Tiles + Dual-Source Freshness Ledger */}
          <aside className="space-y-6 lg:col-span-5">
            <div>
              <h2 className="font-serif-cjk mb-3 px-1 text-lg font-semibold text-[var(--text-primary)]">
                起笔直达
              </h2>
              <div className="grid grid-cols-2 gap-2.5">
                <ActionTile
                  icon={<Sparkles className="h-4 w-4" />}
                  title="问 IM 管家"
                  desc="原话取证与长文复盘"
                  onClick={() => onNavigate('agent')}
                />
                <ActionTile
                  icon={<Search className="h-4 w-4" />}
                  title="全文检索"
                  desc="毫秒定位跨平台原话"
                  onClick={onOpenSearch}
                />
                <ActionTile
                  icon={<HeartHandshake className="h-4 w-4" />}
                  title="双人互动"
                  desc="互动节奏与纪念年报"
                  onClick={() => onNavigate('insights', 'duo')}
                />
                <ActionTile
                  icon={<Camera className="h-4 w-4" />}
                  title="朋友圈档案"
                  desc="本地图影永久留存"
                  onClick={() => onNavigate('insights', 'moments')}
                />
              </div>
            </div>

            {/* Clean Dual-Source Freshness Section */}
            <div className="rounded-2xl border border-[var(--divider)] bg-[var(--bg-card)]/75 p-4">
              <div className="mb-3 flex items-center justify-between">
                <span className="font-serif-cjk text-sm font-semibold text-[var(--text-primary)]">
                  双端同步状态
                </span>
                <button
                  type="button"
                  onClick={() => onNavigate('data', 'sync')}
                  className="text-xs font-medium text-[var(--accent-primary)] hover:underline cursor-pointer"
                >
                  同步与体检 →
                </button>
              </div>
              <div className="divide-y divide-[var(--divider-subtle)]">
                {snapshot.freshness.map((item) => (
                  <FreshnessCompactRow key={item.source} item={item} />
                ))}
              </div>
            </div>

            {/* Restrained Privacy Seal Strip */}
            <div className="flex items-center justify-between gap-3 rounded-2xl border border-[var(--divider-subtle)] bg-[var(--bg-card-elevated)]/70 px-4 py-3">
              <div className="flex min-w-0 items-center gap-2.5">
                <span className="mosu-seal-chip flex h-8 w-8 shrink-0 items-center justify-center rounded-xl">
                  <Shield className="h-4 w-4" />
                </span>
                <div className="min-w-0">
                  <div className="text-xs font-semibold text-[var(--text-primary)]">
                    演示脱敏与隐私遮挡
                  </div>
                  <div className="truncate text-[11px] text-[var(--text-muted)]">
                    Ctrl+L 一键遮挡全部窗口
                  </div>
                </div>
              </div>
              <Button
                variant={ui.demo_mode ? 'primary' : 'secondary'}
                size="xs"
                onClick={onToggleDemo}
              >
                {ui.demo_mode ? '已脱敏' : '开启脱敏'}
              </Button>
            </div>
          </aside>
        </div>
      </div>
    </div>
  );
}

function ActionTile({
  icon,
  title,
  desc,
  onClick,
}: {
  icon: React.ReactNode;
  title: string;
  desc: string;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      className="group flex flex-col items-start gap-2.5 rounded-2xl border border-[var(--divider)] bg-[var(--bg-card)] p-3.5 text-left transition-[border-color,background-color,transform] duration-150 hover:border-[var(--accent-primary)] hover:bg-[var(--bg-card)] active:scale-[0.985] cursor-pointer"
      style={{ boxShadow: 'var(--shadow-subtle)' }}
    >
      <span className="flex h-8 w-8 items-center justify-center rounded-xl bg-[var(--surface-selected)] text-[var(--accent-primary)] transition-transform duration-150 group-hover:scale-105">
        {icon}
      </span>
      <div>
        <div className="text-[13px] font-semibold text-[var(--text-primary)]">{title}</div>
        <div className="mt-0.5 text-[11px] text-[var(--text-muted)]">{desc}</div>
      </div>
    </button>
  );
}

function FreshnessCompactRow({ item }: { item: SourceFreshness }) {
  const statusMap: Record<string, { label: string; tone: 'ok' | 'err' | 'warn' | 'neutral' }> = {
    ok: { label: '同步正常', tone: 'ok' },
    failed: { label: '同步失败', tone: 'err' },
    never: { label: '尚未同步', tone: 'neutral' },
    demo: { label: '演示数据', tone: 'warn' },
    unknown: { label: '旧版索引', tone: 'neutral' },
    untracked: { label: '已入库', tone: 'neutral' },
  };
  const badge = statusMap[item.last_status] ?? { label: item.last_status, tone: 'neutral' };
  return (
    <div className="py-2.5 first:pt-0 last:pb-0">
      <div className="flex items-center justify-between gap-2">
        <div className="flex items-center gap-2">
          <MessageSquare className="h-3.5 w-3.5 text-[var(--text-muted)]" />
          <span className="text-xs font-medium text-[var(--text-primary)]">
            {item.source === 'wechat' ? '微信 WeChat' : 'QQ NT'}
          </span>
          <span className="font-mono-code text-[11px] tabular-nums-strict text-[var(--text-muted)]">
            {formatCount(item.message_count)} 条
          </span>
        </div>
        <PillBadge tone={badge.tone}>
          {item.last_status === 'ok' ? (
            <CheckCircle2 className="h-3 w-3" />
          ) : item.last_status === 'failed' ? (
            <AlertCircle className="h-3 w-3" />
          ) : (
            <Clock className="h-3 w-3" />
          )}
          {badge.label}
        </PillBadge>
      </div>
      <div className="mt-1 flex items-center justify-between text-[11px] text-[var(--text-muted)]">
        <span className="font-mono-code tabular-nums-strict">
          最新 {item.newest_message_ts_ms ? formatDateTime(item.newest_message_ts_ms) : '—'}
        </span>
        <span className="font-mono-code tabular-nums-strict">
          {formatCount(item.session_count)} 会话
        </span>
      </div>
    </div>
  );
}
