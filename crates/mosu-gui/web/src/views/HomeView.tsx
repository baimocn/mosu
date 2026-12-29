import { useMemo, useState } from 'react';
import {
  AlertCircle,
  ArrowUpRight,
  Bookmark,
  CheckCircle2,
  Clock,
  FolderArchive,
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
import { Button, Card, PillBadge, SourceBadge } from '@/components/ui';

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
  const qqPct = Math.round((overview.by_source.qqnt / total) * 100);

  const recentSessions = useMemo(() => snapshot.sessions.slice(0, 8), [snapshot.sessions]);

  return (
    <div className="h-full overflow-y-auto px-6 py-5">
      <div className="mx-auto max-w-6xl space-y-5">
        {ui.archive_error && (
          <div className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-[var(--status-err)]/35 bg-[var(--status-err)]/10 px-4 py-3 text-xs text-[var(--status-err)]">
            <div className="flex items-start gap-2 min-w-0">
              <AlertCircle className="mt-0.5 h-4 w-4 shrink-0" />
              <div className="min-w-0">
                <div className="font-semibold">本地索引读取失败（未回退为演示数据，以保护原归档状态）</div>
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

        {/* Hero Memory Card */}
        <div
          className="relative overflow-hidden rounded-2xl bg-[var(--bg-hero)] p-6 text-[var(--text-on-hero)]"
          style={{ boxShadow: 'var(--shadow-subtle)' }}
        >
          <div className="grid grid-cols-1 gap-6 lg:grid-cols-12">
            <div className="flex flex-col justify-between lg:col-span-8">
              <div>
                <div className="flex flex-wrap items-center gap-2 text-xs text-[var(--text-on-rail-muted)]">
                  <span>聊天回忆</span>
                  {currentMemory && (
                    <>
                      <span>/</span>
                      <span>{formatDateTime(currentMemory.timestamp_ms)}</span>
                      <span>·</span>
                      <span>
                        {currentMemory.is_self
                          ? '我'
                          : maskName(currentMemory.sender_name, ui.demo_mode)}
                      </span>
                    </>
                  )}
                </div>
                <blockquote className="font-serif-cjk mt-3 text-2xl leading-relaxed font-medium text-[var(--text-on-hero)]">
                  {currentMemory
                    ? `“${maskContent(currentMemory.content, ui.demo_mode)}”`
                    : '接入你的微信或 QQ NT 本地索引，让重要对话与文件随时可回溯。'}
                </blockquote>
              </div>
              <div className="mt-5 flex flex-wrap items-center gap-2">
                {currentMemory && (
                  <>
                    <button
                      type="button"
                      onClick={() => setMemoryIdx((i) => i + 1)}
                      className="inline-flex h-8 items-center gap-1.5 rounded-lg bg-white/14 px-3 text-xs font-medium text-[var(--text-on-hero)] hover:bg-white/22 cursor-pointer"
                    >
                      <RefreshCw className="h-3.5 w-3.5" />
                      换一条
                    </button>
                    <button
                      type="button"
                      onClick={() =>
                        onJumpToMessage(
                          currentMemory.source,
                          currentMemory.session_id,
                          currentMemory.id
                        )
                      }
                      className="inline-flex h-8 items-center gap-1.5 rounded-lg bg-[var(--rail-accent)] px-3 text-xs font-semibold text-[#0E241C] hover:opacity-92 cursor-pointer"
                    >
                      回到原文
                      <ArrowUpRight className="h-3.5 w-3.5" />
                    </button>
                    <button
                      type="button"
                      onClick={() => onClipMessage(currentMemory)}
                      className="inline-flex h-8 items-center gap-1.5 rounded-lg bg-white/10 px-3 text-xs font-medium text-[var(--text-on-hero)] hover:bg-white/18 cursor-pointer"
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
                    className="inline-flex h-8 items-center gap-1.5 rounded-lg border border-white/25 px-3 text-xs font-medium text-[var(--text-on-hero)] hover:bg-white/10 cursor-pointer"
                  >
                    接入我的真实记录
                  </button>
                )}
              </div>
            </div>

            <div className="flex flex-col justify-between rounded-xl bg-black/18 p-4 lg:col-span-4">
              <div className="flex items-baseline justify-between">
                <span className="text-xs text-[var(--text-on-rail-muted)]">统一归档总量</span>
                <span className="font-serif-cjk text-xl font-semibold">
                  {formatCount(overview.total_messages)} 条
                </span>
              </div>
              <div className="mt-3 space-y-2.5 text-xs">
                <div>
                  <div className="mb-1 flex justify-between">
                    <span className="text-[var(--text-on-rail-muted)]">微信 WeChat</span>
                    <span className="font-mono-code">
                      {formatCount(overview.by_source.wechat)}
                    </span>
                  </div>
                  <div className="h-1.5 w-full overflow-hidden rounded-full bg-white/12">
                    <div
                      className="h-full rounded-full bg-[#70DBAE]"
                      style={{ width: `${wechatPct}%` }}
                    />
                  </div>
                </div>
                <div>
                  <div className="mb-1 flex justify-between">
                    <span className="text-[var(--text-on-rail-muted)]">QQ NT</span>
                    <span className="font-mono-code">{formatCount(overview.by_source.qqnt)}</span>
                  </div>
                  <div className="h-1.5 w-full overflow-hidden rounded-full bg-white/12">
                    <div
                      className="h-full rounded-full bg-[#55B8DF]"
                      style={{ width: `${qqPct}%` }}
                    />
                  </div>
                </div>
              </div>
              <div className="mt-3 flex items-center justify-between border-t border-white/10 pt-2.5 text-[11px] text-[var(--text-on-rail-muted)]">
                <span>最新消息</span>
                <span className="font-mono-code">
                  {formatDateTime(overview.last_ts_ms)}
                </span>
              </div>
            </div>
          </div>
        </div>

        {/* KPI Strip & Quick Entry */}
        <div className="grid grid-cols-1 gap-4 md:grid-cols-3">
          <Card className="p-4">
            <div className="text-xs text-[var(--text-muted)]">本人发出</div>
            <div className="font-serif-cjk mt-1.5 text-3xl font-semibold text-[var(--text-primary)]">
              {formatCount(overview.my_messages)}
            </div>
            <div className="mt-1 text-xs text-[var(--text-secondary)]">
              占全部消息 {selfRatio}%
            </div>
          </Card>
          <Card className="p-4">
            <div className="text-xs text-[var(--text-muted)]">会话总数</div>
            <div className="font-serif-cjk mt-1.5 text-3xl font-semibold text-[var(--text-primary)]">
              {formatCount(overview.total_sessions)}
            </div>
            <div className="mt-1 text-xs text-[var(--text-secondary)]">
              跨平台按 (source, session_id) 隔离
            </div>
          </Card>
          <Card className="p-4">
            <div className="text-xs text-[var(--text-muted)]">活跃发言人 / 联系人</div>
            <div className="font-serif-cjk mt-1.5 text-3xl font-semibold text-[var(--text-primary)]">
              {formatCount(overview.total_contacts)}
            </div>
            <div className="mt-1 text-xs text-[var(--text-secondary)]">
              本地只读归档，不写回原始客户端
            </div>
          </Card>
        </div>

        {/* Per-Platform Freshness Cards */}
        <div className="grid grid-cols-1 gap-4 md:grid-cols-2">
          {snapshot.freshness.map((item) => (
            <FreshnessCard
              key={item.source}
              item={item}
              onManage={() => onNavigate('data', 'sync')}
            />
          ))}
        </div>

        {/* Main Content Grid: Recent Sessions + Quick Actions */}
        <div className="grid grid-cols-1 gap-5 lg:grid-cols-12">
          <Card className="lg:col-span-8">
            <div className="flex items-center justify-between border-b border-[var(--divider)] px-5 py-3.5">
              <h2 className="font-serif-cjk text-base font-semibold text-[var(--text-primary)]">
                最近会话
              </h2>
              <Button variant="secondary" size="xs" onClick={() => onNavigate('chat')}>
                打开聊天工作台
              </Button>
            </div>
            <div className="divide-y divide-[var(--divider)]">
              {recentSessions.map((sess) => (
                <button
                  key={`${sess.source}:${sess.id}`}
                  type="button"
                  onClick={() => onOpenSession(sess.source, sess.id)}
                  className="flex w-full items-center justify-between gap-3 px-5 py-3 text-left transition-colors hover:bg-[var(--surface-hover)] cursor-pointer"
                >
                  <div className="flex min-w-0 items-center gap-3">
                    <SourceBadge source={sess.source} compact />
                    <div className="min-w-0">
                      <div className="truncate text-sm font-medium text-[var(--text-primary)]">
                        {maskName(sess.title, ui.demo_mode)}
                      </div>
                      {sess.last_message_preview && (
                        <div className="truncate text-xs text-[var(--text-muted)]">
                          {maskContent(sess.last_message_preview, ui.demo_mode)}
                        </div>
                      )}
                    </div>
                  </div>
                  <div className="flex shrink-0 items-center gap-4 text-xs text-[var(--text-muted)]">
                    <span className="font-mono-code">{formatCount(sess.message_count)} 条</span>
                    <span className="w-20 text-right font-mono-code">
                      {formatShortTime(sess.last_message_ts_ms)}
                    </span>
                  </div>
                </button>
              ))}
              {recentSessions.length === 0 && (
                <div className="py-10 text-center text-xs text-[var(--text-muted)]">
                  暂无会话记录，前往「数据与附件」接入本地数据。
                </div>
              )}
            </div>
          </Card>

          <div className="space-y-4 lg:col-span-4">
            <Card className="p-4">
              <h3 className="font-serif-cjk text-sm font-semibold text-[var(--text-primary)]">
                常用入口
              </h3>
              <div className="mt-3 space-y-1.5">
                <QuickLink
                  icon={<MessageSquare className="h-4 w-4" />}
                  title="聊天浏览与回复建议"
                  desc="双源时间线、语音与灯箱"
                  onClick={() => onNavigate('chat')}
                />
                <QuickLink
                  icon={<Search className="h-4 w-4" />}
                  title="跨平台全文检索 (Ctrl+F)"
                  desc="毫秒定位并脉冲高亮原文"
                  onClick={onOpenSearch}
                />
                <QuickLink
                  icon={<Sparkles className="h-4 w-4" />}
                  title="IM 管家多轮追问"
                  desc="范围锁定、证据回跳与附件清单"
                  onClick={() => onNavigate('agent')}
                />
                <QuickLink
                  icon={<FolderArchive className="h-4 w-4" />}
                  title="按会话整理附件"
                  desc="跨月同名消歧、预览与安全复制"
                  onClick={() => onNavigate('data', 'attachments')}
                />
              </div>
            </Card>

            <Card className="p-4">
              <div className="flex items-start gap-2.5">
                <Shield className="mt-0.5 h-4 w-4 shrink-0 text-[var(--accent-primary)]" />
                <div className="min-w-0 flex-1">
                  <div className="text-sm font-medium text-[var(--text-primary)]">
                    隐私与演示脱敏
                  </div>
                  <p className="mt-1 text-xs leading-relaxed text-[var(--text-muted)]">
                    共享屏幕前可一键隐藏姓名、正文、路径与本地媒体；按 Ctrl+L 可同步遮挡全部窗口。
                  </p>
                  <Button
                    variant={ui.demo_mode ? 'primary' : 'secondary'}
                    size="xs"
                    className="mt-3"
                    onClick={onToggleDemo}
                  >
                    {ui.demo_mode ? '当前已开启脱敏 · 点击关闭' : '开启演示脱敏'}
                  </Button>
                </div>
              </div>
            </Card>
          </div>
        </div>
      </div>
    </div>
  );
}

function FreshnessCard({
  item,
  onManage,
}: {
  item: SourceFreshness;
  onManage: () => void;
}) {
  const statusMap: Record<string, { label: string; tone: 'ok' | 'err' | 'warn' | 'neutral' }> = {
    ok: { label: '最近同步成功', tone: 'ok' },
    failed: { label: '本次同步失败', tone: 'err' },
    never: { label: '尚未同步', tone: 'neutral' },
    demo: { label: '内置演示数据', tone: 'warn' },
    unknown: { label: '旧版索引（未记同步时间）', tone: 'neutral' },
    untracked: { label: '已入库（未记录本次同步）', tone: 'neutral' },
  };
  const badge = statusMap[item.last_status] ?? { label: item.last_status, tone: 'neutral' };

  return (
    <Card className="p-4">
      <div className="flex items-center justify-between gap-2">
        <div className="flex items-center gap-2">
          <SourceBadge source={item.source} />
          <span className="text-sm font-medium text-[var(--text-primary)]">
            {item.source === 'wechat' ? '微信同步状态' : 'QQ NT 同步状态'}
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
      <div className="mt-3 grid grid-cols-2 gap-3 text-xs">
        <div className="rounded-lg bg-[var(--bg-card-elevated)] px-3 py-2">
          <div className="text-[var(--text-muted)]">最后成功同步</div>
          <div className="font-mono-code mt-0.5 font-medium text-[var(--text-primary)]">
            {item.last_success_at_ms ? formatDateTime(item.last_success_at_ms) : '未记录'}
          </div>
        </div>
        <div className="rounded-lg bg-[var(--bg-card-elevated)] px-3 py-2">
          <div className="text-[var(--text-muted)]">库内最新消息</div>
          <div className="font-mono-code mt-0.5 font-medium text-[var(--text-primary)]">
            {item.newest_message_ts_ms ? formatDateTime(item.newest_message_ts_ms) : '无消息'}
          </div>
        </div>
      </div>
      {item.last_error && (
        <div className="mt-2.5 rounded-lg border border-[var(--status-err)]/25 bg-[var(--status-err)]/8 px-3 py-1.5 text-xs text-[var(--status-err)]">
          失败原因：{item.last_error}
        </div>
      )}
      <div className="mt-2.5 flex items-center justify-between text-[11px] text-[var(--text-muted)]">
        <span>
          {formatCount(item.message_count)} 条消息 · {formatCount(item.session_count)} 个会话
        </span>
        <button
          type="button"
          onClick={onManage}
          className="font-medium text-[var(--accent-primary)] hover:underline cursor-pointer"
        >
          去同步 / 检查 →
        </button>
      </div>
    </Card>
  );
}

function QuickLink({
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
      className="flex w-full items-center gap-3 rounded-lg px-2.5 py-2 text-left transition-colors hover:bg-[var(--surface-hover)] cursor-pointer"
    >
      <span className="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg bg-[var(--bg-card-elevated)] text-[var(--accent-primary)]">
        {icon}
      </span>
      <div className="min-w-0">
        <div className="text-[13px] font-medium text-[var(--text-primary)]">{title}</div>
        <div className="truncate text-[11px] text-[var(--text-muted)]">{desc}</div>
      </div>
    </button>
  );
}
