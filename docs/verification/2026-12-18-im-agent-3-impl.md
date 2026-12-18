# Module 3 实施说明：持久任务、检查点与可恢复交付（IM 管家）

日期：2026-12-18（隔离 worktree `codex/im-agent-conversations`）
范围：仅本 worktree。测试数据全部为合成数据，使用临时目录；未读取真实
`MOSU_HOME`、真实聊天/配置/凭据；未做 git 提交、未外发、未安装到系统。

## 目标与做法

在既有 ReAct 单轮能力之上，围绕同一目标加入：持久任务状态、步骤、检查点、故障恢复
与可交付结果；简单问题仍直接执行，不强制规划。

- **任务状态机 + 步骤**（`mosu-ai` 存储层）：新增 `tasks` 表（`SCHEMA_VERSION` 3→4，
  纯增量迁移）与 `TaskRecord/TaskStep/TaskCheckpoint`、`TaskStatus`、`TaskStepStatus`、
  `TaskStepKind`、`TaskPlanSource`。任务按「所属轮次 ID」为键，重试世代复用同一任务而非重来。
- **规划**（`mosu-agent/src/task.rs`）：`plan_task` 仅在目标可被明确拆成多段（换行 / ；; /
  先…再…最后 等顺序连接词）时才生成「≤6 个工作步 + 1 个成文步」的计划；否则返回
  `Simple` 单步，直接走原单轮路径。简单问题零额外规划开销。
- **执行与持久化**（`execute_task`）：每步执行后立即持久化任务快照并落检查点；任一步失败/
  停止即记录边界并返回，已完成步骤的结果与证据只有在执行器真正返回后才写入（不伪造 Done）。
- **可确认边界恢复**（`prepare_resume`）：恢复前用最新检查点重新核验 **范围 Scope 与
  数据指纹 data_revision**；不匹配的 Done 步降级为 Todo 并清空证据，Doing/Failed 重置为
  Todo，并输出「已完成/需重做/待做」说明。跨会话结果按 conversation_id/turn 严格隔离。
- **GUI 接线**（`mosu-gui`）：`AgentConversationRequest` 新增 `resume`；`run_agent_streaming`
  在复杂目标时走多步任务分支（`GuiTaskExecutor` 将每步映射为一次只读 `engine.ask`），
  通过新增 `AgentStreamEvent::TaskProgress` 实时下发 done/doing/to-do；会话状态新增
  `agent_active_task`，切会话/重开按会话从存储重载；视图新增「任务进度」卡片。
  `finalize_agent_turn` 统一两条路径的终态快照/通知/摘要持久化。

## 关键文件

- `crates/mosu-ai/src/store.rs`、`lib.rs`：任务表与类型、`save_task/get_task/get_task_by_turn/list_tasks`。
- `crates/mosu-agent/src/task.rs`（新增）、`lib.rs`：规划、执行、检查点、恢复、交付；8 个单测含故障注入。
- `crates/mosu-gui/src/backend.rs`：任务分支、`GuiTaskExecutor`、`finalize_agent_turn`、`resume` 字段。
- `crates/mosu-gui/src/state.rs`、`views/agent_conversation.rs`：任务进度状态与卡片。
- `crates/mosu-agent/tests/real_task_e2e.rs`（新增，`#[ignore]`）：真实模型多步任务 + 故障恢复 E2E。

## 验证（全部通过）

- `cargo test -p mosu-ai -p mosu-agent -p mosu-gui`：
  - mosu-agent：lib 29、conversation_1b 4、conversation_2 8（**Module 1/2 未回退**）；
  - mosu-ai：lib 8、conversation_store 8（新增任务持久化/迁移 2 项）；
  - mosu-gui：28 通过、4 忽略（仅需真实素材者忽略）。
  - `real_task_e2e` 默认忽略。
- **故障注入单测**（真实 SQLite 持久化 + 模拟执行器）：失败/取消后恢复不重跑已完成步；
  范围变化使已完成证据作废；数据变化使统计结论失效；会话间任务隔离；完成步绝不伪造。

## 真实模型 E2E（去敏）

- 端点 `http://127.0.0.1:3008/v1`，模型 `sn-kimi-k3-1-pro`，协议 `open_ai_chat`；
  仅访问本地网关，配置来自 `/tmp/mosu-im-testhome/config.json`（合成索引 + 合成 ai.db）。
- 场景：多部分目标「先统计 project-a 数量，再统计 project-b 数量，最后总结规模差异」。
- 结果（已去敏，未打印密钥）：第一轮在第 1 步**注入失败** → 仅第 0 步真实完成（1/4，
  执行步 `[0,1]`）；从持久存储重载并恢复后，第二轮执行步 `[1,2,3]`（**未重跑第 0 步**），
  任务 `Completed`，交付非空（343 字），两会话各 20 条、结论一致，附证据 id。
  `cargo test -p mosu-agent --test real_task_e2e -- --ignored` → 1 passed（约 42s）。

## 真实限制

- 规划为本地启发式：未用顺序连接词表达的复杂目标可能作为单步直接执行（保守取向，避免强制规划）。
- GUI 任务卡片展示的是「当前/最近轮次」的任务，未提供跨轮次任务历史浏览页。
- 进程崩溃只丢失「正在执行的这一步」；显式重启恢复会把遗留 `Running` 任务原子转为
  `Interrupted`，`prepare_resume` 仅重置该 `Doing` 步并从检查点继续，已完成步不重跑。

## 返修（第二轮：修复进程中断后未转可恢复）

验收阻塞项：`kill -9` 后任务仍为 `Running`，`is_resumable()==false` 导致 GUI 走重建分支、
清空已完成边界并重跑 Done 步。返修内容：

- `crates/mosu-ai/src/store.rs`：`recover_interrupted()` 在同一事务内除恢复 Turn 外，
  将所有仍为 `Running` 的任务原子转为 `Interrupted`，**同步更新 `tasks.status` 列与
  `task_json`**；保留全部步骤与最后检查点（`Doing` 步留待 `prepare_resume` 重置）。
  该恢复仍只在显式启动流程（GUI `with_paths`）调用；普通 `AiStore::open` 不触发。
- `crates/mosu-gui/src/state.rs`：启动时把最近轮次的任务预加载进 `agent_active_task`，
  重启后任务卡片立即显示「中断，可重试继续」的已做/正在做/待做。
- 同一 `TaskStatus::from_str` 改为实现 `std::str::FromStr`，消除 `clippy::should_implement_trait`；
  `cargo fmt` 与两处 clippy 既有告警一并修复。

新增/加强的故障注入回归：

- `crates/mosu-agent/tests/crash_recovery.rs`（离线、合成）：真实 fork 子进程执行四步任务，
  第 0 步完成后在第 1 步进行中 `abort()`（等价 `kill -9`）；父进程显式恢复 + 模拟 GUI 重试，
  断言只执行剩余步骤 `[1,2]`、不重跑第 0 步、最终 `Completed` 且交付非空。
- `crates/mosu-ai/tests/conversation_store.rs`：新增「显式恢复把 Running 任务转 Interrupted
  并保留 Done/Doing/检查点」与「普通第二个连接不打断运行中任务」两项。
- `crates/mosu-gui/src/state.rs`：新增重开后 `agent_active_task` 为可恢复 `Interrupted` 的状态测试。

回归结果（本机，离线）：

- `cargo test --locked -p mosu-ai -p mosu-agent -p mosu-gui`：mosu-ai lib 8 + conversation_store 10；
  mosu-agent lib 29 + conversation_1b 4 + conversation_2 8 + crash_recovery 1（real_task_e2e 1 ignored）；
  mosu-gui lib 29 通过、4 ignored。
- `cargo fmt -p mosu-ai -p mosu-agent -p mosu-gui -- --check`：通过。
- `cargo clippy --locked -p mosu-ai -p mosu-agent -p mosu-gui --all-targets -- -D warnings`：通过。

已知限制（返修后）：真实模型 E2E 本轮未重跑，因本机网关 `127.0.0.1:3008` 当前不可达；
进程级中断恢复已由真实子进程 `abort` 回归覆盖，不等同于真实 GUI 桌面点击链路。
- 真实 E2E 仅覆盖一个合成场景，依赖本地网关可用；端到端质量仍受模型与合成索引数据影响。
