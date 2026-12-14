# 墨溯 mosu (v2-rust) 工程交接文档（交接给 GPT 接手端到端后台与体验测试）

> **交接背景**：本项目已从原 Python v1（已归档至 `archive/python-v1` 分支）全量重构为 12 个 Crate 的纯 Rust + Iced 0.13 工作区并覆盖至 `main` 分支（当前 HEAD 见 `git log -1`）。
> **坦诚现状**：虽然编译、`clippy -D warnings` 和 94 个合成数据单元测试全部通过，但**接入本机 30.8 万条真实微信数据后的实际产品观感很差、存在多处严重数据格式与查询链路缺陷**，与参考标杆项目 [`CipherTalk-SafeFork`](https://github.com/baimocn/CipherTalk-SafeFork) 差距显著。
> 请接手方**优先以真实数据（而非合成单测）做端到端后台体验测试与系统性修缮**。

---

## 一、本机环境与真实数据现场

| 项 | 路径 / 状态 |
|---|---|
| **代码仓库** | `/home/baimo/projects/04-微信聊天分析/mosu`（分支 `main`，远端 `https://github.com/baimocn/mosu.git`） |
| **历史 Python 参照** | Git 分支 `origin/archive/python-v1`（保留旧版解析逻辑与 1373 个测试，遇到微信 XML/protobuf 细节可直接 `git show archive/python-v1:core/msgparse.py` 对照） |
| **参考成熟项目** | `https://github.com/baimocn/CipherTalk-SafeFork`（密语，Electron+React，可参照其数据清洗、引用/图片/语音气泡卡片、会话过滤、导出与配置体验） |
| **Rust 工具链** | `rustc 1.100.1` / `cargo 1.100.1` |
| **用户配置** | `~/.mosu/config.json`（旧版 camelCase 格式：`accounts[current].{dbPath, keyHex, imgKeyHex}` + `llm.{baseUrl, apiKey, model}`；注意 `keyHex` 在 Linux 微信 4.1.13+ 上实为 **32 字节 passphrase**，需走 PBKDF2-SHA512 × 256000） |
| **已同步的真实索引库** | `~/.mosu/index.db`（已由 `mosu-cli index sync` 同步完成：`unified_contacts` 3,053 / `unified_sessions` 276 / `unified_messages` 308,896 / `unified_moments` 56） |
| **微信真实库目录** | `/home/baimo/文档/xwechat_files/wxid_qscqqvaviqat22_e027`（已解密缓存位于该目录 `.mosu_cache/`，约 181MB） |
| **QQ NT 真实库文件** | `/home/baimo/.config/QQ/nt_qq_69fa750ea7fb2ad2e4d34a5d4a00818a/nt_db/nt_msg.db`（5.2MB，`SQLite header 3` + `QQ_NT DB` + `HMAC_SHA1` + `salt=98398cf3a4df439aa69eff7c4baf0665`；**尚未获取 16 字符口令，未做真机表结构验证**） |
| **备注（QQ 冲突已解）** | 本机原 `napcat-qq` Docker 容器与 `napcat-onebot-logger.service` 已停用并取消自启。**红线：严禁注入/干涉微信或 QQ 进程，保持纯磁盘只读。** |

---

## 二、已定位的 P0/P1 严重缺陷（来自 `~/.mosu/index.db` 真机采样）

以下全部为刚刚对 `~/.mosu/index.db` 实测查出的真实根因，请按优先级逐个击破：

### P0-1：GUI 聊天浏览页切会话几乎全是空的（只加载了全局前 500 条！）
- **根因位置**：`crates/mosu-gui/src/state.rs` `load_sessions_and_messages_from_db()`（约第 1478–1486 行）。
- **现象**：启动时只执行了无过滤的 `SearchQuery::new("")` + `limit = 500`，把全局最近 500 条消息塞进内存 `app.all_messages`；点击左侧任意会话（`Message::SelectSession`）只在内存过滤这 500 条，**从未按 `session_id` 查询数据库**。
- **后果**：一个活跃大群（218,598 条消息）直接占满最近 500 条，导致点开其他 275 个会话全部为空；且个人画像/情感分析也只算了这 500 条。
- **修复要求**：
  1. `SelectSession` / `LoadMoreMessages` 必须通过 `IndexStore` / `ReadOnlySqlSandbox` 按 `WHERE session_id = ? ORDER BY timestamp_ms DESC LIMIT ? OFFSET ?` 真实异步分页查询；
  2. 搜索命中点击后，必须能**跳转到对应会话并定位到该消息上下文**；
  3. 统计/画像聚合走 SQL 全库计算，绝不依赖 `all_messages` 截断子集。

### P0-2：8,298 条引用消息（type 49）直接泄露原始 XML 源码
- **实测数据**：`unified_messages` 中 `kind='quote', raw_type=49` 共 27,799 条，其中 **8,298 条**的 `content` 仍包含原始 XML，典型样本：
  - `...\n> 某人: <?xml version="1.0"?>\n<msg>\n\t<appmsg appid="" sdkver="0">\n\t\t<title>...`
  - `...\n> 某人: <?xml version="1.0"?><msg><img hdlength="..." ...`
- **根因位置**：`crates/mosu-source-wechat/src/msgparse.rs`。
- **原因**：解析 `<refermsg><content>` 时，未递归解析嵌套 XML（如引用图片、引用链接/小程序、引用另一条引用消息、引用表情），直接把原始 XML 拼进了正文。
- **修复要求**：
  1. 对 `<refermsg><content>`（以及 XML 实体反转义后的嵌套 `<msg>`）做**递归类型解析**（嵌套 `<appmsg>` 取 `<title>`、`<img>` 转 `[图片]`、`<emoji>` 转 `[表情]`、`<voicemsg>` 转 `[语音]`、剥离残留 XML 标签）；
  2. 参照旧版 `archive/python-v1:core/msgparse.py` 与 `CipherTalk-SafeFork` 的消息结构，最好将**引用正文**与**被引用内容（sender + preview）**在数据结构或展示层清晰分离，GUI 渲染成微信风格灰色引用块而不是裸 `\n> ` 纯文本。

### P0-3：会话列表被 75 个 0 消息系统壳 / 公众号霸屏，观感杂乱
- **实测数据**：276 个 `unified_sessions` 中有 **75 个 `message_count = 0`**；排在顶部的全是 `brandsessionholder`（`title == id`）、`brandservicesessionholder`、`gh_*` 公众号壳。
- **根因位置**：`crates/mosu-source-wechat/src/dataset.rs` + `crates/mosu-gui/src/state.rs` / `views/browse.rs`。
- **修复要求**：
  1. 过滤或折叠系统占位会话（`brandsessionholder`、`brandservicesessionholder`、`notifymessage`、`fmessage`、`filehelper` 单独友好命名等）；
  2. 会话列表默认过滤 `message_count > 0`（提供「显示空会话/公众号」筛选开关），并优先展示真实好友与群聊；
  3. 对 `last_message_preview` 同步做与消息正文一致的清洗（禁止预览出现 XML/原始 `wxid_:` 前缀）。

### P0-4：11,378 条消息 `sender_name` 缺失或裸露 `wxid_`
- **实测数据**：`unified_messages` 中有 11,378 条 `sender_name = ''` 或 `sender_name = sender_id`（`wxid_...`）。
- **修复要求**：
  1. 在 `WeChatDataSource` 中补齐联系人优先级映射：`remark > nick_name > alias > 群成员昵称 > id`；
  2. 检查 `message_*.db` 中 `Name2Id` 与群聊 `wxid:\n` 前缀解析、以及 `contact.db` 的 `chatroom` / 群成员映射逻辑，修复未命中联系人名字的记录。

### P0-5：未覆盖的微信消息 `raw_type` 与多媒体真实渲染缺失
- **实测未覆盖类型**：
  - `raw_type = 50`（422 条，音视频通话）→ 当前 `unknown`
  - `raw_type = 48`（78 条，位置分享）→ 当前 `unknown`
  - `raw_type = 42`（27 条，个人名片）→ 当前 `unknown`
  - `raw_type = 11000`（35 条，空内容）→ 当前 `unknown`
  - 链接/公众号文章/小程序/红包/转账（type 49 子类型）需补全友好卡片摘要。
- **多媒体缺失**：
  - 20,184 条图片、15,922 条表情、2,947 条语音、955 条视频目前在 GUI 只渲染文字 `[图片]`/`[表情]`。
  - **修复要求**：在 `mosu-gui` 启用 `iced` `image` feature，按需异步调用 `WeChatDataSource::resolve_media()` 解密图片（V0/V2）和表情缓存为内存字节，用 `iced::widget::image::Handle::from_bytes(...)` 在气泡内显示缩略图 + 点击大图灯箱；语音/文件展示卡片并支持打开所在位置。

### P1-1：LLM 联网接入（dsh 风格）与多协议真实端到端验证
- **现状**：`mosu-agent/src/models.rs` 已实现 `ApiProtocol`（`OpenAiChat` / `OpenAiResponses` / `AnthropicMessages` / `GeminiNative`）与 `detect_models_from_endpoint()`，但：
  1. `OpenAiAgentLlm` 和 `mosu-bot::OpenAiCompatClient` 目前**仅实现了 OpenAI Chat Completions 协议**，尚未真正按所选 `ApiProtocol` 分发 `OpenAI Responses` / `Anthropic Messages` / `Gemini Native` 请求！
  2. 需要用 `~/.mosu/config.json` 中用户已配的真实端点（注意不要把密钥打印或提交进仓库）做端到端实测：自动检测模型 → 选择模型 → IM 管家真实查 `~/.mosu/index.db`（验证只读 SQL 沙箱与防编造数字审计）→ 数字分身真实回复与 AI 腔校验。

### P1-2：QQ NT 真机表结构与接入闭环
- **现状**：`mosu-source-qqnt` 已打通 1024B 头识别 + `HMAC_SHA1` 解密算法（合成库测试通过），本机已定位到 `/home/baimo/.config/QQ/nt_qq_69fa750ea7fb2ad2e4d34a5d4a00818a/nt_db/nt_msg.db`。
- **待办**：向用户获取 16 字符 QQ NT 口令后，用 `mosu-cli qq verify` / `unlock` 解开真机 `nt_msg.db`，**实测核对真实表名、列名、时间戳单位、群/私聊发送者字段与 Protobuf 元素结构**，修准 `crates/mosu-source-qqnt/src/dataset.rs` 与 `protobuf.rs`，同步入 `~/.mosu/index.db` 完成跨平台（微信 + QQ）联合浏览与检索。

### P1-3：GUI 信息架构与视觉体验重构（对标 CipherTalk）
- **当前问题**：
  - 侧边栏平铺 11 个按钮过于拥挤，视觉与信息密度失衡；
  - 聊天气泡缺乏头像占位、日期分隔条、引用卡片、图片缩略图、文件卡片、右键/按钮复制文本；
  - 首页/数据接入/设置之间配置状态同步与报错反馈不够直观。
- **架构预留**：视觉 Token 已抽离在 `crates/mosu-gui/src/theme.rs`，后续视觉精修（或交由 Opus 5.5 做美术）可直接围绕 `theme.rs` 与 `views/` 改造。

---

## 三、关键架构红线（接手必须遵守）

1. **双 AI 角色严格解耦**：
   - **`mosu-agent`（IM 管家 Agent）**：查库 + 深度分析 + 受控只读运维。**写权限硬件级封死**（`ReadOnlySqlSandbox` SQLite Authorizer 拦截一切写/DDL/ATTACH/PRAGMA），**读权限全放开**。
   - **`mosu-bot`（数字分身 Bot）**：只读个人语料 RAG + AI 腔硬校验 + 微信 iLink 自动回复，**不碰原始聊天数据库**。
2. **零进程干涉**：微信与 QQ NT 均只读磁盘文件，禁止 DLL 注入/Hook/改写原始库。
3. **三端同步**：所有改动保持 Linux / Windows / macOS 可编译（注意 Iced 中文字体加载 `theme.rs::load_system_cjk_font_bytes` 已做三端适配，勿破坏）。
4. **验证纪律**：修改解析器后必须**删掉重建 `~/.mosu/index.db` 并用真实 30.8 万条数据跑端到端后台统计检验**（XML 泄露条数 = 0、空 `sender_name` 占比大幅下降、任意会话翻页有数据、FTS5 检索毫秒级、只读 SQL 沙箱拦截写操作）。

---

## 四、建议接手执行顺序（GPT 行动清单）

1. **Step 1 — 数据清洗大修（后端优先）**：
   - 对比 `git show archive/python-v1:core/msgparse.py` 修复 `crates/mosu-source-wechat/src/msgparse.rs`（递归解 `<refermsg>` XML、补全 type 50/48/42/11000/49 子类型）与 `dataset.rs`（联系人/群名解析、系统壳会话标记）。
   - 重新运行 `cargo run --release -p mosu-cli -- index sync --source wechat --full ...` 全量重建 `~/.mosu/index.db`，用 SQL 断言验收：**引用 XML 泄露 = 0**、会话排序合理、消息字段完整。
2. **Step 2 — 端到端后台体验测试（CLI + SQL + MCP + LLM）**：
   - 用真实 `~/.mosu/index.db` 跑通 `mosu-cli sessions / messages / search / sql / stats / profile / export / mcp`，验证导出 HTML 在浏览器打开的效果；
   - 补齐 `ApiProtocol` 4 种协议在 `mosu-agent` 与 `mosu-bot` 中的真实 HTTP 调度，用真实端点实测「自动检测模型 → 问答 → 审计报告」。
3. **Step 3 — 修复 GUI 真机加载与核心交互**：
   - 彻底重构 `mosu-gui` 的会话消息按需分页加载（干掉 500 条内存截断 Bug）；
   - 在气泡中接入真实引用块渲染、图片 V0/V2 + 表情内存解码缩略图（`iced` `image` feature）与文本复制；
   - 收敛侧边栏导航分组，对齐 `CipherTalk` 的成熟消费级观感。
4. **Step 4 — QQ NT 真机闭环**：
   - 拿到用户 QQ NT 口令后解开本机 `nt_msg.db`，实测校对表结构与 Protobuf 解析，打通双源合一视图。
