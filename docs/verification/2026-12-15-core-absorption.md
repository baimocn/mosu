# Mosu 核心能力吸收验收记录（2026-12-15）

## 结论

本轮的“信息/聊天 → 分析 → AI”主链路已完成可编译、可测试、可启动的端到端实现。最终验证以本机 `~/.mosu/index.db` 和真实微信/QQ NT 数据为准，不以合成单测代替真机门禁。

## 真机数据底座

| 指标 | 实测 |
|---|---:|
| 微信消息 | 309,322 |
| QQ NT 消息 | 368,420 |
| 总计消息 | 677,742 |
| 微信会话 | 271 |
| QQ NT 会话 | 290 |
| 联系人数 | 14,214 |
| 用户可见 XML 泄露 | 0 |
| 空发送者名称 | 0 |

微信与 QQ NT 均已执行一次 `--full` 幂等重同步。微信 `VoiceInfo` 定位已写入 2,958 条语音消息的 `media_json`。

## 门禁结果

### 聊天分页

命令：

```bash
MOSU_REAL_INDEX_DB="$HOME/.mosu/index.db" \
  cargo test -p mosu-gui real_ -- --nocapture
```

- 随机 10 个微信会话：每个连续两页各 200 条，顺序正确、无重复、无跨页重叠。
- 随机 10 个 QQ NT 会话：每个连续两页各 200 条，顺序正确、无重复、无跨页重叠。

### 媒体与语音

- 微信随机 10 个不同会话的图片样本：`resolved=10/10`。
- 微信随机 10 条 SILK 语音：`decoded=10/10`，累计 PCM `2,478,720` bytes。
- QQ NT 随机 10 个含图片引用的会话：多次抽样为 `resolved=2/10 ~ 6/10`。剩余条目是客户端尚未下载到本地的远端图片引用，界面会显示明确的缺失状态，不会伪加载。
- iLink 图片上传协议已用本地 Mock CDN 验证：`getuploadurl → AES/PKCS7 加密上传 → x-encrypted-param → image_item` 全链路通过。
- OneBot 11 WebSocket 已用本地 Mock Server 验证 echo 关联、`send_private_msg` 和文本段发送。

### 分析

- 真实微信/QQ 大会话筛选分析通过：随机 QQ 会话读取 4,931 条文本/引用消息，确定性统计、Top 会话、关键词、情感和本人画像全部生成。
- 修复了 QQ 零时间戳消息污染跨度与 1970 月桶的问题；分析现在忽略 `timestamp_ms <= 0` 的异常时间值。
- 全局/单会话/单联系人、来源、日期、文本/媒体类型筛选和 AI 摘要按钮已接入分析窗口。

### AI

- OpenAI Chat、OpenAI Responses、Anthropic Messages、Gemini Native 四种协议的请求体和响应解析测试通过。
- 四种协议均使用本地 HTTP Mock Server 验证真实 endpoint 路径和响应解析。
- Agent 已接入真实文本增量事件、工具进度、数字审计进度、候选记忆和动作审批。
- AI Store 位于 `~/.mosu/ai.db`：记忆候选确认后才写长期记忆；动作审计仅记入 AI Store，不写 `unified_messages`。
- 回复建议支持自然/简短/正式/幽默/温暖/像我六种风格，只生成草稿，不自动发送。
- 克隆画像按用户选择的会话和日期范围处理双方文本，16,000 字符分批提炼后再合并。

## GUI 实测

已使用真实索引、`MOSU_DEMO=1` 结构保留脱敏后启动 release GUI，并保存以下截图：

- [主窗口/可恢复索引重建](screenshots/core-main-2026-12-15.png)
- [多窗口聊天与 AI 回复建议](screenshots/core-chat-2026-12-15.png)
- [分析筛选与真实 677,742 条统计](screenshots/core-analytics-2026-12-15.png)
- [Agent 流式区域、动作审批与左下角权限选择器](screenshots/core-agent-2026-12-15.png)

聊天窗口由 Iced daemon 独立打开；Agent 权限选择器固定在会话底部。动作默认“本会话允许”，首次向某个通道/目标/内容类型执行时仍需确认。

## 工程验证

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo build --release -p mosu-gui
```

以上命令均通过。

## 明确未完成/边界

- QQ NT 远端图片若未被 QQ 客户端下载到本地，当前不会自动联网下载；随机抽样中通常有 4~8 条属于这种情况。
- iLink 与 OneBot 的真实外发没有向任何真实联系人执行；协议链路使用本地 Mock，避免未经指定目标的外部副作用。
- 实时语音、STT/TTS、插件 SDK、手机遥控、AI 宠物、自动更新与激活不在本轮范围。
