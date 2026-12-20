All checks reconcile: the 1C packages are fmt-clean (`cargo fmt -p mosu-ai -p mosu-agent -p mosu-gui -- --check` → exit 0, no diffs); the earlier `FMT_FAIL` was from broad pre-existing drift in unrelated crates under `--all`. My earlier `FMT_OK` note stands for the module scope.

Verification complete. Final report below.

---

# 独立验收报告 — 模块 1C（桌面连续会话 UI）

## 一、基线与方法
- 工作树：`/home/baimo/.codex/worktrees/im-agent-conversations/mosu`，分支 `codex/im-agent-conversations`，HEAD `b649416`（1A `7f984bb`、1B `b649416` 已提交，领先 origin/main 2 个提交）。
- 未提交差异范围：`mosu-ai/src/store.rs`、`mosu-gui/src/backend.rs`、`state.rs`、`views/agent.rs`、`views/mod.rs`，新增 `views/agent_conversation.rs`（未跟踪），另有验证文档。
- 方法：**只读复核 + 隔离的临时合成数据测试**。所有临时测试模块均在运行后删除，`state.rs` 已按字节还原（sha256 `f1c3627…b567978`，与改动前一致），临时目录全部清理。**未 git commit，未读取真实聊天/配置/凭据，未外发/推送/装包/起代理，未改动其它页面，未削弱既有测试**。
- 说明：实现报告只用于定位声明，下列结论均为独立复核所得。

## 二、独立执行的检查
- 官方测试（`cargo test --locked -p mosu-ai -p mosu-agent -p mosu-gui`）：mosu-ai 7+5 通过；mosu-agent 9+4 通过；mosu-gui **27 通过 / 4 ignored**（ignored 为真实数据用例）。与我此前独立运行一致。
- `cargo fmt -p mosu-ai -p mosu-agent -p mosu-gui -- --check` → **0 diff，exit 0**（模块内格式干净；`--all` 显示的漂移全在与本模块无关的既有 crate）。
- `git diff --check` 干净；clippy `-D warnings` 此前在本工作树为绿。差异未删改任何既有测试。
- 我另加的**临时合成测试**（运行后即删）：
  1. 三轮消息流（顺序/文本/状态 + 渲染不 panic）；2. 重试复用同一轮并递增 generation；3. 停止取消真实 `CancellationHandle`；4. 范围摘要使用“已持久化 scope”而非编辑缓冲。全部通过（其中标题反映最新问题，非首问——据此修正我最初一条写错的断言）。
  2. **中文 IME 无头测试**（镜像 `search.rs` 的 IME 用例，驱动 composer 的 `text_editor`）：`Opened`/`Preedit` **不产生任何消息**（不会误发），`Commit("你好")` 恰好产生一条 `AgentDraftEdited(Edit(Paste("你好")))`，应用于真实 `Content` 后文本为“你好”。通过。
  3. **旧运行入口测试**：合成 `RunRecord`（问题/答案/完成态）经 `RunStore::save` 落盘 → 新建 `MosuApp::with_paths` 后 `run_summaries` 含该记录且**不混入会话列表**；`Message::LoadRunRecord(id)` 载入后 `selected_run_id`/`agent_answer`/`agent_legacy_record.question` 正确；`views::agent::view` 渲染旧记录面板不 panic；`CloseAgentLegacyRun` 可清除。通过。

## 三、逐项对照（离线契约 / 真实模型 / 桌面交互 分开标注）
| 1C 验收项 | 结论 | 证据类别 |
|---|---|---|
| 消息流（问/答/推理/状态、连续多轮） | 通过 | 离线状态测试 + `context.rs` 装配跳过 `InProgress`，预建当前轮不重复 |
| 会话切换草稿隔离/恢复 | 通过 | 独立测试：切换/新建后草稿空、切回恢复；重开进程从 `ai.db` 重载草稿 |
| 当前对象/日期约束修正 | 通过 | 独立测试：范围摘要用持久化 scope 而非编辑缓冲；`apply_agent_scope` 校验（来源需配会话、起始≤结束） |
| 真实停止 | 通过 | 独立测试：`StopAgent` 取消真实句柄；后台把 cancellation 传入引擎，轮次置 `Stopped` |
| 失败重试 | 通过 | 独立测试：重试复用同一轮、generation+1；`retry_turn` 重置 |
| 重启 & 旧运行入口 | 通过 | 草稿/轮次重载 + 旧运行独立列表/打开/渲染/关闭测试 |
| 720×520 窄屏 | 通过 | `layout` 断点：viewport≈720-56 时侧栏收起为单 pane，选中/新建自动收起、可重开；`min_size 720x520` |
| 中文 IME 输入 | 通过 | 无头 `text_editor` IME 测试：拼音预编辑不触发消息，提交产生携带中文的编辑动作 |
| 连续对话 | 通过 | 装配历史轮次 + 跨重启持久化 |
- 后端“仅用临时目录+合成数据”一致性：GUI 统一用注入的 `ai_db_path`，`run_agent_streaming` 收到该路径，避免 GUI/后台读写不同库（旧报告的该缺陷已修复）。

## 四、缺陷
- **未发现功能性缺陷**。实现报告的关键声明均被独立证据证实；无阻塞项。
- 非代码问题（仅提示，不计入失败）：`docs/verification/2026-12-18-im-agent-1c-partial-deepseek.md` 描述的是**旧的仅改 `state.rs`、20 处编译错误、视图未接线**的状态，与当前树（可编译、视图已接线、新增测试齐全）完全不符，属过期文档，**不可作为 1C 证据**；建议更新或删除。`2026-12-18-im-agent-progress.md` 亦仅为过程记录，不作为证据。

## 五、明确未验证（环境所限，如实标注，不据此判失败）
- **真实桌面交互**：未启动真实 iced 窗口（无头环境且避免触碰真实数据），故 720×520 的真实像素渲染、鼠标/布局交互未实机运行——仅以无头 widget/layout 测试与源码复核覆盖。
- **真实 IME**：未接操作系统输入法进程实测；已用无头 `text_editor` IME 事件流验证“预编辑不发、提交携带中文”的契约。
- **真实模型语义**：如“上周”自然语言日期归一、对象/责任人自然语言解析、工具取数边界在真实模型下的行为——需真实模型，未运行；该层属 1B/模型侧语义，非 1C UI 契约本身。

结论：1C 的离线契约（消息流、草稿、范围、停止、重试、重启/旧运行、窄屏、中文输入、连续会话）全部独立通过，未发现需要修复的缺陷；仅真实桌面/IME/模型三类运行时行为受环境限制未实机验证，已按要求如实标注而非判失败。

PASS