/**
 * 墨构 (ui-craft) 原创 MIT 弹簧回弹开关（洁净室实现）
 * 特性：完整 role="switch" / aria-checked、键盘焦点环、滑块物理回弹与 prefers-reduced-motion 自动降级。
 */
import { motion, useReducedMotion } from "motion/react";

export interface SpringSwitchProps {
  checked: boolean;
  onChange: (next: boolean) => void;
  label: string;
  disabled?: boolean;
  className?: string;
}

export function SpringSwitch({
  checked,
  onChange,
  label,
  disabled = false,
  className = "",
}: SpringSwitchProps) {
  const reduced = useReducedMotion();

  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      disabled={disabled}
      onClick={() => onChange(!checked)}
      className={`relative inline-flex h-6 w-11 shrink-0 cursor-pointer items-center rounded-full border border-[var(--border-subtle)] p-0.5 transition-colors duration-200 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[var(--brand-accent)] disabled:cursor-not-allowed disabled:opacity-50 ${
        checked ? "bg-[var(--brand-accent)]" : "bg-[var(--bg-surface-subtle)]"
      } ${className}`}
    >
      <motion.span
        layout
        transition={
          reduced
            ? { duration: 0.01 }
            : { type: "spring", stiffness: 520, damping: 28, mass: 0.7 }
        }
        style={{ marginLeft: checked ? "auto" : 0 }}
        className="block h-5 w-5 rounded-full bg-[var(--bg-surface)] shadow-[var(--shadow-sm)]"
      />
    </button>
  );
}
