/**
 * 墨构 (ui-craft) 共享指示器弹簧标签栏（配套 motion）
 */
import { motion } from "motion/react";
import { useId } from "react";
import { SPRING_SNAPPY } from "./springs";

export interface TabItem<T extends string = string> {
  id: T;
  label: string;
}

export interface SpringTabsProps<T extends string = string> {
  items: readonly TabItem<T>[];
  activeId: T;
  onChange: (id: T) => void;
  ariaLabel?: string;
  className?: string;
}

export function SpringTabs<T extends string = string>({
  items,
  activeId,
  onChange,
  ariaLabel = "View switcher",
  className = "",
}: SpringTabsProps<T>) {
  const layoutId = useId();

  return (
    <div
      role="tablist"
      aria-label={ariaLabel}
      className={`inline-flex items-center gap-1 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-surface-subtle)] p-1 ${className}`}
    >
      {items.map((item) => {
        const active = item.id === activeId;
        return (
          <button
            key={item.id}
            type="button"
            role="tab"
            aria-selected={active}
            onClick={() => onChange(item.id)}
            className="relative rounded-md px-3 py-1.5 text-sm font-medium text-[var(--text-primary)] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[var(--brand-accent)]"
          >
            {active && (
              <motion.span
                layoutId={`tab-pill-${layoutId}`}
                transition={SPRING_SNAPPY}
                className="absolute inset-0 rounded-md bg-[var(--bg-surface)] shadow-[var(--shadow-sm)]"
              />
            )}
            <span className="relative z-10">{item.label}</span>
          </button>
        );
      })}
    </div>
  );
}
