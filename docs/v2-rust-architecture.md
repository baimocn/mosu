# 墨溯 v2-rust 架构设计规范

> 本文档为 `mosu`（墨溯）从 Python + Web GUI 向 **全栈 Rust + 纯 Rust 原生桌面应用（Iced）+ 多源 IM（微信 + QQ NT）+ 统一全只读 AI 引擎** 重构的架构基准。

## 1. 核心设计原则

1. **三端同步**：Linux / Windows / macOS 同一套 Rust 代码与 Iced GUI，无 WebView / Node / Python 运行时依赖。
2. **多源统一抽象**：通过 `ChatDataSource` Trait 解耦底层平台差异，微信（PC 4.x / Linux passphrase）与 QQ NT 共享同一套索引、统计、画像、导出、AI 引擎与桌面界面。
3. **双 AI 角色清晰解耦（IM 管家 Agent vs 数字分身 Bot）**：
   - **`mosu-agent`（IM 管家 Agent）**：负责查库、深度分析与受控运维。**权限红线**：绝对禁止写原始聊天数据库（SQLite Authorizer 底层拦截一切写操作），**读权限全放开**（跨微信/QQ 统一只读 SQL 沙箱 + 全文检索 + 原文/媒体/朋友圈/联系人全量读取），完整保留多代理分支树、子树结算、数字审计、五环节契约与交叉核验。
   - **`mosu-bot`（数字分身 Bot）**：负责模仿本人语气说话（个人发言语料 RAG + 风格画像 + AI 腔硬校验 + 自动反馈重写）以及微信通道自动回复，与 `mosu-agent` 保持清晰边界、互不干扰。
4. **美术与逻辑解耦**：`mosu-gui` 独立抽离 `theme` Token 层（配色、字号、间距、圆角、阴影、组件样式），方便后续由专门的美术/设计阶段精修而不触碰业务逻辑。
5. **向后兼容与黄金对拍**：兼容 `~/.mosu/config.json` 与 `~/.mosu/runs/` 历史数据格式；迁移期保留原 Python 代码与 1373 个测试作为黄金对拍基准，验收完成后清理。

---

## 2. Cargo Workspace 分层结构

依赖严格单向流动，禁止反向或循环依赖：

```text
mosu (branch: v2-rust)
├── Cargo.toml
├── crates/
│   ├── mosu-crypto/        # SQLCipher 4 (WeChat) + QQ NT 参数化解密、V0/V2 图片、表情 seed 派生
│   ├── mosu-model/         # 统一领域模型、Trait (ChatDataSource / MediaResolver)、配置与错误契约
│   ├── mosu-source-wechat/ # 微信多库合并、zstd/protobuf/XML 解析、朋友圈、密钥/passphrase 校验
│   ├── mosu-source-qqnt/   # QQ NT 1024B 头剥离、nt_msg.db/profile 表结构、QQ protobuf、媒体映射
│   ├── mosu-index/         # 本地增量全文检索索引 (SQLite FTS5 / Tantivy) 与只读统一 SQL 视图
│   ├── mosu-analytics/     # 统计、离线情感、分词、画像蒸馏、AI 人格引文核验、HTML/JSON/CSV/TXT 导出
│   ├── mosu-agent/         # IM 管家 Agent：全只读 SQL 沙箱 + 工具集 + 多代理分支树 + 数字审计 + 受控运维
│   ├── mosu-bot/           # 数字分身 Bot：个人语料 RAG + 风格画像 + AI 腔硬校验 + 自动反馈重写
│   ├── mosu-channels/      # 微信 iLink Bot 长轮询通道 (接 mosu-bot) + 本地 127.0.0.1 Dispatch 派活 (接 mosu-agent)
│   ├── mosu-mcp/           # MCP Server (stdio JSON-RPC)
│   ├── mosu-cli/           # CLI 入口 (clap)，覆盖全部子命令与 5 种输出格式
│   └── mosu-gui/           # 纯 Rust 原生桌面应用 (Iced)，含独立 theme Token 层
└── docs/
    └── v2-rust-architecture.md
```

---

## 3. 分阶段实施路线图

| 阶段 | 核心目标 | 验收标准 |
|---|---|---|
| **Phase 0** | 切出 `v2-rust` 分支，建立 Cargo Workspace 骨架与架构规范 | `cargo check --workspace` 通过 |
| **Phase 1** | `mosu-crypto` + `mosu-model` + `mosu-source-wechat` + `mosu-source-qqnt` | 微信与 QQ NT 真机库高速解密并读出会话/消息，与 Python 版黄金对拍 100% 一致 |
| **Phase 2** | `mosu-index`（统一只读 SQL 视图 + FTS 索引）+ `mosu-analytics` + `mosu-cli` | 20 万+ 消息检索 < 50ms；统计/画像/导出结果与旧版对齐 |
| **Phase 3** | `mosu-gui`（Iced 原生桌面核心浏览、搜索、统计、画像、独立 theme 层） | 三端可编译运行，十万级消息虚拟滚动流畅，图片/表情内存直出 |
| **Phase 4** | `mosu-agent`（合一 AI 引擎：只读 SQL 沙箱 + 洞察分支树/审计/契约 + 分身 RAG/校验） | 洞察与分身共用同一全只读数据底座，防编造审计与历史落盘完备 |
| **Phase 5** | `mosu-channels`（iLink 微信通道 + Dispatch 派活）+ `mosu-mcp` + GUI 控制台 | 全链路收发、派活事件流、MCP 工具调用验收通过 |
| **Phase 6** | 清理旧 Python 代码、三端原生打包与全量验证报告 | `cargo test --workspace` 全绿，产出 Linux/Windows/macOS 发行包 |
