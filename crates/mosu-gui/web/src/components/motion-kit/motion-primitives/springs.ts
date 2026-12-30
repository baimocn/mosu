/**
 * 墨构 (ui-craft) 校准弹簧与无障碍动效配置（配套 motion）
 */
import { createElement, type ReactNode } from "react";
import type { Transition } from "motion/react";
import { MotionConfig } from "motion/react";

/** 干脆利落的 UI 布局弹簧（侧栏折叠、Tab 指示条、面板让位） */
export const SPRING_SNAPPY: Transition = {
  type: "spring",
  stiffness: 420,
  damping: 32,
  mass: 0.8,
};

/** 柔和自然的卡片/弹窗过渡 */
export const SPRING_GENTLE: Transition = {
  type: "spring",
  stiffness: 300,
  damping: 30,
  mass: 0.9,
};

/** 小控件轻回弹（Switch 滑块、图标切换） */
export const SPRING_MICRO: Transition = {
  type: "spring",
  stiffness: 520,
  damping: 26,
  mass: 0.7,
};

/** 在应用顶层包裹以全局响应操作系统的 prefers-reduced-motion 设置 */
export function UiCraftMotionProvider({ children }: { children: ReactNode }) {
  return createElement(
    MotionConfig,
    { reducedMotion: "user", transition: SPRING_SNAPPY },
    children
  );
}
