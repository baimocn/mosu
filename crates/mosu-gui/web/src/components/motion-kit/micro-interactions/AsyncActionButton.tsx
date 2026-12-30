/**
 * 墨构 (ui-craft) 原创 MIT 等待→完成态平滑按钮（洁净室实现）
 * 特性：idle / loading / done 三态平滑变形、图标严格几何居中、防重复提交、支持 reduced-motion。
 */
import { AnimatePresence, motion, useReducedMotion } from "motion/react";
import { useState, type ReactNode } from "react";

export type ActionState = "idle" | "loading" | "done";

export interface AsyncActionButtonProps {
  onAction: () => Promise<void> | void;
  idleLabel: ReactNode;
  loadingLabel?: ReactNode;
  doneLabel?: ReactNode;
  resetAfterMs?: number;
  className?: string;
}

export function AsyncActionButton({
  onAction,
  idleLabel,
  loadingLabel = "处理中…",
  doneLabel = "已完成",
  resetAfterMs = 1800,
  className = "",
}: AsyncActionButtonProps) {
  const [state, setState] = useState<ActionState>("idle");
  const reduced = useReducedMotion();

  async function handleClick() {
    if (state !== "idle") return;
    setState("loading");
    try {
      await onAction();
      setState("done");
      window.setTimeout(() => setState("idle"), resetAfterMs);
    } catch {
      setState("idle");
    }
  }

  const transition = reduced ? { duration: 0.01 } : { duration: 0.18, ease: [0.22, 1, 0.36, 1] as const };

  return (
    <button
      type="button"
      disabled={state === "loading"}
      onClick={handleClick}
      className={`inline-flex h-10 items-center justify-center gap-2 rounded-lg bg-[var(--brand-accent)] px-4 text-sm font-medium text-[var(--brand-on-accent)] transition-colors duration-150 hover:bg-[var(--brand-accent-hover)] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[var(--brand-accent)] disabled:cursor-wait disabled:opacity-85 ${className}`}
    >
      <AnimatePresence mode="wait" initial={false}>
        {state === "idle" && (
          <motion.span
            key="idle"
            initial={{ opacity: 0, y: reduced ? 0 : 4 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: reduced ? 0 : -4 }}
            transition={transition}
            className="inline-flex items-center gap-2"
          >
            {idleLabel}
          </motion.span>
        )}
        {state === "loading" && (
          <motion.span
            key="loading"
            initial={{ opacity: 0, y: reduced ? 0 : 4 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: reduced ? 0 : -4 }}
            transition={transition}
            className="inline-flex items-center gap-2"
          >
            <svg
              aria-hidden="true"
              className="h-4 w-4 animate-spin"
              viewBox="0 0 24 24"
              fill="none"
            >
              <circle cx="12" cy="12" r="9" stroke="currentColor" strokeOpacity="0.25" strokeWidth="2.5" />
              <path d="M21 12a9 9 0 0 0-9-9" stroke="currentColor" strokeWidth="2.5" strokeLinecap="round" />
            </svg>
            <span>{loadingLabel}</span>
          </motion.span>
        )}
        {state === "done" && (
          <motion.span
            key="done"
            initial={{ opacity: 0, scale: reduced ? 1 : 0.92 }}
            animate={{ opacity: 1, scale: 1 }}
            exit={{ opacity: 0, scale: reduced ? 1 : 0.92 }}
            transition={transition}
            className="inline-flex items-center gap-2"
          >
            <svg aria-hidden="true" className="h-4 w-4" viewBox="0 0 24 24" fill="none">
              <path
                d="M5 12.5 9.5 17 19 7.5"
                stroke="currentColor"
                strokeWidth="2.2"
                strokeLinecap="round"
                strokeLinejoin="round"
              />
            </svg>
            <span>{doneLabel}</span>
          </motion.span>
        )}
      </AnimatePresence>
    </button>
  );
}
