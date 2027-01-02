import React, { useEffect, useId, useMemo, useRef, useState } from 'react';
import { clsx, type ClassValue } from 'clsx';
import { twMerge } from 'tailwind-merge';
import { AnimatePresence, motion, useReducedMotion } from 'motion/react';
import { Check, ChevronDown, Copy, Search, X } from 'lucide-react';
import { SPRING_SNAPPY } from '@/components/motion-kit/motion-primitives/springs';
import { EASING_PRESETS } from '@/components/motion-kit/bezier-easing/presets';
import type { Session, SourceKind } from '@/types/mosu';
import { maskName } from '@/lib/demo';

export function cn(...classes: ClassValue[]): string {
  return twMerge(clsx(classes));
}

interface ButtonProps extends React.ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: 'primary' | 'secondary' | 'ghost' | 'danger';
  size?: 'xs' | 'sm' | 'md';
}

export function Button({
  variant = 'secondary',
  size = 'sm',
  className,
  children,
  ...props
}: ButtonProps) {
  const base =
    'inline-flex items-center justify-center gap-1.5 rounded-lg font-medium transition-[background-color,border-color,color,transform,opacity] duration-150 active:scale-[0.98] cursor-pointer disabled:opacity-45 disabled:cursor-not-allowed disabled:active:scale-100 select-none whitespace-nowrap';
  const sizes = {
    xs: 'h-7 px-2.5 text-xs',
    sm: 'h-8 px-3 text-[13px]',
    md: 'h-9 px-4 text-sm',
  };
  const variants = {
    primary:
      'bg-[var(--accent-action)] text-white hover:bg-[var(--accent-action-hover)] border border-transparent shadow-xs',
    secondary:
      'bg-[var(--bg-card)] text-[var(--text-primary)] border border-[var(--divider)] hover:bg-[var(--surface-hover)] hover:border-[color-mix(in_srgb,var(--text-muted)_36%,var(--divider))]',
    ghost:
      'bg-transparent text-[var(--text-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--text-primary)]',
    danger: 'bg-[var(--status-err)] text-white hover:opacity-90 border border-transparent',
  };
  return (
    <button
      type="button"
      className={cn(base, sizes[size], variants[variant], className)}
      {...props}
    >
      {children}
    </button>
  );
}

/** Stateful tactile copy button with spring icon morph & reduced-motion fallback. */
export function CopyActionButton({
  text,
  label = '复制',
  copiedLabel = '已复制',
  size = 'xs',
  className,
  onCopied,
}: {
  text: string;
  label?: string;
  copiedLabel?: string;
  size?: 'xs' | 'sm';
  className?: string;
  onCopied?: () => void;
}) {
  const [copied, setCopied] = useState(false);
  const reduced = useReducedMotion();

  async function handleCopy() {
    try {
      await navigator.clipboard.writeText(text);
      setCopied(true);
      onCopied?.();
      window.setTimeout(() => setCopied(false), 1600);
    } catch {
      setCopied(false);
    }
  }

  return (
    <Button
      variant="secondary"
      size={size}
      onClick={handleCopy}
      aria-label={copied ? copiedLabel : label}
      className={cn(
        copied && 'border-[var(--status-ok)] text-[var(--status-ok)]',
        className
      )}
    >
      <AnimatePresence mode="wait" initial={false}>
        {copied ? (
          <motion.span
            key="copied"
            initial={{ opacity: 0, scale: reduced ? 1 : 0.72 }}
            animate={{ opacity: 1, scale: 1 }}
            exit={{ opacity: 0, scale: reduced ? 1 : 0.72 }}
            transition={{ duration: reduced ? 0.01 : 0.14 }}
            className="inline-flex items-center"
          >
            <Check className="h-3.5 w-3.5" />
          </motion.span>
        ) : (
          <motion.span
            key="idle"
            initial={{ opacity: 0, scale: reduced ? 1 : 0.72 }}
            animate={{ opacity: 1, scale: 1 }}
            exit={{ opacity: 0, scale: reduced ? 1 : 0.72 }}
            transition={{ duration: reduced ? 0.01 : 0.14 }}
            className="inline-flex items-center"
          >
            <Copy className="h-3.5 w-3.5" />
          </motion.span>
        )}
      </AnimatePresence>
      <span aria-live="polite">{copied ? copiedLabel : label}</span>
    </Button>
  );
}

/** Smooth tabular-nums KPI counter powered by golden Bézier easing. */
export function RollingMetric({
  value,
  durationMs = 520,
  formatter,
  className,
}: {
  value: number;
  durationMs?: number;
  formatter?: (n: number) => string;
  className?: string;
}) {
  const reduced = useReducedMotion();
  const [display, setDisplay] = useState(value);
  const prevRef = useRef(value);

  useEffect(() => {
    const startVal = prevRef.current;
    const endVal = value;
    prevRef.current = endVal;
    if (reduced || !Number.isFinite(endVal) || startVal === endVal) {
      setDisplay(endVal);
      return;
    }

    let rafId = 0;
    const startedAt = performance.now();
    const tick = (now: number) => {
      const progress = Math.min(1, (now - startedAt) / durationMs);
      const eased = EASING_PRESETS.enter.fn(progress);
      setDisplay(Math.round(startVal + (endVal - startVal) * eased));
      if (progress < 1) {
        rafId = window.requestAnimationFrame(tick);
      }
    };
    rafId = window.requestAnimationFrame(tick);
    return () => window.cancelAnimationFrame(rafId);
  }, [value, durationMs, reduced]);

  const formatted = formatter ? formatter(display) : display.toLocaleString('zh-CN');
  return <span className={cn('tabular-nums-strict', className)}>{formatted}</span>;
}

export function SourceBadge({
  source,
  compact = false,
}: {
  source: SourceKind;
  compact?: boolean;
}) {
  const isWechat = source === 'wechat';
  return (
    <span
      className={cn(
        'inline-flex shrink-0 whitespace-nowrap items-center rounded-md font-medium tracking-tight',
        compact ? 'px-1.5 py-0.5 text-[10px]' : 'px-2 py-0.5 text-[11px]'
      )}
      style={{
        color: isWechat ? 'var(--brand-wechat)' : 'var(--brand-qq)',
        backgroundColor: isWechat
          ? 'color-mix(in srgb, var(--brand-wechat) 11%, transparent)'
          : 'color-mix(in srgb, var(--brand-qq) 11%, transparent)',
        border: isWechat
          ? '1px solid color-mix(in srgb, var(--brand-wechat) 22%, transparent)'
          : '1px solid color-mix(in srgb, var(--brand-qq) 22%, transparent)',
      }}
    >
      {isWechat ? '微信' : 'QQ NT'}
    </span>
  );
}

export function PillBadge({
  children,
  tone = 'neutral',
  className,
}: {
  children: React.ReactNode;
  tone?: 'neutral' | 'ok' | 'warn' | 'err' | 'wechat' | 'qq' | 'seal';
  className?: string;
}) {
  const toneStyles: Record<string, React.CSSProperties> = {
    neutral: {
      color: 'var(--text-secondary)',
      backgroundColor: 'var(--bg-card-elevated)',
    },
    ok: {
      color: 'var(--status-ok)',
      backgroundColor: 'color-mix(in srgb, var(--status-ok) 12%, transparent)',
    },
    warn: {
      color: 'var(--status-warn)',
      backgroundColor: 'color-mix(in srgb, var(--status-warn) 13%, transparent)',
    },
    err: {
      color: 'var(--status-err)',
      backgroundColor: 'color-mix(in srgb, var(--status-err) 13%, transparent)',
    },
    wechat: {
      color: 'var(--brand-wechat)',
      backgroundColor: 'color-mix(in srgb, var(--brand-wechat) 12%, transparent)',
    },
    qq: {
      color: 'var(--brand-qq)',
      backgroundColor: 'color-mix(in srgb, var(--brand-qq) 12%, transparent)',
    },
    seal: {
      color: 'var(--accent-seal)',
      backgroundColor: 'var(--accent-seal-soft)',
    },
  };
  return (
    <span
      className={cn(
        'inline-flex items-center gap-1 rounded-full px-2.5 py-0.5 text-xs font-medium',
        className
      )}
      style={toneStyles[tone]}
    >
      {children}
    </span>
  );
}

export function Card({
  children,
  variant = 'default',
  className,
}: {
  children: React.ReactNode;
  variant?: 'default' | 'elevated' | 'recessed' | 'interactive';
  className?: string;
}) {
  const styles = {
    default: 'bg-[var(--bg-card)] border-[var(--divider)]',
    elevated: 'bg-[var(--bg-card)] border-[var(--divider)]',
    recessed: 'bg-[var(--bg-card-elevated)] border-[var(--divider-subtle)]',
    interactive:
      'bg-[var(--bg-card)] border-[var(--divider)] transition-[border-color,background-color] duration-150 hover:border-[color-mix(in_srgb,var(--accent-primary)_42%,var(--divider))]',
  };
  return (
    <div
      className={cn('rounded-xl border', styles[variant], className)}
      style={{
        boxShadow:
          variant === 'elevated'
            ? 'var(--shadow-elevated)'
            : variant === 'recessed'
              ? 'none'
              : 'var(--shadow-subtle)',
      }}
    >
      {children}
    </div>
  );
}

export function Input({
  className,
  ...props
}: React.InputHTMLAttributes<HTMLInputElement>) {
  return (
    <input
      className={cn(
        'h-8 w-full rounded-lg border border-[var(--divider)] bg-[var(--bg-input)] px-2.5 text-[13px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)] transition-[border-color,box-shadow] duration-150 focus:border-[var(--accent-primary)] focus:outline-none focus:ring-2 focus:ring-[var(--focus-ring)]',
        className
      )}
      {...props}
    />
  );
}

export function Textarea({
  className,
  ...props
}: React.TextareaHTMLAttributes<HTMLTextAreaElement>) {
  return (
    <textarea
      className={cn(
        'w-full rounded-lg border border-[var(--divider)] bg-[var(--bg-input)] p-2.5 text-[13px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)] transition-[border-color,box-shadow] duration-150 focus:border-[var(--accent-primary)] focus:outline-none focus:ring-2 focus:ring-[var(--focus-ring)] resize-none',
        className
      )}
      {...props}
    />
  );
}

export function SubTabs<T extends string>({
  tabs,
  value,
  onChange,
}: {
  tabs: { id: T; label: string; badge?: number | string }[];
  value: T;
  onChange: (next: T) => void;
}) {
  const indicatorId = useId();
  return (
    <div
      role="tablist"
      className="inline-flex items-center gap-1 rounded-lg border border-[var(--divider)] bg-[var(--bg-card-elevated)] p-1"
    >
      {tabs.map((tab) => {
        const active = tab.id === value;
        return (
          <button
            key={tab.id}
            type="button"
            role="tab"
            aria-selected={active}
            onClick={() => onChange(tab.id)}
            className={cn(
              'relative inline-flex h-7 items-center gap-1.5 rounded-md px-3 text-xs font-medium transition-colors duration-150 cursor-pointer select-none',
              active
                ? 'text-[var(--text-primary)]'
                : 'text-[var(--text-secondary)] hover:text-[var(--text-primary)]'
            )}
          >
            {active && (
              <motion.span
                layoutId={`mosu-subtab-${indicatorId}`}
                transition={SPRING_SNAPPY}
                className="absolute inset-0 rounded-md border border-[var(--divider)] bg-[var(--bg-card)] shadow-xs"
              />
            )}
            <span className="relative z-10">{tab.label}</span>
            {tab.badge !== undefined && (
              <span className="relative z-10 rounded-full bg-[var(--bg-card-elevated)] px-1.5 text-[10px] tabular-nums-strict text-[var(--text-muted)]">
                {tab.badge}
              </span>
            )}
          </button>
        );
      })}
    </div>
  );
}

export function DialogModal({
  open,
  onClose,
  title,
  subtitle,
  children,
  footer,
  maxWidthClass = 'max-w-xl',
}: {
  open: boolean;
  onClose: () => void;
  title: string;
  subtitle?: string;
  children: React.ReactNode;
  footer?: React.ReactNode;
  maxWidthClass?: string;
}) {
  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onClose();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [open, onClose]);

  if (!open) return null;
  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/45 p-4 backdrop-blur-[2px]"
      onClick={onClose}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-label={title}
        className={cn(
          'flex max-h-[85vh] w-full flex-col overflow-hidden rounded-2xl border border-[var(--divider)] bg-[var(--bg-card)]',
          maxWidthClass
        )}
        style={{ boxShadow: 'var(--shadow-popover)' }}
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-start justify-between gap-3 border-b border-[var(--divider)] px-5 py-4">
          <div>
            <h3 className="font-serif-cjk text-base font-semibold text-[var(--text-primary)]">
              {title}
            </h3>
            {subtitle && (
              <p className="mt-0.5 text-xs text-[var(--text-muted)]">{subtitle}</p>
            )}
          </div>
          <button
            type="button"
            aria-label="关闭弹窗"
            onClick={onClose}
            className="rounded-md p-1 text-[var(--text-muted)] hover:bg-[var(--surface-hover)] hover:text-[var(--text-primary)] cursor-pointer"
          >
            <X className="h-4 w-4" />
          </button>
        </div>
        <div className="overflow-y-auto px-5 py-4">{children}</div>
        {footer && (
          <div className="flex items-center justify-end gap-2 border-t border-[var(--divider)] bg-[var(--bg-card-elevated)]/60 px-5 py-3">
            {footer}
          </div>
        )}
      </div>
    </div>
  );
}

/** Searchable session selector replacing manual session ID typing. */
export function SessionCombobox({
  sessions,
  value,
  onChange,
  demoMode,
  placeholder = '全部会话（或搜索联系人/群聊）',
  allowAll = true,
  sourceFilter,
}: {
  sessions: Session[];
  value: { source: SourceKind; id: string } | null;
  onChange: (next: { source: SourceKind; id: string } | null) => void;
  demoMode: boolean;
  placeholder?: string;
  allowAll?: boolean;
  sourceFilter?: SourceKind | null;
}) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState('');
  const ref = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const onOutside = (e: MouseEvent) => {
      if (ref.current && !ref.current.contains(e.target as Node)) setOpen(false);
    };
    document.addEventListener('mousedown', onOutside);
    return () => document.removeEventListener('mousedown', onOutside);
  }, []);

  const selected = useMemo(
    () =>
      value
        ? sessions.find((s) => s.source === value.source && s.id === value.id) ?? null
        : null,
    [sessions, value]
  );

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    return sessions
      .filter((s) => !sourceFilter || s.source === sourceFilter)
      .filter((s) => {
        if (!q) return true;
        const display = maskName(s.title, demoMode).toLowerCase();
        return (
          display.includes(q) ||
          s.title.toLowerCase().includes(q) ||
          s.id.toLowerCase().includes(q)
        );
      })
      .slice(0, 80);
  }, [sessions, sourceFilter, query, demoMode]);

  return (
    <div ref={ref} className="relative min-w-[220px]">
      <button
        type="button"
        onClick={() => setOpen((v) => !v)}
        className="flex h-8 w-full items-center justify-between gap-2 rounded-lg border border-[var(--divider)] bg-[var(--bg-input)] px-2.5 text-left text-[13px] text-[var(--text-primary)] transition-colors duration-150 hover:border-[var(--accent-primary)] cursor-pointer"
      >
        <span className="flex min-w-0 items-center gap-1.5 truncate">
          {selected ? (
            <>
              <SourceBadge source={selected.source} compact />
              <span className="truncate">{maskName(selected.title, demoMode)}</span>
            </>
          ) : (
            <span className="truncate text-[var(--text-muted)]">{placeholder}</span>
          )}
        </span>
        <ChevronDown className="h-3.5 w-3.5 shrink-0 text-[var(--text-muted)]" />
      </button>

      {open && (
        <div
          className="absolute left-0 right-0 top-9 z-40 overflow-hidden rounded-xl border border-[var(--divider)] bg-[var(--bg-card)]"
          style={{ boxShadow: 'var(--shadow-popover)' }}
        >
          <div className="flex items-center gap-1.5 border-b border-[var(--divider)] px-2.5 py-2">
            <Search className="h-3.5 w-3.5 text-[var(--text-muted)]" />
            <input
              autoFocus
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder="输入联系人或群名称筛选…"
              className="w-full bg-transparent text-xs text-[var(--text-primary)] placeholder:text-[var(--text-muted)] focus:outline-none"
            />
          </div>
          <div className="max-h-60 overflow-y-auto p-1">
            {allowAll && (
              <button
                type="button"
                onClick={() => {
                  onChange(null);
                  setOpen(false);
                }}
                className={cn(
                  'flex w-full items-center justify-between rounded-md px-2.5 py-1.5 text-xs cursor-pointer',
                  !value
                    ? 'bg-[var(--surface-selected)] font-medium text-[var(--text-primary)]'
                    : 'text-[var(--text-secondary)] hover:bg-[var(--surface-hover)]'
                )}
              >
                <span>全部会话</span>
              </button>
            )}
            {filtered.map((s) => {
              const active = value?.id === s.id && value?.source === s.source;
              return (
                <button
                  key={`${s.source}:${s.id}`}
                  type="button"
                  onClick={() => {
                    onChange({ source: s.source, id: s.id });
                    setOpen(false);
                  }}
                  className={cn(
                    'flex w-full items-center justify-between gap-2 rounded-md px-2.5 py-1.5 text-left text-xs cursor-pointer',
                    active
                      ? 'bg-[var(--surface-selected)] text-[var(--text-primary)]'
                      : 'text-[var(--text-primary)] hover:bg-[var(--surface-hover)]'
                  )}
                >
                  <span className="flex min-w-0 items-center gap-1.5">
                    <SourceBadge source={s.source} compact />
                    <span className="truncate">{maskName(s.title, demoMode)}</span>
                  </span>
                  <span className="shrink-0 text-[11px] tabular-nums-strict text-[var(--text-muted)]">
                    {s.message_count} 条
                  </span>
                </button>
              );
            })}
            {filtered.length === 0 && (
              <div className="py-4 text-center text-xs text-[var(--text-muted)]">
                未找到匹配的会话
              </div>
            )}
          </div>
        </div>
      )}
    </div>
  );
}
