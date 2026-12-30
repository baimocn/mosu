import { useEffect, useState } from 'react';
import { Shield } from 'lucide-react';
import type { BootstrapStageEvent } from '@/lib/ipc';

/**
 * Fullscreen ink-wash launch splash ("砚池云起 · 飞鸿入卷").
 * Bridges the initial HTML curtain through backend index loading into a silky fade-out
 * over the mounted workbench.
 */
export function LaunchSplash({
  stage,
  exiting,
}: {
  stage: BootstrapStageEvent;
  exiting: boolean;
}) {
  // Smoothly advance visual progress even if one backend phase takes >300ms
  const [displayProgress, setDisplayProgress] = useState(Math.max(14, stage.progress));

  useEffect(() => {
    setDisplayProgress((prev) => Math.max(prev, stage.progress));
  }, [stage.progress]);

  useEffect(() => {
    if (exiting || displayProgress >= 94) return;
    const t = window.setInterval(() => {
      setDisplayProgress((p) => {
        if (p >= 92) return p;
        return p + Math.max(0.6, (92 - p) * 0.08);
      });
    }, 120);
    return () => window.clearInterval(t);
  }, [exiting, displayProgress]);

  const clamped = Math.min(100, Math.round(displayProgress));

  return (
    <div
      className={`fixed inset-0 z-[100] flex flex-col items-center justify-center overflow-hidden select-none transition-[opacity,transform] duration-[420ms] ease-[cubic-bezier(0.22,1,0.36,1)] ${
        exiting ? 'pointer-events-none scale-[1.028] opacity-0' : 'scale-100 opacity-100'
      }`}
      style={{
        background:
          'radial-gradient(circle at 24% 82%, color-mix(in srgb, var(--accent-primary) 16%, transparent), transparent 56%), radial-gradient(circle at 80% 18%, color-mix(in srgb, var(--rail-accent) 14%, transparent), transparent 50%), var(--bg-canvas)',
      }}
    >
      {/* Layered drifting ink-wash mountain clouds */}
      <svg
        aria-hidden="true"
        viewBox="0 0 1200 720"
        preserveAspectRatio="xMidYMid slice"
        className="pointer-events-none absolute inset-0 h-full w-full"
      >
        <defs>
          <linearGradient id="mosuInkCloudA" x1="0%" y1="100%" x2="100%" y2="0%">
            <stop offset="0%" stopColor="#102B22" stopOpacity="0.30" />
            <stop offset="55%" stopColor="#266B53" stopOpacity="0.14" />
            <stop offset="100%" stopColor="#70DBAE" stopOpacity="0.02" />
          </linearGradient>
          <linearGradient id="mosuInkCloudB" x1="15%" y1="100%" x2="88%" y2="20%">
            <stop offset="0%" stopColor="#173C2F" stopOpacity="0.22" />
            <stop offset="60%" stopColor="#3B8C6E" stopOpacity="0.11" />
            <stop offset="100%" stopColor="#F7F3E8" stopOpacity="0" />
          </linearGradient>
          <linearGradient id="mosuJadeTrail" x1="0%" y1="100%" x2="100%" y2="0%">
            <stop offset="0%" stopColor="#087A50" stopOpacity="0" />
            <stop offset="50%" stopColor="#58C99E" stopOpacity="0.72" />
            <stop offset="100%" stopColor="#9AF0CE" stopOpacity="0" />
          </linearGradient>
          <filter id="mosuInkSoft" x="-15%" y="-15%" width="130%" height="130%">
            <feGaussianBlur stdDeviation="16" />
          </filter>
        </defs>

        {/* Bottom-left billowing ink-wash cloud bank (echoing V2 icon motif) */}
        <path
          className="mosu-splash-cloud-1"
          d="M -80 740 L -80 490 C 60 440, 150 480, 245 535 C 335 588, 420 520, 520 560 C 625 602, 705 642, 835 628 C 940 616, 1060 660, 1260 640 L 1260 760 Z"
          fill="url(#mosuInkCloudA)"
          filter="url(#mosuInkSoft)"
        />
        <path
          className="mosu-splash-cloud-2"
          d="M -60 760 L -60 560 C 90 525, 200 595, 325 568 C 460 540, 565 628, 725 600 C 890 572, 1020 500, 1250 540 L 1250 760 Z"
          fill="url(#mosuInkCloudB)"
          filter="url(#mosuInkSoft)"
        />

        {/* Delicate low-sweeping jade-mint cloud mist ribbon along the horizon */}
        <path
          className="mosu-splash-trail"
          d="M 80 615 C 310 565, 510 618, 760 562 C 920 526, 1050 545, 1170 505"
          fill="none"
          stroke="url(#mosuJadeTrail)"
          strokeWidth="2.5"
          strokeLinecap="round"
        />
      </svg>

      {/* Centerpiece Emblem + Inkstone Ripples */}
      <div className="relative z-10 flex flex-col items-center">
        <div className="relative flex h-32 w-32 items-center justify-center">
          {/* Concentric inkstone ripples */}
          <span
            aria-hidden="true"
            className="mosu-splash-ripple-1 absolute h-24 w-24 rounded-[28px] border border-[var(--accent-primary)]/35"
          />
          <span
            aria-hidden="true"
            className="mosu-splash-ripple-2 absolute h-24 w-24 rounded-[28px] border border-[var(--rail-accent)]/35"
          />

          {/* Soft ambient jade glow */}
          <div
            aria-hidden="true"
            className="absolute h-28 w-28 rounded-full blur-2xl opacity-30"
            style={{
              background:
                'radial-gradient(circle, var(--rail-accent) 0%, var(--accent-primary) 50%, transparent 72%)',
            }}
          />

          {/* Floating V2 "砚池飞鸿" Brand Icon */}
          <div className="mosu-splash-emblem relative flex h-24 w-24 items-center justify-center rounded-2xl shadow-[0_18px_42px_rgba(18,38,32,0.22)] ring-1 ring-black/5 dark:ring-white/10">
            <img
              src="/mosu-128.png"
              alt="墨溯 Mosu"
              className="h-24 w-24 rounded-2xl object-contain"
            />
          </div>
        </div>

        {/* Brand Typography */}
        <div
          className="mosu-splash-fade-up mt-4 flex flex-col items-center text-center"
          style={{ animationDelay: '70ms' }}
        >
          <div className="flex items-center gap-2.5">
            <h1 className="font-serif-cjk pl-[0.22em] text-[26px] font-semibold tracking-[0.22em] text-[var(--text-primary)]">
              墨溯
            </h1>
            <span className="rounded-md border border-[var(--accent-primary)]/25 bg-[var(--accent-primary)]/10 px-1.5 py-0.5 font-mono-code text-[10px] font-semibold tracking-[0.16em] text-[var(--accent-primary)]">
              MOSU
            </span>
          </div>
          <p className="mt-1.5 text-xs tracking-[0.14em] text-[var(--text-muted)]">
            砚池云起 · 本地个人记忆工作台
          </p>
        </div>

        {/* Hairline Ink-Brush Progress Track & Live Stage Status */}
        <div
          className="mosu-splash-fade-up mt-7 flex w-64 flex-col items-center gap-2.5"
          style={{ animationDelay: '150ms' }}
        >
          <div className="relative h-[3px] w-full overflow-hidden rounded-full bg-[var(--divider)]/85">
            <div
              className="relative h-full rounded-full transition-[width] duration-300 ease-out"
              style={{
                width: `${clamped}%`,
                background:
                  'linear-gradient(90deg, var(--bg-hero) 0%, var(--accent-primary) 62%, var(--rail-accent) 100%)',
              }}
            >
              <span
                aria-hidden="true"
                className="mosu-splash-shimmer absolute inset-y-0 left-0 w-1/2 bg-gradient-to-r from-transparent via-white/55 to-transparent"
              />
            </div>
          </div>

          <div className="flex w-full items-center justify-between text-[11px] text-[var(--text-muted)]">
            <span className="truncate">{stage.label}</span>
            <span className="font-mono-code tabular-nums opacity-75">{clamped}%</span>
          </div>
        </div>
      </div>

      {/* Bottom restrained trust footer */}
      <div
        className="mosu-splash-fade-up absolute bottom-6 flex items-center gap-1.5 text-[11px] text-[var(--text-muted)]/80"
        style={{ animationDelay: '220ms' }}
      >
        <Shield className="h-3.5 w-3.5 text-[var(--accent-primary)]/80" />
        <span>原始数据库严格只读 · 数据完全驻留本机</span>
      </div>
    </div>
  );
}
