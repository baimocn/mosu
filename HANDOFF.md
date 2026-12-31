# 墨溯 Mosu 开发交接

> **2026-12-31 本机开发进度**　接续这轮工作请留在 `codex/mosu-workbench`，先看[工作台与模型验收记录](docs/verification/2026-12-31-ui-workbench.md)。当前界面使用 Tauri 2 与 React，先构建前端再构建桌面程序。本机已安装 `1aaf385`，包括历史会话底部定位、导出目录设置和自定义表情预览与重试。安装时保留了正在运行的旧窗口，完全退出再启动即可生效。下文保留 12 月 29 日的 alpha.7 发布交接，涉及 Iced、启动方式和安装版本的描述仅适用于当时。

更新于 2026-12-29 · [baimocn/mosu](https://github.com/baimocn/mosu) · `main` · `v2.0.0-alpha.7` 预发布版

**从 `main` 接手。** Mosu 主要供个人在 Linux 桌面使用。用户可以从微信或 QQ NT 的一条消息出发，限定对象与日期，连续追问、查看证据并回到原文。长期目标是让 IM 管家持续跟进任务，并由独立通道在授权范围内代为回复。个人微信实机测试已暂停。

首次接手先按第 2 节启动样例，再按第 3 节定位模块。排查漏消息看第 4 节，接续管家和个人微信看第 5、6 节。第 7 节给出下一轮候选任务，第 8 节列出验收与发包步骤。

## 1. 确认手里的版本

| 核对项 | 交接时的事实 |
| --- | --- |
| 源码 | 本机 `~/projects/04-微信聊天分析/mosu`。交接前工作区干净，本地与远端 `main`、标签 `v2.0.0-alpha.7` 都指向 [`b802671`](https://github.com/baimocn/mosu/commit/b802671a361ebf2b9541025671bdd36b376f6922)。[PR #4](https://github.com/baimocn/mosu/pull/4) 已合并。 |
| 构建 | [发布构建 50588536315](https://github.com/baimocn/mosu/actions/runs/50588536315) 使用 `ddb0688`，四项原生任务均通过。它与合并提交的 Git 文件树相同，所以包内 `BUILD-INFO.txt` 记载的是 `ddb0688`。[合并后 CI 50590535014](https://github.com/baimocn/mosu/actions/runs/50590535014) 也已通过。 |
| 发行 | [alpha.7 下载页](https://github.com/baimocn/mosu/releases/tag/v2.0.0-alpha.7) 有 Linux x64、Windows x64、macOS arm64 和 x64 四个包及各自的 SHA-256 文件。本机仓库的 `dist/` 中最新的包仍是 alpha.6。 |
| 本机安装 | Arch Linux 的 `~/.local/bin/mosu-gui` 与 `mosu-cli` 已装 alpha.7，两个文件的 SHA-256 均与 `~/.local/share/mosu/install-receipt.json` 一致。旧二进制和桌面入口备份在该收据的 `backup` 路径。 |
| 工作树 | `git worktree list` 中旧的 `im-agent-conversations` 和 `mosu-pr3-review` 标为 `prunable`，对应目录已不存在。使用主仓创建新分支，历史报告里的本地截图和临时脚本路径可能已失效。 |

[产品约束](PRODUCT.md)、[交互设计](DESIGN.md) 和 [桌面功能对照](docs/desktop-workbench.md) 说明当前产品。Python v1 在 `archive/python-v1` 分支。`CONTRIBUTING.md` 和 `docs/CLI.md` 仍以旧版 Python 为主，README 的包名示例也较早。当前构建以 [Cargo.toml](Cargo.toml)、[CI](.github/workflows/ci.yml) 和当前二进制的 `--help` 为准。旧交接可用 `git show b802671:HANDOFF.md` 查阅，其中的历史数据量和缺陷需要重新核实。

## 2. 第一次启动

Rust 2024 edition，CI 用 stable，本机记录为 rustc 和 cargo 1.100.1。GUI 直接依赖 Iced 0.14。工作区有 13 个业务 crate 和 1 个 `mosu-iced-compat` 兼容包。Linux 需要系统编译工具、pkg-config、ALSA、udev、X11、Wayland、xkbcommon、OpenGL 开发库及中文字体，Ubuntu 软件包见 CI 的 Linux 任务。

在仓库根目录执行以下 Bash 命令。临时目录只供这次预览，复用它即可检查重启后草稿是否还在。

```bash
git status --short --branch
git log -1 --oneline
cargo build --locked -p mosu-gui -p mosu-cli
./target/debug/mosu-cli --help
mosu_preview_dir=$(mktemp -d -t mosu-preview.XXXXXXXX) || exit 1
MOSU_HOME="$mosu_preview_dir" MOSU_DEMO=0 MOSU_GUI_START_TAB=browse ./target/debug/mosu-gui
```

打开一条样例会话，依次试「查找 → 回到原文 → 问管家」。检查管家草稿带着原平台和对象，尚无已发送轮次。关闭后用同一条启动命令重新打开。样例由 GUI 在内存生成，CLI 不会因此获得相同的样例索引。发送问题、检测模型和生成回复会访问配置的模型服务。

**区分样例、脱敏和遮挡。** 空目录启动会显示内置示例。已有索引读取失败时应报告错误。`MOSU_DEMO=1` 是显示脱敏和操作限制，不能用于隔离个人目录。`Ctrl/⌘+L` 只遮挡各窗口，无法加密磁盘文件。预览脚本会沿用已有的 `MOSU_HOME`，启动前留意它的值。

## 3. 改一个功能时从哪里读

下表的文件名相对于各 crate 的 `src/`。原始微信和 QQ NT 库只读，索引、会话、笔记与通道进度各自保存。禁止注入客户端、扫描进程内存或改写原始库。

| 需求 | 代码入口 | 关键约束 |
| --- | --- | --- |
| 接入与解析 | [mosu-model](crates/mosu-model/src/source.rs) 的 `ChatDataSource`、`MediaResolver`，`mosu-crypto`，[微信](crates/mosu-source-wechat/src/dataset.rs) 的 `msgparse.rs`、`media.rs`，[QQ NT](crates/mosu-source-qqnt/src/dataset.rs) 的 `protobuf.rs` | 保留平台、会话、发送方向、时间与消息 ID。附件元数据和本机可读文件分开判断。 |
| 索引与查询 | [mosu-index](crates/mosu-index/src/ingest.rs) 的 `schema.rs`、`ingest.rs`、`sandbox.rs`、`revision.rs` | 会话键为 `(source, session_id)`，消息唯一键为 `(source, id)`。同名联系人不能跨平台自动合并。查询有 FTS5 与 LIKE 两条路径。 |
| 聊天、检索与多窗口 | [GUI 启动](crates/mosu-gui/src/lib.rs) → `state.rs` 的 `MosuApp::boot/update/view` → `state/{browse,chat,search,media}.rs`、`services/`、`views/` | 启动快照最近 500 条只作预览。切会话按对象重新读，每页默认 200 条，向前翻页按时间和 ID 定位。保留 `state/request.rs` 的请求代次检查，防止慢响应覆盖新选择。 |
| 分析与导出 | [mosu-analytics](crates/mosu-analytics/src/lib.rs)、[GUI 导出](crates/mosu-gui/src/services/export.rs)、[CLI 分发](crates/mosu-cli/src/commands.rs) | GUI 同一快照分页，增量状态按归档、范围、格式和脱敏等条件区分。CLI `export` 默认最多 10,000 条，`--export-format json` 控制文件格式，`-f json` 控制命令回执。 |
| 日记、摘录、模板与提醒 | [state/library.rs](crates/mosu-gui/src/state/library.rs)、`views/library.rs`、`services/poster.rs` | 损坏的笔记要阻止覆盖。提醒只在应用运行时触发。模板能填入草稿，不执行脚本。 |
| 管家与模型 | [mosu-ai](crates/mosu-ai/src/lib.rs)、[mosu-agent](crates/mosu-agent/src/lib.rs)、`mosu-gui` 的 `state/agent.rs`、`backend.rs`、`views/agent_conversation.rs` | `mosu-ai` 提供四种协议和持久化，`mosu-agent` 负责上下文、工具、任务与证据。具体调用方支持的协议需分别核对。 |
| 分身、消息通道与 MCP | [mosu-bot](crates/mosu-bot/src/service.rs)、[mosu-channels](crates/mosu-channels/src/lib.rs)、[mosu-mcp](crates/mosu-mcp/src/server.rs) | 分身负责生成和风格检查。个人微信、iLink、OneBot 各有自己的入口。`mosu-cli mcp` 提供 stdio 只读工具服务。 |

## 4. 数据在哪里，如何排查漏消息

默认目录为 `~/.mosu`，可用 `MOSU_HOME` 切换。以下文件及来源缓存、导出物、含聊天内容的截图和日志全部留在本机。复现问题时用合成数据，公开报告只保留必要的统计和脱敏结果。

| 文件 | 用途与常见误区 |
| --- | --- |
| `config.json` | GUI 的 `backend::GuiConfig` 和 CLI 的 `config::MosuConfig` 分开加载，都有旧配置兼容逻辑。改字段时同步检查两边。不要把配置或令牌贴入工单。 |
| `index.db` | 微信与 QQ NT 的派生归档。GUI 默认先找 `index.db`，不存在时尝试旧的 `unified.db`。CLI 依次考虑 `--index` / `MOSU_INDEX`、配置的 `index_path`、默认路径。排查两端数据不同先对齐实际文件。 |
| `ai.db` 与 `runs/` | 前者存管家会话、草稿、轮次、摘要、执行事件、任务、记忆与审计。后者按运行 ID 存执行记录，证据抽屉需要它。迁移时保留两者。 |
| `notebook.json` 与 `notebook-sample.json` | 真实与样例笔记分开保存，包含摘录正文、日记、模板、提醒和偏好。明文存储，多进程编辑不会自动合并。 |
| `agent-wechat/` | 个人微信专用配置、令牌、游标、暂停和发送状态。与管家会话、iLink 和分身沙盒分开。 |

遇到「微信里有，Mosu 里没有」，先对已接入的索引做只读汇总。下列命令不输出聊天正文。`MAX(timestamp_ms)` 是该平台最新一条消息的时间，不能代替最后成功同步时间，也不能证明某个会话完整。

```bash
./target/debug/mosu-cli sql 'SELECT source, COUNT(*) AS n, MAX(timestamp_ms) AS newest_ms FROM unified_messages GROUP BY source'
```

1. 用 `messages --source wechat --session <会话ID> --limit 5` 检查目标会话，QQ NT 用 `--source qqnt`。核对毫秒时间戳、本地日期和发送方向，输出含原文，只在本机查看。界面刷新只重读已有索引，导入新消息要走数据中心同步或 CLI `index sync`。
2. `IndexStore::ingest_source` 从该平台最大消息时间开始增量写入，包含边界并按唯一键更新。较早的补录消息可能被跳过。CLI `--full` 从头读入并更新，不会清空旧行。
3. 需要比较新旧解析结果时，用已授权来源和新的 `--index` 路径，保留日用库。指定临时索引只改变索引位置，源适配器仍可能写本地缓存。GUI 的 `rebuild_index_async` 则创建临时库、校验、备份后替换，重建前要核对两种来源是否都选齐。不要删除日用索引来排查问题。

## 5. IM 管家连续对话

[四批交付记录](docs/verification/2026-12-18-im-agent-delivery.md) 描述了实现和独立验收。其中关于开发分支和未发布的文字只反映当时的状态。当前版本已包含 1A 持久化、1B 范围与取消、1C 多轮界面，以及长历史、检查点和证据回跳。

- **发起与停止**　从 `state.rs` 的 `prepare_new_agent_turn`、`prepare_agent_retry`、`launch_agent_request` 跟到 [backend.rs](crates/mosu-gui/src/backend.rs) 的 `stream_agent_ask`。事件必须对应会话、轮次和本次重试代次。切换会话或停止后，迟到的结果不能写到新会话。CLI `agent ask` 走单次运行路径，验收连续追问要走 GUI。
- **对象和前文**　[scope_update.rs](crates/mosu-agent/src/scope_update.rs) 处理用户对范围的修正。`context.rs` 和 `summary.rs` 在预算内组合历史，歧义对象需要澄清。[tools.rs](crates/mosu-agent/src/tools.rs) 由程序注入范围，模型不能通过工具参数改写平台、会话、日期，或调用任意 SQL 扩大范围。独立 SQL 查询走 `ReadOnlySqlSandbox`。
- **恢复与证据**　[store.rs](crates/mosu-ai/src/store.rs) 的 `recover_interrupted` 处理异常退出。[task.rs](crates/mosu-agent/src/task.rs) 的 `prepare_resume` 只复用范围和数据版本仍匹配的完成步骤。多步证据从各步骤真实 `run_id` 读回，见[证据回跳验收](docs/verification/2026-12-18-im-agent-4-kimi.md)。[数据版本](crates/mosu-index/src/revision.rs) 依据行数、行号边界和最大时间计算，仅更正文案可能不改变版本，改同步逻辑时要覆盖这种情况。

## 6. 个人微信通道

目标是在日常使用官方微信的同时，由后台分身按范围处理好友私聊和群内明确 @ 本人的文字。**尚未确认同一测试号能在两个客户端持续在线，也未验证真实私聊、群聊送达和长期后台运行。** 交接时本机默认通道配置不存在，用户级 `mosu-agent-wechat.service` 显示 `not-found / inactive`。保留日常微信登录，等待用户恢复实机测试。

- [CLI 入口](crates/mosu-cli/src/agent_wechat.rs) 连接独立的 Agent WeChat `wx` 服务，通过 [worker.rs](crates/mosu-channels/src/agent_wechat/worker.rs) 筛选入站事件、检查最新消息和人工接管、限流及记录回执。此处使用内置人设和独立短历史，不继承管家工具、聊天索引或沙盒画像。GUI 中审批后执行的 iLink、OneBot 动作另走 `execute_agent_action_async`。
- 恢复测试后按[个人微信操作说明](docs/agent-wechat.md)进行。先用隔离测试号执行 `observe`，同时人工确认官方端仍在线。若互踢就停止。`check` 只核对账号、会话、读取权限和模型配置。普通 `run` 默认预演，会将筛选后的文字传给配置的模型。
- 实发需要明确的测试对象与发送授权、可发送的令牌、`allow_send=true` 和 `--send`。验收要由接收端核对身份与次数，覆盖私聊一次、普通群聊零次、明确 @ 一次、人工介入、暂停恢复、关闭 GUI 后运行。结果未知先核对回执，避免重复发送。

## 7. 下一轮建议

以下是候选任务，尚未排期。按模块串行推进，每次先约定可观察的结果，实现后由独立验收者复现，记录版本、数据类型、失败样例和未覆盖项，再决定下一步。

| 顺序 | 交付内容 | 通过条件 |
| --- | --- | --- |
| 1 | **显示索引新鲜度**。从 `state/data_center.rs` 和 `mosu-index/src/ingest.rs` 开始，分平台记录同步结果 | 能区分最后成功同步、最新消息和本次失败。离线、空库、延迟补录和只同步一个平台时不会误报另一端已更新。 |
| 2 | **按会话整理附件**。先做清单与预览，再做复制。近期本机使用中出现过有文件名但无本地文件、课件被识别成文本、同名文件分布在多个月份的情况 | 平台、会话、时间、收发方向均可限定。区分已核对文件、待下载、链接和不确定项。同名异内容不误选，重复运行不覆盖原件。核对清单条数和复制结果。 |
| 3 | **管家接入附件清单**。仅在上一步稳定后，让管家复用同一查询 | 追问能沿用对象与日期，每项可回到原消息。变更对象后结果不串会话。整理到本机目录前先展示选择范围、缺失项和目标位置。 |

附件模块的切入点很具体。[parse_appmsg](crates/mosu-source-wechat/src/msgparse.rs) 对子类型 6 提取文件名、大小和摘要，部分其他类型会走文字摘要。[MediaStore](crates/mosu-source-wechat/src/media.rs) 当前按文件名查找单一路径。先用合成消息覆盖不同子类型、跨月重名、缺文件和本人发出的附件，再调整解析与匹配。附件处理不依赖微信后台实发。

其他已知缺口见[桌面功能对照](docs/desktop-workbench.md)，包括完整第三方 MCP 客户端管理、插件运行时、多个长期分身、语音合成和在线桌宠库。

## 8. 回归与发包

日常改动先做涉及模块的定向验收。下方是 Linux 发布前的复跑命令，需 Python 3、Xvfb、D-Bus、fcitx5 拼音、xdotool、xclip、ImageMagick 等，完整依赖以 [CI](.github/workflows/ci.yml) 为准。按默认 Cargo 输出目录编写。

```bash
cargo fmt -p mosu-gui -p mosu-iced-compat -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --release --locked -p mosu-gui -p mosu-cli
python3 packaging/linux/verify-agent-wechat.py target/release/mosu-cli
mosu_evidence_dir=$(mktemp -d -t mosu-evidence.XXXXXXXX) || exit 1
bash packaging/linux/verify-ime-x11.sh target/release/mosu-gui "$mosu_evidence_dir/ime"
bash packaging/linux/verify-workbench-x11.sh target/release/mosu-gui "$mosu_evidence_dir/workbench"
```

- [工作台验收记录与截图](docs/verification/2026-12-20-frontend-workbench.md) 覆盖 13 页、两套主题、两种尺寸，以及摘录、草稿、日记、遮挡和 Dock 持久化。报告中的版本号、测试计数和未发布状态属于合并前预览。个人微信脚本使用模拟服务。跳过项和未提供样本的条件测试不能算实机通过。
- [三端发行说明](docs/cross-platform-release.md) 列出各平台要求。Linux 的 X11 输入法结果不能推及原生 Wayland。Windows 和 macOS 已做软件渲染启动检查，中文输入法、媒体及不同 GPU 仍待人工验收。Windows 未签名，macOS 仅临时签名，未公证。
- 发布时同步更新 `Cargo.toml`、`Cargo.lock` 和 `CHANGELOG.md`。Linux 用 [package.sh](packaging/linux/package.sh)，Windows 和 macOS 用 [package-native.py](packaging/common/package-native.py)。CI 只上传构建产物。经授权发布时，核对合并提交与构建文件树、标签、四个包内版本及来源、四份校验文件和上传后的摘要。日用安装单独备份、替换并核对版本与哈希，回退应用时保留用户资料。
