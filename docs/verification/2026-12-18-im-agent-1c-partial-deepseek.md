> 历史中断现场记录，已被本目录 2026-12-18-im-agent-1c-deepseek.md 的复验结果替代。

已完成只读验收检查。下面是核对结果。**未修改任何生产源码，未 git 提交**。检查仅用 `cargo check`（构建产物写入本工作树 `target/`），未运行应用、未读取任何真实聊天/配置/凭据。

## 一、验收基线与差异范围

- 工作树：`/home/baimo/.codex/worktrees/im-agent-conversations/mosu`，分支 `codex/im-agent-conversations`，HEAD = `b649416`（1A `7f984bb`、1B `b649416` 均已提交）。
- 上一提交以来的差异**仅 1 个文件**：`crates/mosu-gui/src/state.rs`（+450 / −103，未提交）。
- **无** `views/`、`backend.rs`、`mosu-ai`、测试文件的改动；无新增 1C 测试；`state.rs` 内无任何 `#[test]`。

## 二、实际执行的检查

`cargo check --locked -p mosu-gui` → **失败，20 errors，exit 101**（其余依赖 crate 已先行编译通过，故问题全部集中在 1C 新增代码）：

- 未定义自由函数（5 类）：`ai_db_path_for_runs`、`source_filter_for_scope`、`scope_date`、`parse_scope_date`、`nonempty`。
- 仓储 API 错位：`create_conversation(title, scope)` vs 现有 `create_conversation(id, title)`；`create_turn(conv, text, scope)` vs 现有 `create_turn(conv, turn_id, text)`；`retry_turn` 少传 `previous_generation` 且期望 `(generation,_)` 实为 `Turn`；`set_title` 方法不存在；`set_scope` 传值而需 `&Scope`。
- 后端签名错位：`stream_agent_ask` 现为 10 参，1C 传 11 参（多 `ai_db_path`）。
- 附带告警：`AtomicU64/Ordering`、`Days/NaiveDate` 未使用；`parse_scope_date` 缺失导致 `start_at_ms.zip(...)` 推断为 `!`。

结论：**当前工作树不可编译**，因此 1C 的桌面体验（三轮追问、切换、停止、重试、重启）无法运行验证。

## 三、对照 1C 任务书逐项核对

| 1C 交付项 | 现状 | 判定 |
|---|---|---|
| 左侧“一个管家会话一条导航” | `views/agent.rs` 未改，仍按 `run_summaries` 渲染“一次运行一条历史”；`agent_conversations`/`NewAgentConversation`/`SelectAgentConversation`/`ToggleAgentLegacyRuns` 在 `state.rs` 外**零引用** | 缺失 |
| 主区连续消息流 | 视图仍是单 `agent_question` 气泡 + 单 `agent_answer` 文本；`agent_turns` 未被渲染 | 缺失 |
| 草稿 / 中文输入（`text_editor`） | state 有 `agent_draft_content`、`AgentDraftEdited`、`persist_agent_draft` 骨架；视图仍用 `text_input` + `AgentQuestionChanged`，`AgentDraftEdited` 无产生方 | 部分(未接线) |
| 范围条（查看/改/清） | state 有 `apply_agent_scope` 及各 `AgentScope*` 消息、字段；视图无入口 | 部分(未接线) |
| 单轮状态（生成/停止/失败/重试） | state 有 `RetryAgentTurn`、每轮状态写 `agent_turns`；视图无按钮/状态渲染 | 部分(未接线) |
| 旧运行独立兼容入口 | state 有 `agent_legacy_runs_open`/`agent_legacy_record`/`CloseAgentLegacyRun`；视图未接线 | 部分(未接线) |
| 跨会话切换 / 晚到事件归属 | `agent_executions: conversation→(turn,gen,cancel)` + `select_agent_conversation` + 事件归属骨架（方向正确），但不可编译 | 骨架,未通过 |
| 重启继续 / 中断恢复 | 启动调用 `recover_interrupted`、加载会话与 turns、恢复中断提示 | state 骨架已写 |

## 四、确定缺陷

1. **不编译（阻塞级）**：见上，20 errors。
2. **视图完全未接线**：所有新增 `Message`/字段在 `state.rs` 外无任何引用；新功能在 UI 上不可达（没有任何视图会产生 `NewAgentConversation/SelectAgentConversation/ApplyAgentScope/RetryAgentTurn/*Legacy*`）。
3. **仓储/后端契约与实现错位**：1C 假定了一套“`create_conversation(title,scope)` / `create_turn(conv,text,scope)` / `retry_turn(conv,turn)→(gen,_)` / `set_title`”的 API，与已提交的 1A/1B `AiStore` 实际签名不一致。需二选一：让 GUI 适配现有 API，或新增对应仓储方法。
4. **`ai.db` 路径“分裂”**：GUI 用 `ai_db_path_for_runs(runs_dir)`，而 1B `backend::run_agent_streaming` 仍 `AiStore::open(mosu_home()/ai.db)`。生产默认路径或重合，但用**临时目录/自定义 `runs_dir`** 时 GUI 与后台读写不同库 → 轮次状态无法回写/刷新，直接破坏“仅用临时目录+合成数据”的可测性。1C 传 `ai_db_path` 正是为修复此点，但后端未接收该参数。
5. **旧运行查看回归**：`apply_run_record` 删除了 `self.agent_question = rec.question;`（HEAD 存在），而新 `agent_legacy_record` 视图未接线 → 加载旧运行后问题文本不再显示。
6. **后台会话完成的分支早退**：非当前会话仅移除 execution、直接 return，不刷新 `run_summaries`/不写记忆/不应用 RunRecord（次要，但会漏更新列表与记忆）。
7. **范围日期校验与文案不一致**：`start >= end` 报错，但提示“开始必须早于或等于结束”；同一天是否可通过依赖 `parse_scope_date` 的 inclusive-end 实现（待补齐后确认）。
8. 启动设置的 `agent_scope.time_zone` 未回写持久化（次要）。

> 说明：这些属性判定基于可编译前阅读；因当前不编译，运行期行为未实测。

## 五、接续实现最小步骤（有序、最小面）

1. **补齐/内联缺失助手函数**：`ai_db_path_for_runs`（建议 `runs_dir.parent()/ai.db`）、`source_filter_for_scope`、`scope_date`、`parse_scope_date(inclusive_end)`、`nonempty`；清理未使用 import。
2. **对齐仓储 API**（优先“GUI 适配现有 API”，改动面最小）：
   - 新建会话：GUI 生成 `conversation_id` 调 `create_conversation(id, "新会话")`，再 `set_scope(&self, &scope)`；
   - 新轮次：GUI 生成 `turn_id` 调 `create_turn(conv, &turn_id, &question)`；保证该 `turn_id` 与后端 `create_turn` 幂等同一行；
   - 重试：`retry_turn(conv, turn_id, turn.generation)` 取回 `Turn`（`generation`/`user_text`），不再当元组；
   - 标题：为 `AiStore` 补一个 `set_title(conv_id, title)` 小方法（或首问后暂不自动改名）。
3. **修 backend 契约（消除缺陷 4）**：`stream_agent_ask`/`run_agent_streaming` 增加 `ai_db_path: PathBuf` 参数，替换内部 `mosu_home().join("ai.db")`，与 GUI 使用同一库。
4. **视图/布局接线**（`views/agent.rs` + `layout`）：会话栏（新建/切换/标题/选中，旧运行独立入口）、按 `agent_turns` 渲染用户/助手消息与每轮状态+重试、输入改 `text_editor`（按会话草稿、`AgentDraftEdited`、IME/换行/粘贴）、范围条（查看/改/清 + `ApplyAgentScope`/`Clear*`）、720×520 抽屉；恢复旧运行问题展示（或改由 `agent_legacy_record` 面板承担）。
5. **修逻辑缺陷 6/7**，并核对停止语义（`StopAgent` 取消实际后台执行）。
6. **补验证**：GUI/state 三轮追问请求契约（假 LLM）、跨会话晚到事件、停止、失败重试、重启恢复；桌面体验按总计划第 7 节（含中文输入、窄窗、退出重开）。现有 1B 测试不受本次 `state.rs` 改动影响，按要求未重跑 1B 验收。

**验收结论：1C 未通过，不予签 PASS。** 目前仅存在一个不可编译、未接线的 state 层骨架；缺失视图层、API 对齐、路径一致性与全部 1C 测试。