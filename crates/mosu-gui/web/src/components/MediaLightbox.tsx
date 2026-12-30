import { useEffect, useState } from 'react';
import {
  ArrowUpRight,
  ChevronLeft,
  ChevronRight,
  ExternalLink,
  RotateCw,
  X,
  ZoomIn,
  ZoomOut,
} from 'lucide-react';
import { Button } from '@/components/ui';

export interface LightboxMediaItem {
  url: string;
  title?: string;
  meta?: string;
  messageId?: string;
  kind?: 'image' | 'video' | 'emoticon';
}

export function MediaLightbox({
  url,
  title,
  meta,
  items,
  index = 0,
  onNavigate,
  onJumpToOrigin,
  onClose,
  onDetach,
  detached = false,
}: {
  url: string | null;
  title?: string;
  meta?: string;
  items?: LightboxMediaItem[];
  index?: number;
  onNavigate?: (nextIndex: number) => void;
  onJumpToOrigin?: (item: LightboxMediaItem) => void;
  onClose?: () => void;
  onDetach?: () => void;
  detached?: boolean;
}) {
  const [scale, setScale] = useState(1);
  const [rotate, setRotate] = useState(0);
  const [offset, setOffset] = useState({ x: 0, y: 0 });
  const [dragging, setDragging] = useState(false);
  const [start, setStart] = useState({ x: 0, y: 0 });
  const [failed, setFailed] = useState(false);

  const hasPlaylist = Boolean(items && items.length > 1 && onNavigate);
  const currentItem =
    items && items.length > 0 ? items[Math.max(0, Math.min(index, items.length - 1))] : null;
  const activeUrl = currentItem?.url ?? url;
  const activeTitle = currentItem?.title ?? title ?? '图片预览';
  const activeMeta = currentItem?.meta ?? meta;
  const isVideo = currentItem?.kind === 'video';

  useEffect(() => {
    setScale(1);
    setRotate(0);
    setOffset({ x: 0, y: 0 });
    setFailed(false);
  }, [activeUrl]);

  useEffect(() => {
    if (!activeUrl || detached) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && onClose) {
        e.preventDefault();
        onClose();
      } else if (e.key === 'ArrowLeft' && hasPlaylist && items && onNavigate) {
        e.preventDefault();
        onNavigate((index - 1 + items.length) % items.length);
      } else if (e.key === 'ArrowRight' && hasPlaylist && items && onNavigate) {
        e.preventDefault();
        onNavigate((index + 1) % items.length);
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [activeUrl, detached, onClose, hasPlaylist, items, index, onNavigate]);

  if (!activeUrl) return null;

  const content = (
    <div
      className={
        detached
          ? 'flex h-screen w-screen flex-col bg-[var(--bg-overlay)] text-[var(--text-on-overlay)]'
          : 'fixed inset-0 z-50 flex flex-col bg-black/84 text-[var(--text-on-overlay)] backdrop-blur-xs'
      }
    >
      <div className="viewer-bar flex min-h-12 shrink-0 items-center justify-between border-b border-white/10 px-4">
        <div className="flex min-w-0 items-center gap-3">
          {items && items.length > 1 && (
            <span className="shrink-0 rounded-full bg-white/12 px-2.5 py-0.5 font-mono-code text-[11px] text-white/90">
              {index + 1} / {items.length}
            </span>
          )}
          <div className="min-w-0">
            <div className="truncate text-sm font-medium">{activeTitle}</div>
            {activeMeta && <div className="truncate text-[11px] text-white/60">{activeMeta}</div>}
          </div>
        </div>
        <div className="flex items-center gap-1.5">
          {!isVideo && (
            <>
              <Button
                variant="ghost"
                size="xs"
                className="text-white/85 hover:bg-white/10 hover:text-white"
                aria-label="缩小"
                onClick={() => setScale((s) => Math.max(0.25, +(s - 0.25).toFixed(2)))}
              >
                <ZoomOut className="h-3.5 w-3.5" />
              </Button>
              <span className="min-w-12 text-center text-xs text-white/80">
                {Math.round(scale * 100)}%
              </span>
              <Button
                variant="ghost"
                size="xs"
                className="text-white/85 hover:bg-white/10 hover:text-white"
                aria-label="放大"
                onClick={() => setScale((s) => Math.min(5, +(s + 0.25).toFixed(2)))}
              >
                <ZoomIn className="h-3.5 w-3.5" />
              </Button>
              <Button
                variant="ghost"
                size="xs"
                className="text-white/85 hover:bg-white/10 hover:text-white"
                aria-label="顺时针旋转"
                onClick={() => setRotate((r) => (r + 90) % 360)}
              >
                <RotateCw className="h-3.5 w-3.5" />
              </Button>
              <Button
                variant="ghost"
                size="xs"
                className="text-white/85 hover:bg-white/10 hover:text-white"
                onClick={() => {
                  setScale(1);
                  setRotate(0);
                  setOffset({ x: 0, y: 0 });
                }}
              >
                复原
              </Button>
            </>
          )}
          {currentItem?.messageId && onJumpToOrigin && (
            <Button
              variant="ghost"
              size="xs"
              className="text-[var(--rail-accent)] hover:bg-white/10 hover:text-[var(--text-on-overlay)]"
              onClick={() => onJumpToOrigin(currentItem)}
            >
              <ArrowUpRight className="h-3.5 w-3.5" />
              回原消息
            </Button>
          )}
          {onDetach && !detached && (
            <Button
              variant="ghost"
              size="xs"
              className="text-white/85 hover:bg-white/10 hover:text-white"
              onClick={onDetach}
            >
              <ExternalLink className="h-3.5 w-3.5" />
              独立窗口
            </Button>
          )}
          {onClose && !detached && (
            <Button
              variant="ghost"
              size="xs"
              className="text-white/85 hover:bg-white/10 hover:text-white"
              onClick={onClose}
            >
              <X className="h-4 w-4" />
            </Button>
          )}
        </div>
      </div>

      <div
        className="relative flex flex-1 items-center justify-center overflow-hidden select-none"
        onWheel={(e) => {
          if (isVideo) return;
          e.preventDefault();
          const delta = e.deltaY < 0 ? 0.15 : -0.15;
          setScale((s) => Math.min(6, Math.max(0.2, +(s + delta).toFixed(2))));
        }}
        onMouseDown={(e) => {
          if (isVideo) return;
          setDragging(true);
          setStart({ x: e.clientX - offset.x, y: e.clientY - offset.y });
        }}
        onMouseMove={(e) => {
          if (!dragging) return;
          setOffset({ x: e.clientX - start.x, y: e.clientY - start.y });
        }}
        onMouseUp={() => setDragging(false)}
        onMouseLeave={() => setDragging(false)}
      >
        {hasPlaylist && items && onNavigate && (
          <>
            <button
              type="button"
              title="上一张 (←)"
              onClick={(e) => {
                e.stopPropagation();
                onNavigate((index - 1 + items.length) % items.length);
              }}
              className="absolute left-4 z-10 flex h-11 w-11 items-center justify-center rounded-full bg-white/10 text-white/90 backdrop-blur-xs transition-colors hover:bg-white/22 cursor-pointer"
            >
              <ChevronLeft className="h-6 w-6" />
            </button>
            <button
              type="button"
              title="下一张 (→)"
              onClick={(e) => {
                e.stopPropagation();
                onNavigate((index + 1) % items.length);
              }}
              className="absolute right-4 z-10 flex h-11 w-11 items-center justify-center rounded-full bg-white/10 text-white/90 backdrop-blur-xs transition-colors hover:bg-white/22 cursor-pointer"
            >
              <ChevronRight className="h-6 w-6" />
            </button>
          </>
        )}

        {failed ? (
          <div className="rounded-xl border border-white/15 bg-white/5 px-6 py-5 text-center text-sm text-white/80">
            无法加载本地解密媒体（可能尚未在微信/QQ 客户端缓存或处于脱敏模式）。
          </div>
        ) : isVideo ? (
          <video
            src={activeUrl}
            controls
            autoPlay
            onError={() => setFailed(true)}
            className="max-h-[84%] max-w-[88%] rounded-xl bg-black shadow-2xl"
          />
        ) : (
          <img
            src={activeUrl}
            alt={activeTitle}
            draggable={false}
            onError={() => setFailed(true)}
            className="max-h-[85%] max-w-[86%] object-contain transition-transform duration-75"
            style={{
              transform: `translate(${offset.x}px, ${offset.y}px) scale(${scale}) rotate(${rotate}deg)`,
              cursor: dragging ? 'grabbing' : 'grab',
            }}
          />
        )}
      </div>
    </div>
  );

  return content;
}
