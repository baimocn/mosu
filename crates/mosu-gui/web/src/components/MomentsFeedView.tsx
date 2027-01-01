import { useCallback, useEffect, useRef, useState } from 'react';
import {
  Archive,
  Clock3,
  CircleAlert,
  BookImage,
  CheckCircle2,
  Download,
  ExternalLink,
  Film,
  FolderOpen,
  HardDrive,
  Heart,
  Image as ImageIcon,
  Link2,
  MapPin,
  Play,
  RefreshCw,
  Search,
} from 'lucide-react';
import type { MediaRef, Moment, MomentPage, MomentsVaultStats, SourceKind } from '@/types/mosu';
import { api, buildAvatarUrl, buildMomentMediaUrl, onConfigChanged, onMomentsArchived } from '@/lib/ipc';
import { formatCount, formatDateTime } from '@/lib/format';
import { maskContent, maskName } from '@/lib/demo';
import { Button, Card, Input, PillBadge, SourceBadge } from '@/components/ui';

import { describeArchiveFailure } from '@/lib/momentStatus';

const PAGE_SIZE = 40;

function ArchiveDetails({ media, enabled }: { media: MediaRef[]; enabled: boolean }) {
  const problems = media.flatMap((item, index) => {
    if (item.local_path || !item.archive_failure) return [];
    const status = describeArchiveFailure(item.archive_failure, enabled);
    const kind = item.kind === 'video' ? '视频' : '图片';
    return [{ ...status, index, label: media.length > 1 ? `第 ${index + 1} 项 · ${kind}` : kind }];
  });
  if (!problems.length) return null;
  return (
    <ul className="mt-2 space-y-1 text-xs leading-5 text-[var(--text-secondary)]">
      {problems.map(({ index, label, reason, next, scheduled }) => (
        <li key={index} className="flex flex-wrap items-center gap-x-2">
          <span className="inline-flex items-center gap-1.5">
            {scheduled ? <Clock3 className="h-3.5 w-3.5" /> : <CircleAlert className="h-3.5 w-3.5" />}
            {label} · {reason}
          </span>
          <span className="text-[var(--text-muted)]">{next}</span>
        </li>
      ))}
    </ul>
  );
}

function ContactAvatar({
  source,
  authorId,
  authorName,
  demoMode,
}: {
  source: SourceKind;
  authorId: string;
  authorName: string;
  demoMode: boolean;
}) {
  const [loaded, setLoaded] = useState(false);
  const [failed, setFailed] = useState(false);
  const display = maskName(authorName, demoMode);
  const initial = (display.trim()[0] || '?').toUpperCase();

  useEffect(() => {
    setLoaded(false);
    setFailed(false);
  }, [authorId, demoMode]);

  return (
    <div className="relative flex h-10 w-10 shrink-0 items-center justify-center overflow-hidden rounded-lg bg-[var(--bg-hero)] font-serif-cjk text-sm font-semibold text-[var(--text-on-hero)] select-none">
      <span>{initial}</span>
      {!demoMode && !failed && authorId && (
        <img
          src={buildAvatarUrl(source, authorId)}
          alt={display}
          loading="lazy"
          onLoad={(e) => {
            if (e.currentTarget.naturalWidth > 0) setLoaded(true);
            else setFailed(true);
          }}
          onError={() => setFailed(true)}
          className={`absolute inset-0 h-full w-full object-cover transition-opacity duration-150 ${
            loaded ? 'opacity-100' : 'opacity-0'
          }`}
        />
      )}
    </div>
  );
}

function MomentMediaGrid({
  moment,
  demoMode,
  onOpenLightbox,
}: {
  moment: Moment;
  demoMode: boolean;
  onOpenLightbox?: (url: string, title: string, meta: string) => void;
}) {
  const [playingIdx, setPlayingIdx] = useState<number | null>(null);

  // Skip duplicating link-card thumbnail when a shared link card already shows it
  const items = moment.media ?? [];
  if (items.length === 0) return null;

  if (demoMode) {
    return (
      <div className="mt-2 inline-flex items-center gap-1.5 rounded-lg border border-dashed border-[var(--divider)] bg-[var(--bg-card-elevated)] px-3 py-2 text-xs text-[var(--text-muted)]">
        <ImageIcon className="h-3.5 w-3.5" />
        已隐藏 {items.length} 项朋友圈图片/视频（脱敏模式）
      </div>
    );
  }

  const single = items.length === 1;
  const gridCols = single
    ? 'grid-cols-1 max-w-[300px]'
    : items.length === 4
      ? 'grid-cols-2 max-w-[260px]'
      : 'grid-cols-3 max-w-[360px]';

  const isLocalPath = (p?: string | null) =>
    Boolean(p && !p.startsWith('http://') && !p.startsWith('https://'));

  return (
    <div className={`mt-2.5 grid gap-1.5 ${gridCols}`}>
      {items.map((item: MediaRef, idx: number) => {
        const hasLocal = isLocalPath(item.local_path);
        const hasThumbLocal = isLocalPath(item.thumb_local_path);
        const mediaUrl = hasLocal ? buildMomentMediaUrl(item.local_path!) : null;
        const posterUrl = hasThumbLocal ? buildMomentMediaUrl(item.thumb_local_path!) : null;

        if (item.kind === 'video') {
          if (playingIdx === idx && mediaUrl) {
            return (
              <div
                key={idx}
                className="col-span-full overflow-hidden rounded-xl border border-[var(--divider)] bg-black"
              >
                <video
                  src={mediaUrl}
                  poster={posterUrl ?? undefined}
                  controls
                  autoPlay
                  playsInline
                  className="max-h-[360px] w-full"
                />
              </div>
            );
          }

          return (
            <button
              key={idx}
              type="button"
              disabled={!mediaUrl}
              onClick={() => mediaUrl && setPlayingIdx(idx)}
              className={`group relative overflow-hidden rounded-lg border border-[var(--divider)] bg-[var(--bg-overlay)] text-left ${
                single ? 'aspect-[4/3] w-full max-w-[280px]' : 'aspect-square w-full'
              } ${mediaUrl ? 'cursor-pointer' : 'cursor-default opacity-80'}`}
            >
              {posterUrl ? (
                <img
                  src={posterUrl}
                  alt="视频封面"
                  loading="lazy"
                  className="h-full w-full object-cover transition-transform duration-200 group-hover:scale-[1.02]"
                />
              ) : (
                <div className="flex h-full w-full flex-col items-center justify-center gap-1 text-[11px] text-white/70">
                  <Film className="h-5 w-5" />
                  <span>{mediaUrl ? '视频动态' : '视频未保存'}</span>
                </div>
              )}
              <div className="absolute inset-0 flex items-center justify-center bg-black/25 group-hover:bg-black/35">
                <span className="flex h-10 w-10 items-center justify-center rounded-full bg-black/55 text-white backdrop-blur-xs">
                  {mediaUrl ? <Play className="ml-0.5 h-5 w-5 fill-white" /> : <span className="text-xs">仅封面</span>}
                </span>
              </div>
              {item.duration_secs ? (
                <span className="absolute bottom-1.5 right-1.5 rounded bg-black/65 px-1.5 py-0.5 font-mono-code text-[10px] text-white">
                  {Math.floor(item.duration_secs / 60)}:
                  {String(item.duration_secs % 60).padStart(2, '0')}
                </span>
              ) : null}
            </button>
          );
        }

        const displayUrl = mediaUrl ?? posterUrl;
        if (displayUrl) {
          return (
            <button
              key={idx}
              type="button"
              onClick={() =>
                onOpenLightbox?.(
                  displayUrl,
                  `${moment.author_name} 的朋友圈图片 (${idx + 1}/${items.length})`,
                  `${formatDateTime(moment.timestamp_ms)}${moment.location ? ` · ${moment.location}` : ''}`
                )
              }
              className={`group relative overflow-hidden rounded-lg border border-[var(--divider)] bg-[var(--bg-card-elevated)] cursor-pointer ${
                single ? 'max-h-[300px] w-fit max-w-full' : 'aspect-square w-full'
              }`}
            >
              <img
                src={displayUrl}
                alt={`朋友圈配图 ${idx + 1}`}
                loading="lazy"
                className={
                  single
                    ? 'max-h-[300px] max-w-full object-contain transition-transform duration-200 group-hover:scale-[1.01]'
                    : 'h-full w-full object-cover transition-transform duration-200 group-hover:scale-[1.03]'
                }
              />
              {!mediaUrl && (
                <span className="absolute bottom-1 right-1 rounded bg-black/65 px-1.5 py-0.5 text-xs text-white">仅缩略图</span>
              )}
            </button>
          );
        }

        return (
          <div
            key={idx}
            className={`flex flex-col items-center justify-center gap-1 rounded-lg border border-dashed border-[var(--divider)] bg-[var(--bg-card-elevated)]/65 p-2 text-center text-[11px] text-[var(--text-muted)] ${
              single ? 'h-32 w-48' : 'aspect-square w-full'
            }`}
          >
            <ImageIcon className="h-4 w-4 opacity-70" />
            <span>原图未保存</span>
          </div>
        );
      })}
    </div>
  );
}

export function MomentsFeedView({
  initialPage,
  demoMode,
  onOpenLightbox,
  onToast,
}: {
  initialPage: MomentPage;
  demoMode: boolean;
  onOpenLightbox?: (url: string, title: string, meta: string) => void;
  onToast: (msg: string) => void;
}) {
  const [page, setPage] = useState<MomentPage>(initialPage);
  const [stats, setStats] = useState<MomentsVaultStats | null>(null);
  const [authorFilter, setAuthorFilter] = useState('');
  const [keyword, setKeyword] = useState('');
  const [yearFilter, setYearFilter] = useState<number | null>(null);
  const [mediaOnly, setMediaOnly] = useState(false);
  const [pendingOnly, setPendingOnly] = useState(false);
  const [loading, setLoading] = useState(false);
  const [archiving, setArchiving] = useState(false);
  const [exportingAlbum, setExportingAlbum] = useState(false);
  const [expandedText, setExpandedText] = useState<Record<string, boolean>>({});

  const refreshStats = useCallback(async () => {
    try {
      setStats(await api.getMomentsVaultStats());
    } catch {
      // ignore on fallback
    }
  }, []);

  const requestId = useRef(0);
  const applied = useRef({ author: '', keyword: '', year: null as number | null, mediaOnly: false, pendingOnly: false, offset: 0 });
  const runQuery = useCallback(
    async (
      nextOffset: number,
      overrides?: {
        author?: string;
        keyword?: string;
        year?: number | null;
        mediaOnly?: boolean;
        pendingOnly?: boolean;
      }
    ) => {
      const a = overrides?.author ?? authorFilter;
      const k = overrides?.keyword ?? keyword;
      const y = overrides?.year !== undefined ? overrides.year : yearFilter;
      const mo = overrides?.mediaOnly !== undefined ? overrides.mediaOnly : mediaOnly;
      const pending = overrides?.pendingOnly ?? pendingOnly;
      const id = ++requestId.current;
      applied.current = { author: a, keyword: k, year: y, mediaOnly: mo, pendingOnly: pending, offset: nextOffset };
      setLoading(true);
      try {
        const res = await api.queryMoments({
          author: a.trim() || null,
          keyword: k.trim() || null,
          year: y,
          mediaOnly: mo,
          pendingOnly: pending,
          limit: PAGE_SIZE,
          offset: nextOffset,
        });
        if (id === requestId.current) setPage(res);
      } catch (e) {
        onToast(`查询朋友圈失败：${String(e)}`);
      } finally {
        if (id === requestId.current) setLoading(false);
      }
    },
    [authorFilter, keyword, yearFilter, mediaOnly, pendingOnly, onToast]
  );

  useEffect(() => {
    void refreshStats();
    void runQuery(0);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    const config = onConfigChanged(refreshStats).catch(() => undefined);
    const listener = onMomentsArchived(() => {
      void refreshStats();
      void runQuery(applied.current.offset, applied.current);
    }).catch(() => undefined);
    return () => {
      void config.then((stop) => stop?.());
      void listener.then((stop) => stop?.());
    };
  }, [refreshStats, runQuery]);

  const handleArchiveMedia = async () => {
    setArchiving(true);
    try {
      const rep = await api.archiveMomentsMedia();
      onToast(
        `补存完成，新增 ${rep.archived_files} 个文件${
          rep.failed_files > 0 ? `，${rep.failed_files} 项暂不可查看` : ''
        }`
      );

    } catch (e) {
      onToast(String(e));
    } finally {
      setArchiving(false);
    }
  };

  const handleExportHtmlAlbum = async () => {
    setExportingAlbum(true);
    try {
      const out = await api.exportMomentsHtmlAlbum({
        author: authorFilter.trim() || null,
        keyword: keyword.trim() || null,
        year: yearFilter,
        mediaOnly,
      });
      onToast(`离线 HTML 相册已导出：${out}`);
    } catch (e) {
      onToast(String(e));
    } finally {
      setExportingAlbum(false);
    }
  };

  const handleExportMd = async () => {
    const md = page.items
      .map((m: Moment) => {
        const lines = [
          `## ${m.author_name} · ${formatDateTime(m.timestamp_ms)}${m.location ? ` · ${m.location}` : ''}`,
          '',
          m.content || '（无文字）',
        ];
        if (m.link_title) {
          lines.push('', `> 分享：${m.link_title}${m.link_url ? ` (${m.link_url})` : ''}`);
        }
        if (m.likes?.length) lines.push('', `赞：${m.likes.join('、')}`);
        if (m.comments?.length) {
          lines.push(
            '',
            ...m.comments.map((c) => {
              const who = c.author_name || c.author_id;
              const rep = c.reply_to_name ? ` 回复 ${c.reply_to_name}` : '';
              return `- **${who}**${rep}：${c.content}`;
            })
          );
        }
        return lines.join('\n');
      })
      .join('\n\n---\n\n');
    try {
      const out = await api.exportMomentsMarkdown(md);
      onToast(`已导出 ${page.items.length} 条朋友圈到 ${out}`);
    } catch (e) {
      onToast(String(e));
    }
  };

  const totalCount = page.total ?? page.items.length;

  return (
    <div className="h-full overflow-y-auto px-5 py-5">
      <div className="mx-auto max-w-3xl space-y-4">
        {/* Native-inspired Moments Archive Hero Banner */}
        <div className="relative overflow-hidden rounded-2xl bg-[var(--bg-hero)] p-5 text-[var(--text-on-hero)] shadow-xs">
          <div className="flex flex-wrap items-start justify-between gap-4">
            <div className="space-y-1.5">
              <div className="flex items-center gap-2 text-xs text-[var(--text-on-rail-muted)]">
                <BookImage className="h-4 w-4 text-[var(--rail-accent)]" />
                <span>朋友圈档案 · {demoMode ? '演示模式' : stats?.auto_save_enabled ? '自动保存已开启' : '自动保存已暂停'}</span>
              </div>
              <h2 className="font-serif-cjk text-xl font-semibold">
                已留存 {formatCount(stats?.total_moments ?? totalCount)} 条朋友圈动态
              </h2>
              <div className="flex flex-wrap items-center gap-3 text-xs text-[var(--text-on-rail-muted)]">
                <span className="inline-flex items-center gap-1">
                  <HardDrive className="h-3.5 w-3.5 text-[var(--rail-accent)]" />
                  本地可查看 {formatCount(stats?.archived_media_items ?? 0)} /{' '}
                  {formatCount(stats?.total_media_items ?? 0)} 项图片和视频
                </span>
                {!demoMode && ((stats?.pending_media_items ?? 0) > 0 || pendingOnly) && (
                  <button
                    type="button"
                    aria-pressed={pendingOnly}
                    onClick={() => {
                      const next = !pendingOnly;
                      setPendingOnly(next);
                      void runQuery(0, { pendingOnly: next });
                    }}
                    className="cursor-pointer rounded-full bg-white/15 px-2.5 py-1 font-medium text-[var(--text-on-hero)] hover:bg-white/25"
                  >
                    {pendingOnly ? '返回全部动态' : `仅看待补全 · ${stats?.pending_media_items} 项`}
                  </button>
                )}
              </div>
              {!demoMode && !!stats?.pending_media_items && (
                <div className="flex flex-wrap gap-x-3 text-xs text-[var(--text-on-rail-muted)]">
                  {!!stats.preview_only_items && <span>{stats.preview_only_items} 项仅有预览</span>}
                  {!!stats.source_only_items && <span>{stats.source_only_items} 项仅存源文件</span>}
                  {!!stats.scheduled_items && stats.auto_save_enabled && <span>{stats.scheduled_items} 项将重试</span>}
                  {!!stats.waiting_items && <span>{stats.waiting_items} 项需更新来源或设置</span>}
                </div>
              )}
            </div>

            <div className="flex flex-wrap items-center gap-2">
              <Button
                variant="secondary"
                size="xs"
                disabled={demoMode}
                onClick={() => void api.openMomentsVault().catch((err) => onToast(String(err)))}
                className="border-white/20 bg-white/10 text-white hover:bg-white/20"
              >
                <FolderOpen className="h-3.5 w-3.5" />
                打开保存目录
              </Button>
              <Button
                variant="secondary"
                size="xs"
                disabled={archiving || demoMode}
                onClick={() => void handleArchiveMedia()}
                className="border-white/20 bg-white/10 text-white hover:bg-white/20"
              >
                <Archive className="h-3.5 w-3.5" />
                {archiving ? '正在补存…' : '补存媒体'}
              </Button>
              <Button
                variant="secondary"
                size="xs"
                disabled={pendingOnly || exportingAlbum || page.items.length === 0}
                title={pendingOnly ? '返回全部动态后可导出相册' : undefined}
                onClick={() => void handleExportHtmlAlbum()}
                className="border-white/20 bg-white/10 text-white hover:bg-white/20"
              >
                <Download className="h-3.5 w-3.5" />
                {exportingAlbum ? '打包中…' : '导出离线相册 HTML'}
              </Button>
            </div>
          </div>
        </div>

        {/* Full-Archive Filter Bar */}
        <Card className="p-3.5">
          <div className="flex flex-wrap items-center gap-2">
            <Input
              value={authorFilter}
              onChange={(e) => setAuthorFilter(e.target.value)}
              onKeyDown={(e) => e.key === 'Enter' && void runQuery(0)}
              placeholder="按好友名称筛选…"
              className="w-36 text-xs"
            />
            <div className="relative flex-1 min-w-[160px]">
              <Search className="pointer-events-none absolute left-2.5 top-2 h-3.5 w-3.5 text-[var(--text-muted)]" />
              <Input
                value={keyword}
                onChange={(e) => setKeyword(e.target.value)}
                onKeyDown={(e) => e.key === 'Enter' && void runQuery(0)}
                placeholder="全库搜索正文、评论或地点…"
                className="pl-8 text-xs"
              />
            </div>
            <select
              value={yearFilter ?? ''}
              onChange={(e) => {
                const next = e.target.value ? Number(e.target.value) : null;
                setYearFilter(next);
                void runQuery(0, { year: next });
              }}
              className="h-8 rounded-lg border border-[var(--divider)] bg-[var(--bg-input)] px-2 text-xs"
            >
              <option value="">全部年份</option>
              {(stats?.years ?? []).map((y) => (
                <option key={y} value={y}>
                  {y} 年
                </option>
              ))}
            </select>
            <button
              type="button"
              onClick={() => {
                const next = !mediaOnly;
                setMediaOnly(next);
                void runQuery(0, { mediaOnly: next });
              }}
              className={`h-8 rounded-lg border px-2.5 text-xs cursor-pointer transition-colors ${
                mediaOnly
                  ? 'border-[var(--accent-primary)] bg-[var(--surface-selected)] font-medium text-[var(--accent-primary)]'
                  : 'border-[var(--divider)] text-[var(--text-secondary)] hover:bg-[var(--surface-hover)]'
              }`}
            >
              仅看图影
            </button>
            <Button variant="primary" size="xs" disabled={loading} onClick={() => void runQuery(0)}>
              <RefreshCw className={`h-3.5 w-3.5 ${loading ? 'animate-spin' : ''}`} />
              筛选
            </Button>
            <Button
              variant="ghost"
              size="xs"
              disabled={page.items.length === 0}
              onClick={() => void handleExportMd()}
              title="导出当前页 Markdown"
            >
              <Download className="h-3.5 w-3.5" />
              MD
            </Button>
          </div>
          {(authorFilter || keyword || yearFilter || mediaOnly || pendingOnly) && (
            <div className="mt-2 flex items-center justify-between text-[11px] text-[var(--text-muted)]">
              <span>命中 {formatCount(totalCount)} 条归档动态</span>
              <button
                type="button"
                onClick={() => {
                  setAuthorFilter('');
                  setKeyword('');
                  setYearFilter(null);
                  setMediaOnly(false);
                  setPendingOnly(false);
                  void runQuery(0, { author: '', keyword: '', year: null, mediaOnly: false, pendingOnly: false });
                }}
                className="text-[var(--accent-primary)] hover:underline cursor-pointer"
              >
                清除全部筛选
              </button>
            </div>
          )}
        </Card>

        {/* Native WeChat-style Timeline Feed */}
        <div className="divide-y divide-[var(--divider)] overflow-hidden rounded-2xl border border-[var(--divider)] bg-[var(--bg-card)]">
          {page.items.map((m) => {
            const text = maskContent(m.content || '', demoMode);
            const isLong = text.length > 220;
            const expanded = Boolean(expandedText[m.id]);
            const displayText = isLong && !expanded ? `${text.slice(0, 220)}…` : text;
            const hasLocalMedia = m.media?.every(
              (item) =>
                item.local_path &&
                !item.local_path.startsWith('http://') &&
                !item.local_path.startsWith('https://')
            );
            const linkThumbLocal =
              m.link_thumb &&
              !m.link_thumb.startsWith('http://') &&
              !m.link_thumb.startsWith('https://')
                ? buildMomentMediaUrl(m.link_thumb)
                : null;

            return (
              <article key={`${m.source}:${m.id}`} className="flex gap-3.5 p-5">
                <button
                  type="button"
                  title="点击筛选该好友的朋友圈"
                  onClick={() => {
                    setAuthorFilter(m.author_name);
                    void runQuery(0, { author: m.author_name });
                  }}
                  className="shrink-0 self-start cursor-pointer"
                >
                  <ContactAvatar
                    source={m.source}
                    authorId={m.author_id}
                    authorName={m.author_name}
                    demoMode={demoMode}
                  />
                </button>

                <div className="min-w-0 flex-1">
                  {/* Author header */}
                  <div className="flex items-center justify-between gap-2">
                    <div className="flex min-w-0 items-center gap-2">
                      <button
                        type="button"
                        onClick={() => {
                          setAuthorFilter(m.author_name);
                          void runQuery(0, { author: m.author_name });
                        }}
                        className="truncate text-[14px] font-semibold text-[var(--accent-primary)] hover:underline cursor-pointer"
                      >
                        {maskName(m.author_name, demoMode)}
                      </button>
                      <SourceBadge source={m.source} compact />
                    </div>
                    {!!m.media?.length && (
                      <PillBadge tone={hasLocalMedia ? 'ok' : 'neutral'}>
                        {hasLocalMedia ? (
                          <span className="inline-flex items-center gap-1">
                            <CheckCircle2 className="h-3 w-3" />
                            本地留存
                          </span>
                        ) : (
                          '待补全'
                        )}
                      </PillBadge>
                    )}
                  </div>

                  {/* Body text */}
                  {displayText && (
                    <div className="mt-1.5 whitespace-pre-wrap text-[14px] leading-relaxed text-[var(--text-primary)] select-text">
                      {displayText}
                      {isLong && (
                        <button
                          type="button"
                          onClick={() =>
                            setExpandedText((prev) => ({ ...prev, [m.id]: !prev[m.id] }))
                          }
                          className="ml-1.5 text-xs font-medium text-[var(--accent-primary)] hover:underline cursor-pointer"
                        >
                          {expanded ? '收起' : '全文'}
                        </button>
                      )}
                    </div>
                  )}

                  {/* Shared Link / Article / Finder Card */}
                  {m.link_title && (
                    <div className="mt-2.5 flex items-center gap-3 rounded-xl border border-[var(--divider)] bg-[var(--bg-card-elevated)]/75 p-2.5">
                      {linkThumbLocal && !demoMode ? (
                        <img
                          src={linkThumbLocal}
                          alt="分享封面"
                          loading="lazy"
                          className="h-11 w-11 shrink-0 rounded-lg object-cover"
                        />
                      ) : (
                        <div className="flex h-11 w-11 shrink-0 items-center justify-center rounded-lg bg-[var(--surface-selected)] text-[var(--accent-primary)]">
                          <Link2 className="h-5 w-5" />
                        </div>
                      )}
                      <div className="min-w-0 flex-1">
                        <div className="line-clamp-2 text-xs font-medium text-[var(--text-primary)]">
                          {maskContent(m.link_title, demoMode)}
                        </div>
                        {m.link_url && !demoMode && (
                          <a
                            href={m.link_url}
                            target="_blank"
                            rel="noreferrer"
                            className="mt-0.5 inline-flex items-center gap-1 text-[11px] text-[var(--text-muted)] hover:text-[var(--accent-primary)]"
                          >
                            <span className="truncate max-w-[260px]">{m.link_url}</span>
                            <ExternalLink className="h-3 w-3 shrink-0" />
                          </a>
                        )}
                      </div>
                    </div>
                  )}

                  {/* Native 1 / 4 / 9-grid Media & Video */}
                  <MomentMediaGrid moment={m} demoMode={demoMode} onOpenLightbox={onOpenLightbox} />

                  {!demoMode && (
                    <ArchiveDetails media={m.media ?? []} enabled={!!stats?.auto_save_enabled} />
                  )}

                  {/* Location + Timestamp footer */}
                  <div className="mt-2.5 flex flex-wrap items-center gap-x-3 gap-y-1 text-[11px] text-[var(--text-muted)]">
                    {m.location && (
                      <span className="inline-flex items-center gap-1 text-[var(--accent-primary)]/90">
                        <MapPin className="h-3 w-3" />
                        {maskContent(m.location, demoMode)}
                      </span>
                    )}
                    <span className="font-mono-code">{formatDateTime(m.timestamp_ms)}</span>
                  </div>

                  {/* Classic WeChat Interaction Bubble (Likes + Reply-Chain Comments) */}
                  {(!!m.likes?.length || !!m.comments?.length) && (
                    <div className="relative mt-3 rounded-xl bg-[var(--bg-card-elevated)]/85 px-3.5 py-2.5 text-xs">
                      <span className="pointer-events-none absolute -top-1.5 left-4 h-3 w-3 rotate-45 bg-[var(--bg-card-elevated)]/85" />
                      {!!m.likes?.length && (
                        <div
                          className={`flex items-start gap-1.5 text-[var(--accent-primary)] ${
                            !!m.comments?.length ? 'border-b border-[var(--divider)] pb-2 mb-2' : ''
                          }`}
                        >
                          <Heart className="mt-0.5 h-3.5 w-3.5 shrink-0" />
                          <div className="flex flex-wrap gap-x-1 gap-y-0.5 leading-relaxed">
                            {m.likes.map((like, idx) => (
                              <span key={`${like}-${idx}`}>
                                <button
                                  type="button"
                                  onClick={() => {
                                    setAuthorFilter(like);
                                    void runQuery(0, { author: like });
                                  }}
                                  className="font-medium hover:underline cursor-pointer"
                                >
                                  {maskName(like, demoMode)}
                                </button>
                                {idx < (m.likes?.length ?? 0) - 1 ? '、' : ''}
                              </span>
                            ))}
                          </div>
                        </div>
                      )}
                      {!!m.comments?.length && (
                        <div className="space-y-1.5">
                          {m.comments.map((c, idx) => (
                            <div
                              key={c.comment_id ?? `${c.author_id}-${idx}`}
                              className="leading-relaxed text-[var(--text-primary)] select-text"
                            >
                              <span className="font-semibold text-[var(--accent-primary)]">
                                {maskName(c.author_name || c.author_id, demoMode)}
                              </span>
                              {c.reply_to_name && (
                                <>
                                  <span className="mx-1 text-[var(--text-muted)]">回复</span>
                                  <span className="font-semibold text-[var(--accent-primary)]">
                                    {maskName(c.reply_to_name, demoMode)}
                                  </span>
                                </>
                              )}
                              <span>：{maskContent(c.content, demoMode)}</span>
                              {c.timestamp_ms ? (
                                <span className="ml-2 font-mono-code text-[10px] text-[var(--text-muted)]">
                                  {formatDateTime(c.timestamp_ms)}
                                </span>
                              ) : null}
                            </div>
                          ))}
                        </div>
                      )}
                    </div>
                  )}
                </div>
              </article>
            );
          })}

          {page.items.length === 0 && (
            <div className="py-16 text-center text-xs text-[var(--text-muted)]">
              {loading ? '正在检索朋友圈永久档案…' : '当前筛选条件下没有匹配的朋友圈记录'}
            </div>
          )}
        </div>

        {/* Pagination */}
        <div className="flex items-center justify-between pt-1 text-xs text-[var(--text-muted)]">
          <span>
            第 {page.items.length ? page.offset + 1 : 0} - {page.offset + page.items.length} 条 / 共{' '}
            {formatCount(totalCount)} 条
          </span>
          <div className="flex gap-2">
            <Button
              variant="secondary"
              size="xs"
              disabled={loading || page.offset === 0}
              onClick={() => void runQuery(Math.max(0, page.offset - PAGE_SIZE))}
            >
              上一页
            </Button>
            <Button
              variant="secondary"
              size="xs"
              disabled={loading || !page.has_more}
              onClick={() => void runQuery(page.offset + PAGE_SIZE)}
            >
              下一页
            </Button>
          </div>
        </div>
      </div>
    </div>
  );
}
