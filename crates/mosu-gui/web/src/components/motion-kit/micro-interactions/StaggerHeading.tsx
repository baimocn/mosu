/**
 * 墨构 (ui-craft) 原创 MIT 克制标题逐段/逐词入场组件（洁净室实现）
 * 仅用于 Hero 主标题：总入场节奏 ≤ 550ms、强制 text-wrap: balance、支持 reduced-motion 瞬时呈现。
 */
import { motion, useReducedMotion } from "motion/react";

export interface StaggerHeadingProps {
  text: string;
  splitBy?: "word" | "char";
  staggerSec?: number;
  className?: string;
}

export function StaggerHeading({
  text,
  splitBy = "word",
  staggerSec = 0.035,
  className = "",
}: StaggerHeadingProps) {
  const reduced = useReducedMotion();
  const units = splitBy === "char" ? Array.from(text) : text.split(/(\s+)/);

  if (reduced) {
    return <h1 className={`[text-wrap:balance] ${className}`}>{text}</h1>;
  }

  return (
    <h1 aria-label={text} className={`[text-wrap:balance] ${className}`}>
      {units.map((unit, idx) =>
        /^\s+$/.test(unit) ? (
          <span key={`sp-${idx}`}>{unit}</span>
        ) : (
          <motion.span
            key={`u-${idx}`}
            aria-hidden="true"
            initial={{ opacity: 0, y: 12, filter: "blur(4px)" }}
            animate={{ opacity: 1, y: 0, filter: "blur(0px)" }}
            transition={{
              duration: 0.34,
              delay: Math.min(idx * staggerSec, 0.38),
              ease: [0.16, 1, 0.3, 1],
            }}
            className="inline-block will-change-transform"
          >
            {unit}
          </motion.span>
        )
      )}
    </h1>
  );
}
