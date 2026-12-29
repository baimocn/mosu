import { useEffect, useState } from 'react';
import type { SourceKind } from '@/types/mosu';
import { buildAvatarUrl } from '@/lib/ipc';
import { avatarInitial } from '@/lib/format';
import { maskName } from '@/lib/demo';

/**
 * Contact avatar with zero broken-image glyphs in WebKitGTK:
 * renders an initial-letter badge underneath and smoothly fades in the offline-cached
 * `/avatar` bitmap only after `onLoad` confirms a valid decoded image.
 */
export function ContactAvatar({
  source = 'wechat',
  username,
  name,
  demoMode,
  size = 'md',
  tone = 'wechat',
  isSelf = false,
}: {
  source?: SourceKind;
  username?: string | null;
  name: string;
  demoMode: boolean;
  size?: 'sm' | 'md' | 'lg';
  tone?: 'wechat' | 'qqnt' | 'self' | 'neutral';
  isSelf?: boolean;
}) {
  const [loaded, setLoaded] = useState(false);
  const [failed, setFailed] = useState(false);

  const canFetch = !demoMode && !isSelf && Boolean(username && username.trim().length > 0);
  const src = canFetch ? buildAvatarUrl(source, username!.trim()) : '';

  useEffect(() => {
    setLoaded(false);
    setFailed(false);
  }, [src]);

  const sizeClass =
    size === 'sm'
      ? 'h-8 w-8 rounded-lg text-xs'
      : size === 'lg'
        ? 'h-10 w-10 rounded-xl text-sm'
        : 'h-9 w-9 rounded-lg text-[13px]';

  const displayName = isSelf ? '我' : maskName(name, demoMode);
  const initial = isSelf ? '我' : avatarInitial(displayName);

  const bgStyle =
    isSelf || tone === 'self'
      ? { backgroundColor: 'var(--bubble-self)', color: 'var(--bubble-self-text)' }
      : tone === 'qqnt'
        ? {
            color: 'var(--brand-qq)',
            backgroundColor: 'color-mix(in srgb, var(--brand-qq) 14%, transparent)',
          }
        : tone === 'wechat'
          ? {
              color: 'var(--brand-wechat)',
              backgroundColor: 'color-mix(in srgb, var(--brand-wechat) 14%, transparent)',
            }
          : {
              backgroundColor: 'var(--bg-card-elevated)',
              color: 'var(--text-secondary)',
            };

  return (
    <div
      className={`relative flex shrink-0 items-center justify-center overflow-hidden font-semibold select-none ${sizeClass}`}
      style={bgStyle}
    >
      <span>{initial}</span>
      {canFetch && !failed && (
        <img
          src={src}
          alt=""
          loading="lazy"
          decoding="async"
          onLoad={(e) => {
            if (e.currentTarget.naturalWidth > 0) setLoaded(true);
            else setFailed(true);
          }}
          onError={() => setFailed(true)}
          className={`absolute inset-0 h-full w-full object-cover transition-opacity duration-200 ${
            loaded ? 'opacity-100' : 'opacity-0'
          }`}
        />
      )}
    </div>
  );
}
