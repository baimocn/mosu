# Mosu 工作台与模型验收 · 2026-12-31

## 21:23 自定义表情

本机安装 `1aaf385`，GUI 和 CLI 已与收据逐项核对。独立表情通过本机媒体协议读取，普通文本内的命名表情保留原有逻辑。缺少文件信息、缓存未命中、媒体加载失败分别提示。手动重试会更新微信表情缓存目录的索引。没有新增远程下载。

Linux Tauri 隔离测试使用项目图标作为可读图片，另设缺失、不可读及无标识样本。补入文件后原窗口重试成功，点击可放大。浏览器检查覆盖主窗、独立窗、暗色、390 像素窄视口及脱敏模式。未用真实微信表情做解码验收。Rust 顶层 212 项通过，2 项真实网关用例跳过，设置测试 7 项通过。证据在本机 `target/ui-qa/stickers/` 下的 `native/final.jpg`、`native/installed.png`、`final-browser.log` 和 `test.log`。

## 21:09 本机更新

工作台版 `8de6d34` 安装后，继续修复历史会话定位和导出目录。该轮安装 `da15c08`，保留运行中的旧窗口。GUI 的 SHA-256 为 `1d5c45e7e78248747fb636fa461c6195a9bf823f98cc4df36ea451e96953d1ba`，CLI 未变。上版备份见本机安装收据的 `backup` 字段。

- `b312e04` 在打开和切换管家会话时定位到最后一轮。浏览器合成的两段 24 轮历史记录，距底部由 4304 像素变为 0。上翻时保留阅读位置。Linux 桌面主窗和独立窗均能看到第 24 轮。
- `da15c08` 在聊天页和数据中心共用导出表单。聊天弹窗固定当前会话，临时目录只影响本次表单。设置的「存储与关于」可修改或恢复默认导出目录。
- Linux Tauri 在独立 HOME、合成索引上用系统目录选择器验证保存、重启、取消和恢复。单独选择含中文和空格的文件夹，读回 JSON 共 7 条，仅含目标会话。数据中心导出至另一个默认目录，读回全部 15 条。未使用日用配置或聊天数据。
- Rust 顶层 211 项通过，2 项真实网关测试跳过。设置测试 7 项通过，格式、Clippy、类型、生产构建和 UI Craft 检查通过。安装文件另用隔离数据启动复查。本地证据在 `target/ui-qa/followup/` 下的 `scroll-final.log`、`export.log`、`test.log`、`native/` 和 `installed.jpg`。

## 首轮工作台验收（安装前）

本机分支 `codex/mosu-workbench`，功能提交截至 `8de6d34`。保留 Neon 快照 `a7eedee`、多实例运行恢复修复 `afd35ed` 和旧版归档时间兼容修复 `f2ae2c2`。日用 GUI 和 CLI 的 SHA-256 均与 `f2ae2c2` 安装收据相符。新版仅在工作区构建，未覆盖日用安装、推送或发包。

## 实现与复核

| 本地提交 | 可复核的行为 |
| --- | --- |
| `f9eda25` | [桌面路由](../../crates/mosu-gui/src/model_routes.rs)按角色解析地址、协议、凭据与模型能力。取证和成文共用两边都支持的上下文与输出上限。预览返回服务商、模型、预算与配置错误，不返回密钥。 |
| `60e3e03` | 连接服务、模型分配、推理与用量分开编辑。探测只更新草稿，显式保存后生效。外观与同步、存储与关于单列。 |
| `34492b9` | 管家跨工作区保留会话和草稿，证据可定位聊天原文。修复重复建会话、过期异步结果覆盖和输入法组字误提交。聊天草稿按会话隔离。 |
| `630fec3` | 统一概览、聊天、管家、洞察、分身、数据、设置的导航与窄窗布局。图表按需加载，处理朋友圈缺少媒体、点赞或评论时的空白页。 |
| `9e989a9`、`b29f4f3` | 兼容只设置独立成文密钥的旧配置。切换主服务商时保留手动选择的模型归属。配置写入加锁并校验版本，各功能显示已保存配置对应的服务商和模型。 |
| `8de6d34` | [数据源更新](../../crates/mosu-gui/web/src/lib/sourceSettings.ts)只提交本次同步平台的字段。同一平台的旧草稿遇到并发修改会暂停同步，用户可重新载入。重建需同时核对两边。 |

两轮独立代码复核先后发现三处模型配置问题和一处跨平台密钥回写问题。上述最后三次提交已处理，使用合成配置复核通过。回归用例见 [模型设置](../../crates/mosu-gui/web/tests/model-settings.test.mjs)、[数据源设置](../../crates/mosu-gui/web/tests/source-settings.test.mjs)及 [Rust 并发写入测试](../../crates/mosu-desktop-core/src/backend.rs)。

六个角色未指定独立绑定时，管家成文跟随取证，回复建议和洞察摘要跟随成文，分身对话跟随取证，风格画像跟随分身对话。取证与成文使用同一模型 ID 且地址、凭据或协议不同时，界面会要求换模型或跟随取证。显式推理档位仅适用于支持该参数的 OpenAI Chat 和 Responses 接口。

## 实测结果

| 环境 | 结果 | 本机证据，均相对于 `target/ui-qa/` |
| --- | --- | --- |
| Rust 工作区 | 格式、Clippy、离线测试通过。顶层 210 项通过，0 失败，2 项真实网关用例跳过。日志中两次子进程各重跑 1 项，未重复计数。模拟服务覆盖四种协议及六条 AI 流程。 | `cargo-fmt.log`、`clippy-all.log`、`test-all.log` |
| 前端 | 设置回归 7/7、类型检查、生产构建通过。UI Craft 工作台规则扫描 31 个文件，0 阻塞、0 警告。 | `verified-web.log`、`gate.log` |
| Chromium 与模拟桌面接口 | 1440×900、834×1194、720×520、390×844 和 1440×900 暗色。主界面 45 个状态，子页、抽屉与独立窗口 64 个状态，检测列表均为空。另测模型探测、编辑保存、组字、会话切换、证据返回、跨窗冲突和重新载入。 | `primary-final.log`、`sub-final.log`、`flows-final.log`、`web/` |
| Linux Tauri 2 与 WebKitGTK | Xvfb 下运行 release 程序，独立 HOME 与 MOSU_HOME。演示模式下 8 个入口各 3 档窗口，另有暗色概览和聊天，共 26 张。该模式主动遮挡正文并隐藏管家会话。 | `build-native.log`、`after/`、`after-dark/` |
| Linux Tauri 2 与本机模拟 SSE | 关闭演示模式，用合成 SQLite 库、临时配置和两个本机服务路径。两轮都完成，第二轮含前后两条问题。配置探测后磁盘仍保留原先 3 个模型，保存才更新至 2 个。从独立管家点击证据，独立聊天窗高亮目标消息。 | `native-e2e.log`、`native-test/qa-two.png`、`native-test/evidence-jump.png` |

每轮实际接收两次取证请求和一次成文请求，服务路径依次为 A、A、B，六次请求均匹配各自测试凭据，推理档位为 `high`、最大输出为 8192。另有一次 A 的模型列表请求。固定响应只能验证路由、上下文传递及状态流转，无法评价真实模型回答质量。

浏览器检查包含页面与可见容器横向溢出、失效图片及 390 宽度下主要控件的 44 像素触控区域。独立窗口覆盖管家 680×500、聊天 640×480、提醒 320×420 和媒体 480×380。桌面实测覆盖独立管家和聊天。截图索引 `target/ui-qa/验收截图.html` 按环境分组，共 141 张。索引、截图、临时驱动和日志仅保存在本机，清理 `target` 会删除它们。

## 复跑基础检查

在仓库根目录执行，使用已安装的前端依赖与本机 Cargo 缓存。设计检查使用本机 UI Craft 的 `scripts/check_design.py`，参数为 `crates/mosu-gui/web --preset workspace`。

```bash
(
  set -eu
  export MOSU_HOME="$(mktemp -d)" MOSU_DISABLE_LIVE_SYNC=1
  unset MOSU_DEMO
  (
    cd crates/mosu-gui/web
    pnpm run test:settings
    pnpm run typecheck
    pnpm run build
  )
  cargo fmt --all -- --check
  cargo clippy --offline --workspace --all-targets --locked -- -D warnings
  cargo test --offline --workspace --locked
  cargo build --offline --locked --release -p mosu-gui -p mosu-cli
)
```

本机测试版 `target/release/mosu-gui` 的 SHA-256 为 `13b414e2b6891f21bcff66a69afb7c86318906ec00cd880e00c16266f5e97bd3`。本轮未接入日用库、同步真实消息、调用真实模型网关或对外发送消息。原生 Wayland 输入法、Windows 与 macOS 仍需实机验收。
