## 独立验收结论（模块 1B）

我只读检查了 git log、全部未提交差异与新文件，不采信实现者报告，自行实际运行了测试/格式/Clippy，并额外用临时目录+合成数据跑了一个启动失败落盘的端到端用例（用完已删除，未改动产品代码、未提交）。

### 独立运行证据

| 命令 | 结果 |
|---|---|
| `cargo test --locked -p mosu-agent -p mosu-ai -p mosu-gui` | 46 passed，4 ignored（4 个为需 `MOSU_REAL_INDEX_DB`/本地素材的真实数据用例，按原条件忽略），0 failed |
| `cargo clippy --locked -p mosu-agent -p mosu-ai -p mosu-gui --all-targets -- -D warnings` | 通过（无告警） |
| `cargo fmt -p mosu-agent -p mosu-ai -p mosu-gui -- --check` | 通过（本模块文件均合格） |
| `git diff --check` | 干净 |
| `cargo check --locked -p mosu-cli -p mosu-channels` | 通过（`AskOptions` 新增 `scope` 字段未破坏其他调用方，均用 `..Default::default()`） |
| 临时合成 e2e（自建后删除）：`stream_agent_ask` 空端点→打开临时 `MOSU_HOME/ai.db` 断言 turn=Fail、`error` 含“请先配置”，重开仍一致 | 通过 |

### 逐项核对

- **`tests/conversation_1b.rs` 缺 `current_question`**：已补，`crates/mosu-agent/tests/conversation_1b.rs:148` 的 `ContextInput` 含 `current_question`；引擎测试通过。
- **请求预算 / 截断提示**：`crates/mosu-agent/src/context.rs` 的 `assemble_context` 以保守估算把系统约束、Scope、当前问题计入 `mandatory`，再扣输出/工具预留；按最近完整轮次选取并保持时序；截断提示与所选历史共享同一预算，必要时继续丢弃更早完整轮次，装不下则报错要求缩小范围；当前问题不入 history（只由引擎注入一次）。三个单测覆盖顺序、不拆轮、预算共享与超长报错，均通过。
- **写作模型 / Scope 保留 system 角色**：`engine.rs` 成文阶段用 `write_spec.model`，`write_messages = [system(成文约束)] + opts.history + user(write_prompt)`，history 中的 Scope 保持 `system` 角色，当前问题仅出现一次；`records_multi_turn_scope_in_collection_and_composition_requests` 断言模型名 `writer`、写请求含 `System` 且 `session_id=allowed`、问题只 1 次，通过。
- **范围强制**：`tools.rs` 的 `conversation_tool_definitions` 只保留 5 个结构化只读工具并删除 `source/session_id` 参数；`execute_conversation_tool` 拒绝 `sql/goals/session_id/source/start_at_ms/end_at_ms`，SQL、`db_health_check`、`delegate_tasks` 在会话 Scope 下不可达；SQL 侧 `append_scope_clauses` 强制 `source/session/timestamp>=start/timestamp<end`。`fixed_scope_rejects_sql_global_delegation_and_model_scope_overrides` 用同 ID 的微信/QQ、越界会话、终点=200（排除）验证跨来源/会话/日期均被排除，通过。
- **取消真实生效**：`complete_with_deltas` 用 `tokio::select!{biased}` 轮询 `CancellationHandle`，取消时真正 drop 取数/成文模型 future；`stop_cancels_the_actual_in_flight_model_future` 与 `stop_also_cancels_the_composition_model_future` 用 `MarkDropped` 断言 future 被 drop、状态为 `Cancelled`，通过。后端把 `CancellationHandle` 透传到 `AskOptions.cancellation`。
- **持久化一致性**：`backend.rs` 先建会话/Scope、读旧轮次（在 `create_turn` 之前，避免当前问题重复注入）、建当前轮；启动/建沙箱/装配上下文失败均落 `Fail`；流式 delta 落 `AssistantText`，终态落 `AssistantTextSnapshot(record.answer)` 后再 `Complete/Stop/Fail`；`state.rs:972` 仅在启动时 `recover_interrupted`，第二连接不打断活跃轮；事件 ID 为 `turn:generation:seq`，重试代次递增不冲突（`snapshots_terminal_text_and_retry_event_ids_remain_consistent_after_reopen` 通过）。我的临时 e2e 也验证了启动失败落库与重开一致。
- **记忆候选绑定真实对话、不自动批准**：`state.rs` 以 `update.conversation_id` 作为 `thread_id` 写候选（不再是硬编码 `agent-main`），仅 `ApproveMemory` 显式批准；1A 测试改为断言 `thread_id=="c"` 且 `!approved`，通过。

### 1A 回归（双连接与旧库迁移）

`cargo test -p mosu-ai` 全通过，重点用例：`second_connection_for_memory_refresh_does_not_interrupt_active_turn`（第二连接刷新记忆不把活跃轮改为中断，追加文本“刷新前刷新后”）、`legacy_memory_and_action_data_survive_versioned_migration`（旧 memories/action_audit 迁移保留）、`three_turns_two_conversations_reopen_and_idempotent_creation`、`explicit_startup_recovery_marks_active_turn_interrupted_and_preserves_saved_text` 均通过。

### 限制与后续工作（均非本阶段必须修复）

1. 未集成真实模型/真实桌面输入体验；语义追问效果需用户配置真实模型另验（本次未验证，不用 mock 截图代替）。
2. `cargo fmt --all --check` 在 `mosu-analytics/mosu-bot/mosu-channels/...` 等**未改动的历史文件**报格式差异（基线即存在，与本模块无关）；本模块三包格式检查通过。
3. GUI 尚未接日期范围条、会话切换、失败重试按钮；`agent_scope` 目前不带日期边界——属 1C 界面落点。
4. 成文阶段证据/工具结果的体积预算未单独约束（第二批次“工具结果预算”）；预算按 8192 保守窗，未读真实模型窗口。
5. 停止产生的 `Cancelled` 记录仍会生成一条待审核记忆候选（未自动批准，可后续按状态过滤）。

依据以上实测与代码核对，本模块 1B 满足需求，未发现必须修复缺陷。

PASS