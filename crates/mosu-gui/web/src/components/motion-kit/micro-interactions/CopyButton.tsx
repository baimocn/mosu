/**
 * 墨构 (ui-craft) 原创 MIT 一键复制微交互按钮（零额外图标库依赖）
 * 特性：复制/对勾 SVG 平滑切换、图标严格居中、aria-live 读屏反馈、尊重 prefers-reduced-motion。
 */
import { AnimatePresence, motion, useReducedMotion } from "motion/react";
import { useState } from "react";

export interface CopyButtonProps {
  text: string;
  label?: string;
  copiedLabel?: string;
  className?: string;
}

export function CopyButton({
  text,
  label = "复制",
  copiedLabel = "已复制",
  className = "",
}: CopyButtonProps) {
  const [copied, setCopied] = useState(false);
  const reduced = useReducedMotion();

  async function handleCopy() {
    try {
      await navigator.clipboard.writeText(text);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1600);
    } catch {
      setCopied(false);
    }
  }

  return (
    <button
      type="button"
      onClick={handleCopy}
      aria-label={copied ? copiedLabel : label}
      className={`inline-flex h-8 items-center justify-center gap-1.5 rounded-md border border-[var(--border-subtle)] bg-[var(--bg-surface)] px-2.5 text-xs font-medium text-[var(--text-primary)] transition-colors duration-150 hover:bg-[var(--bg-surface-subtle)] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[var(--brand-accent)] ${className}`}
    >
      <AnimatePresence mode="wait" initial={false}>
        {copied ? (
          <motion.svg
            key="check"
            aria-hidden="true"
            initial={{ opacity: 0, scale: reduced ? 1 : 0.7 }}
            animate={{ opacity: 1, scale: 1 }}
            exit={{ opacity: 0, scale: reduced ? 1 : 0.7 }}
            transition={{ duration: reduced ? 0.01 : 0.16 }}
            className="h-3.5 w-3.5 text-[var(--status-success)]"
            viewBox="0 0 24 24"
            fill="none"
          >
            <path
              d="M5 12.5 9.5 17 19 7.5"
              stroke="currentColor"
              strokeWidth="2.2"
              strokeLinecap="round"
              strokeLinejoin="round"
            />
          </motion.svg>
        ) : (
          <motion.svg
            key="copy"
            aria-hidden="true"
            initial={{ opacity: 0, scale: reduced ? 1 : 0.7 }}
            animate={{ opacity: 1, scale: 1 }}
            exit={{ opacity: 0, scale: reduced ? 1 : 0.7 }}
            transition={{ duration: reduced ? 0.01 : 0.16 }}
            className="h-3.5 w-3.5 text-[var(--text-secondary)]"
            viewBox="0 0 24 24"
            fill="none"
          >
            <rect x="9" y="9" width="11" height="11" rx="2" stroke="currentColor" strokeWidth="1.8" />
            <path
              d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"
              stroke="currentColor"
              strokeWidth="1.8"
              strokeLinecap="round"
            />
          </motion.svg>
        )}
      </AnimatePresence>
      <span aria-live="polite">{copied ? copiedLabel : label}</span>
    </button>
  );
}
