## 模块 3 独立验收结论

上轮阻塞缺陷已修复，相关离线、真实模型及实际桌面故障恢复均通过。

### 定向复验结果

- **进程中断恢复**
  - 真实 GUI 在第 0 步完成、第 1 步执行中被 `kill -9`。
  - 重启后 Turn 和 Task 均转为 `Interrupted`，保留 Done/Doing 步骤及检查点。
  - 点击“重试本轮”后，仅执行剩余三步；首步 `run_id` 保持原值，未重新执行。
  - 最终四步全部 Done，交付结果正确，运行 JSON 共 4 个而非重跑后的 5 个。
  - 证据：`/home/baimo/.codex/worktrees/im-agent-conversations/acceptance/module3/desktop-resume.out`
  - 截图：`/home/baimo/.codex/worktrees/im-agent-conversations/acceptance/module3/desktop/crash-before.png`、`crash-restarted.png`、`crash-resumed-final.png`

- **离线测试**
  - `cargo test --locked -p mosu-ai -p mosu-agent -p mosu-gui` 全部通过。
  - 包括真实子进程 `abort()` 后恢复，只执行 `[1,2]`、不重跑第 0 步。
  - mosu-agent：29 + 4 + 8 + 1 通过，真实模型测试默认忽略。
  - mosu-ai：8 + 10 通过。
  - mosu-gui：29 通过、4 个真实素材测试忽略。
  - 日志：`/home/baimo/.codex/worktrees/im-agent-conversations/acceptance/module3/tests.log`

- **真实模型**
  - 端点：`http://127.0.0.1:3008/v1`
  - 模型：`sn-kimi-k3-1-pro`
  - 合成索引故障注入后执行 `[0,1]`；恢复执行 `[1,2,3]`，未重跑第 0 步。
  - 正确交付两个合成会话各 20 条消息。
  - 日志：`/home/baimo/.codex/worktrees/im-agent-conversations/acceptance/module3/real-task-e2e.log`

- **工程检查**
  - 包级 `cargo fmt -- --check`：通过。
  - 三包 `cargo clippy --all-targets -- -D warnings`：通过。
  - 日志：`/home/baimo/.codex/worktrees/im-agent-conversations/acceptance/module3/fmt.log`、`clippy.log`

已独立检查新增任务执行、持久化及故障回归文件。验收者未修改生产源码、未提交或外发，未读取真实聊天或用户原有配置。

限制：实际桌面验证使用隔离 **X11**；原生 Wayland 未测试，未以 X11 结果代替。

PASS