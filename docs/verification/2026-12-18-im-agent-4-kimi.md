## 模块 4 定向独立验收：通过

- **多步任务修复有效**：通过 `tasks.steps[].run_id` 加载真实运行记录，不再读取虚构的 `task-<turn_id>`。
- **前序证据完整**：隔离桌面展开后显示 4 个工具阶段及全部 4 项证据：`ev_088510ea`、`ev_0ee82250`、`ev_f8c12381`、`ev_d3eff097`。
- **原文跳转正确**：从 `project-a-19` 合成引用进入浏览页，目标原文及其上下文可见。
- **普通单 run 无回归**：抽屉正常展开，证据与工具阶段正常显示。

验证结果：

- `cargo test --locked -p mosu-gui`：**31 passed，4 ignored**
- 多步证据、单 run 证据两条定向测试：通过
- `cargo clippy --locked -p mosu-gui --all-targets -- -D warnings`：通过
- `cargo fmt -p mosu-gui -- --check`：通过
- `git diff --check`：通过

证据目录：`/home/baimo/.codex/worktrees/im-agent-conversations/acceptance/module4/kimi-final/`

关键截图：
- `window-03-task-evidence-click.png`
- `window-05-single-evidence-open.png`
- `window-06-quotes-open.png`
- `window-08-original-message-jump.png`

未提交、未改生产代码，仅格式化了已有临时 `examples`；未读取真实聊天或凭据，未请求模型，未操作用户实例。本轮未重复整套网关、输入法和任务恢复检查。

PASS