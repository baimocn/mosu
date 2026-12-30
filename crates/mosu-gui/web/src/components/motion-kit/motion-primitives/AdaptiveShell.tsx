/**
 * 墨构 (ui-craft) 共享布局平滑让位容器（配套 motion）
 * 侧栏或详情面板改宽时，相邻主内容区自动 FLIP 平滑移位，告别生硬跳变。
 */
import { LayoutGroup, motion } from "motion/react";
import type { ReactNode } from "react";
import { SPRING_SNAPPY } from "./springs";

export interface AdaptiveShellProps {
  expanded: boolean;
  expandedWidth?: number;
  collapsedWidth?: number;
  sidebar: ReactNode;
  children: ReactNode;
  className?: string;
}

export function AdaptiveShell({
  expanded,
  expandedWidth = 248,
  collapsedWidth = 64,
  sidebar,
  children,
  className = "",
}: AdaptiveShellProps) {
  return (
    <LayoutGroup>
      <div className={`flex min-h-0 w-full gap-4 ${className}`}>
        <motion.aside
          layout
          transition={SPRING_SNAPPY}
          style={{ width: expanded ? expandedWidth : collapsedWidth }}
          className="shrink-0 overflow-hidden"
        >
          {sidebar}
        </motion.aside>
        <motion.main layout transition={SPRING_SNAPPY} className="min-w-0 flex-1">
          {children}
        </motion.main>
      </div>
    </LayoutGroup>
  );
}
