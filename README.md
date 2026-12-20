# 墨溯 mosu (v2-rust)

> 纯 Rust 全栈跨平台微信 & QQ NT 聊天数据解密、索引、分析与原生桌面工作台（零 DLL、零进程干涉、零 WebView/Node/Python 运行时）。

*(历史 Python v1 代码已完整归档至 [`archive/python-v1`](https://github.com/baimocn/mosu/tree/archive/python-v1) 分支。)*

---

[三端发行与验证范围](docs/cross-platform-release.md)记录 Windows、macOS 与 Linux 的安装方式和限制。

## 核心特性

- **双源只读解密（微信 + QQ NT）**
  - **微信 PC / Linux**：自研参数化 SQLCipher 4 引擎（`rayon` 多核并行解密），支持 64 位 raw key 与 4.1.13+ passphrase；支持 V0/V2 图片、三级 seed 自定义表情、zstd/protobuf/XML 全消息类型与朋友圈。
  - **QQ NT**：零进程干涉纯磁盘只读，剥离 1024 字节私有头并按 `4096/48 · PBKDF2-SHA512×4000 · HMAC-SHA1` 逐页校验解密，支持 WAL 合并、`profile_info.db`/`group_info.db` 群资料、真实 `c2c/group_msg_table`、图片/表情本地索引与统一入库。主库 16 字符口令需通过 `--key` / `qqnt_key` / `MOSU_QQNT_KEY` 提供，应用自身不读取进程内存。
- **跨平台 FTS5 全文检索 & 只读 SQL 沙箱**
  - 统一将微信与 QQ NT 同步至本地 `~/.mosu/index.db`（SQLite FTS5 `trigram` 倒排索引），20 万+ 消息毫秒级检索。
  - 硬件级只读 SQL 沙箱（`SQLITE_OPEN_READ_ONLY` + `query_only` + SQLite Authorizer 拦截一切写入/DDL/ATTACH/PRAGMA）。
- **双 AI 引擎清晰解耦**
  - **IM 管家 Agent (`mosu-agent`)**：全放开只读 SQL 沙箱 + 高层分析工具、多代理分支树泳道与三层子树结算、分池数字审计、五环节契约与 9 大家族模型目录（支持 dsh 风格 `Base URL` + `API Key` + 4 协议自动检测模型）。
  - **数字分身 Bot (`mosu-bot`)**：个人发言语料 BM25 RAG + 多风格 Persona + AI 腔硬校验与自动反馈重写，对接微信 iLink 通道。
- **[个人微信后台回复](docs/agent-wechat.md)**（开发分支，需单独配置 Agent WeChat）支持指定好友和群聊 @ 本人的文字消息、只读在线观察、预演与暂停。默认关闭实发，桌面同号共存仍需实测。
- **纯 Rust 三端原生桌面端 (`mosu-gui`)**
  - [桌面使用说明与功能对照](docs/desktop-workbench.md)涵盖 Iced 0.14 原生桌面的 13 个页面。可从聊天直接检索、限定管家会话或转到导出，按日回顾和摘录原文。浅色与深色主题、左侧导航与底部 Dock 可切换。
  - 聊天、朋友圈、分析、管家、分身、媒体与提醒支持独立窗口。Ctrl+K 切换页面，Ctrl+F 全局检索，Ctrl+L 临时遮住所有窗口。原始消息库只读，日记等个人记录另存于本机。

---

## 工程结构（12 个单向依赖 Crate）

```text
crates/
├── mosu-crypto         # 参数化 SQLCipher 4 (WeChat / QQ NT) 多核并行解密
├── mosu-model          # 统一领域模型 & ChatDataSource / MediaResolver Trait
├── mosu-source-wechat  # 微信只读数据源、图片/表情解密、朋友圈
├── mosu-source-qqnt    # QQ NT 只读数据源（1024B 头识别、verify/unlock、Protobuf）
├── mosu-index          # FTS5 增量索引 & SQLite Authorizer 只读 SQL 沙箱
├── mosu-analytics      # 离线中文情感、统计、画像蒸馏、引文核验、多格式导出
├── mosu-agent          # IM 管家 Agent（分支树、数字审计、契约、9 家族模型检测）
├── mosu-bot            # 数字分身 Bot（语料 RAG、AI 腔硬校验、自动重写）
├── mosu-channels       # 个人微信、iLink Bot 通道和本地 Dispatch 派活流
├── mosu-mcp            # 标准 MCP stdio JSON-RPC 2.0 Server
├── mosu-cli            # 全功能命令行工具 (clap)
└── mosu-gui            # 纯 Rust 原生桌面应用 (Iced 0.14)
```

---

## 快速上手

### Linux 预编译包

从 [GitHub Releases](https://github.com/baimocn/mosu/releases) 下载最新
`mosu-<版本>-linux-x86_64.tar.gz` 与对应 `.sha256`，校验后解压即可运行：

```bash
sha256sum -c mosu-v2.0.0-alpha.6-linux-x86_64.tar.gz.sha256
tar -xzf mosu-v2.0.0-alpha.6-linux-x86_64.tar.gz
# 可选：安装到 ~/.local/bin 并创建桌面入口
./mosu-v2.0.0-alpha.6-linux-x86_64/install.sh
mosu-gui
```

包内同时提供 `mosu-cli`。也可以从源码构建：

```bash
# 运行全部单元测试与静态检查
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# 启动纯 Rust 原生桌面端
cargo run --release -p mosu-gui

# 命令行同步微信 / QQ NT 到统一索引
cargo run --release -p mosu-cli -- index sync --source wechat --wechat-dir "<微信目录>" --wechat-key "<密钥>"
cargo run --release -p mosu-cli -- qq locate
cargo run --release -p mosu-cli -- sql "SELECT source, COUNT(*) FROM unified_messages GROUP BY source"
```

详见架构设计文档：[docs/v2-rust-architecture.md](docs/v2-rust-architecture.md)。
