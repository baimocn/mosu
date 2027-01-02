# Mosu IM 管家 Codex 路线图（1C–2C）完成与验收记录

日期：2027-01-02

## 覆盖范围

依据 Codex 在 IM 管家重构阶段给出的清单（`1A` / `1B` 已完成），本轮逐项补齐并验收以下全部阶段：

| 阶段 | 核心能力 | 主要改动 | 验收结果 |
|---|---|---|---|
| **1C**（收尾） | 上下文选择、本机拖放、`@` 引用（含键盘 `Enter` 残留 `\n` 修复） | `AgentView.tsx`、`AtMentionMenu.tsx`、`atMention.ts`、`useComposerDrop.ts` | **PASS**（`@Alice` + `ArrowDown` + `Enter` 后 `textarea.value === ""`，区分微信/QQ 同名会话，邮箱不误触发） |
| **1D** | 四档权限（计划模式 / 变更前确认 / 自主模式 / 完全访问）接入真实 Pi 执行层 + 完全访问二次确认弹窗 + 对话内审批与变更预览 | `mosu-gui/src/pi/workspaces.rs`、`pi/approval.rs`、`pi/local.rs`、`pi/mcp.rs`、`pi/personal.rs`、`pi.rs`、`commands.rs`、`PiAccessPanel.tsx`、`PiApprovalCard.tsx` | **PASS**（工作空间上限与单文件只读在 Rust 宿主强制校验；`完全访问` 需 `role="dialog"` 二次确认；命令执行与外部 MCP 调用仍逐次确认） |
| **2A** | 实时执行进度、自动折叠步骤轨迹、`等待你的确认` 状态、停止并放回输入框、失败恢复（含 `编辑重试`） | `AgentView.tsx`、`PiApprovalCard.tsx`、`pi/approval.rs` | **PASS**（`QA:流` → 停止 → `.agent-stopped-bar` 展示并可通过 `放回输入框` 恢复原问题；中断/失败轮次支持 `从检查点继续` / `重新运行` / `编辑重试`） |
| **2B** | 多任务与会话管理（侧栏实时搜索、`进行中 / 待确认` 分组、`已固定` 置顶分组、固定/取消固定、重命名、后台多会话状态指示） | `mosu-ai/src/store.rs`（增量可空 `pinned_at_ms` 列，保留 Neon/alpha.8 往返兼容）、`commands.rs`、`lib.rs`、`AgentView.tsx` | **PASS**（搜索过滤、重命名、固定/取消固定、后台审批 `待确认` 浮置分组与去重 `草稿：` 前缀均通过验证） |
| **2C** | 右侧成果工作区（`≥1100px` 非模态并排 / `<1100px` 模态阅读页）、文档/变更/时间线/清单四视图、草稿/已保存状态、清单勾选跨关闭持久化并同步回文档 tab、引用回输入、切会话自动关闭 | `pi/approval.rs`（`mosu:pi-artifact`）、`web/src/lib/artifact.ts`、`ArtifactWorkspace.tsx`、`AgentView.tsx`、`styles/workspace.css` | **PASS**（`1440→834→1100→1440` 动态缩放零重叠、零溢出；`学生证` 勾选在关闭重开后保持 `2/5` 并同步至 `文档` tab；切会话自动关闭；`引用` 填入输入框） |

## 自动化与门禁结果

- **Rust 全仓测试**：`cargo test --locked --workspace -- --test-threads=1`（14 crates 全部通过，含新增 `mosu-ai::store::tests::conversation_pin_floats_to_top_without_mutating_turns`、`mosu-gui::pi::approval::tests::broker_resolves_and_cancels_scoped_to_conversation`、`mosu-gui::pi::workspaces::tests::turn_tier_maps_safely_and_respects_legacy_mode` 及 `alpha8_and_neon_round_trip_preserves_archive_and_task_history`）。
- **Rust Clippy**：`cargo clippy --locked --workspace --all-targets -- -D warnings` 0 警告。
- **前端构建与单元测试**：`tsc -b && vite build` 通过；`node --experimental-strip-types --test tests/*.test.mjs` **23/23 通过**（含 `artifact.test.mjs` 4 项与更新后的 `pi-access.test.mjs` 3 项）。
- **UI Craft 静态门禁**：`PiAccessPanel.tsx`、`PiApprovalCard.tsx`、`ArtifactWorkspace.tsx`、`AtMentionMenu.tsx`、`ContextPicker.tsx`、`AgentView.tsx`、`ui.tsx`、`workspace.css` 均 **0 ERROR / 0 WARN**。

## 浏览器端到端与多视口视觉验收

在完全隔离的合成数据环境（`http://127.0.0.1:1435/?window=agent`，验收后已销毁临时目录并关闭服务）完成两轮验收：

- 视口覆盖：`1440×900`（浅色 & 深色）、`1100×800`、`834×1194`、`390×844`——**全部 `scrollWidth <= innerWidth`（零横向溢出），控制台 0 报错**。
- 首轮发现并当场修复的 6 项问题（复测 **6/6 PASS**）：
  1. `@Alice` 键盘 `Enter` 选中后残留 `"\n"` → 增加 `justSelectedMentionRef` 合成换行保护，复测 `ta === ""`。
  2. 外部流中断时 `.agent-stopped-bar` 未出现 → 新增 `stoppedPendingRef` 在 `loadDetail` 完成后兜底绑定中断轮次原文，复测 `放回输入框` 正常恢复。
  3. 侧栏 `草稿：草稿：...` 重复前缀 → 去除已有前缀后统一拼接。
  4. `DialogModal` 缺少 `role="dialog"` / `aria-modal="true"` → 已补齐。
  5. `清单` tab 勾选未同步回 `文档` tab → 新增 `syncedDocumentMarkdown` 同步渲染勾选态。
  6. 侧栏悬停操作栏半透明遮字 → 改为实底紧凑 `var(--space-6)` 按钮栏，符合 `check_design.py` Token 纪律。

## 边界说明

- 本轮修改保留在 `codex/mosu-workbench` 工作树中，**未自动提交 Git、未替换本机安装版 `~/.local/bin/mosu-gui`、未推送 GitHub**。
- 真实 OS 级 WebKitGTK 拖放、真实外部模型网关与 Windows/macOS 原生窗口人工验收仍独立于上述合成浏览器验收。
