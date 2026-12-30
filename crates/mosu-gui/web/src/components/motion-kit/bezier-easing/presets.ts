/**
 * 墨构 (ui-craft) 黄金缓动曲线预设（基于内嵌 MIT bezier-easing 引擎）
 * 覆盖常规位移、入场、退场与小控件微回弹四套标准曲线。
 */
import BezierEasing from "./index";

export interface EasingPreset {
  readonly coords: readonly [number, number, number, number];
  readonly css: string;
  readonly durationMs: number;
  readonly fn: (t: number) => number;
}

export const EASING_PRESETS = {
  /** 标准位移 / 布局切换：起步果断，末段柔和刹停 */
  standard: {
    coords: [0.22, 1, 0.36, 1] as const,
    css: "cubic-bezier(0.22, 1, 0.36, 1)",
    durationMs: 240,
    fn: BezierEasing(0.22, 1, 0.36, 1),
  },
  /** 元素入场（Enter）：轻盈进入、毫不拖泥带水 */
  enter: {
    coords: [0.16, 1, 0.3, 1] as const,
    css: "cubic-bezier(0.16, 1, 0.3, 1)",
    durationMs: 220,
    fn: BezierEasing(0.16, 1, 0.3, 1),
  },
  /** 元素退场（Exit）：干脆加速收走，不阻塞下一步操作 */
  exit: {
    coords: [0.4, 0, 1, 1] as const,
    css: "cubic-bezier(0.4, 0, 1, 1)",
    durationMs: 160,
    fn: BezierEasing(0.4, 0, 1, 1),
  },
  /** 小控件微回弹（仅用于 Switch / 图标按钮，禁用于大面板） */
  microBounce: {
    coords: [0.34, 1.56, 0.64, 1] as const,
    css: "cubic-bezier(0.34, 1.56, 0.64, 1)",
    durationMs: 200,
    fn: BezierEasing(0.34, 1.56, 0.64, 1),
  },
} satisfies Record<string, EasingPreset>;

export { BezierEasing };
