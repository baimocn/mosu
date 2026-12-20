# CipherTalk-SafeFork × Mosu 前端功能差异文档

> 以下对比记录的是 alpha.2 阶段。当前 Rust 桌面端请看[工作台与功能对照](desktop-workbench.md)。

> 对比快照：
> - CipherTalk-SafeFork：`80f9889`，`package.json` 版本 `2026.829.2`，Electron 39 + React 19 + TypeScript。
> - Mosu：`ce3c154`，版本 `2.0.0-alpha.2`，Rust 2024 + Iced 0.13 原生桌面端。
>
> 方法：静态阅读双方源码、页面/组件/设置入口，以及 Mosu 当前真实 GUI 与 `~/.mosu/index.db` 实测。
> 说明：CipherTalk 使用 CC BY-NC-SA 4.0，Mosu 使用 MIT；本文只做功能与交互模式对比，**不建议直接复制其源码、文案或视觉资产**。

---

## 1. 结论先行

### 1.1 一句话判断

**CipherTalk 更像成熟的消费级桌面产品；Mosu 目前更像“数据底座很强、产品外壳还偏工程化”的工作台。**

两者“导航项数量”接近，但功能深度差距明显：

| 维度 | CipherTalk-SafeFork | Mosu | 结论 |
|---|---|---|---|
| 主页面 | 首页、CT-Agent、AI 克隆、日记、AI 宠物、聊天查看、朋友圈、导出、数据管理、MCP & Skills、设置 | 总览、数据接入、聊天浏览、朋友圈、全文检索、数据分析、导出、IM 管家、分身与通道、MCP、设置 | 页面数量接近，但 CipherTalk 每个页面的交互密度更高 |
| 独立窗口 | 聊天、朋友圈、图片、视频、浏览器、聊天总结、海报样式、回复磁贴、AI 宠物等 | 单主窗口内切换 Tab | CipherTalk 是“多窗口应用”，Mosu 是“单窗口工作台” |
| 设置深度 | 外观、数据解密、STT、AI、记忆、数据、插件、安全、激活、关于，并含 Embedding/Rerank/ImageGen/TTS 等专题 | 模型接口/协议/自动发现/角色路由、主题、演示脱敏 | CipherTalk 设置层级和覆盖面约高一个数量级 |
| 聊天交互 | 虚拟列表、日期跳转、右键菜单、批量解密、批量转写、回复建议、克隆自己、海报分享、图片/视频/语音专属气泡 | 200 条分页、引用卡片、图片/表情缩略图、系统消息、搜索结果上下文 | CipherTalk 的聊天页成熟度明显更高 |
| AI 产品层 | CT-Agent、AI 克隆、分身聊天、实时语音、TTS/STT、日记、AI 宠物、长期记忆 | IM 管家 SQL 问答、分支树可视化、数字审计、数字分身测试 | CipherTalk 的 AI 消费场景更完整；Mosu 的审计与只读沙箱更强 |
| 插件/设备 | 沙箱插件 SDK、Skills、MCP 客户端/服务器、微信扫码连接、手机遥控/ClawLink | MCP 只读 Server 接入说明与诊断 | CipherTalk 有生态层，Mosu 还没有 |
| 数据源 | 微信为主；未发现 QQ NT 数据源实现 | 微信 + QQ NT 双源统一索引 | **Mosu 明显领先** |
| 运行时与安全边界 | Electron + WCDB/原生 DLL，功能多但运行时更重 | 纯 Rust + Iced，零 WebView/Node/Python；只读 SQL Authorizer | **Mosu 架构优势** |
| 本地分析 | 首页偏“回忆一刻”，分析入口大量 redirect 到首页 | 独立数据分析页：24h、排行、关键词、情感、画像 | **Mosu 更完整** |
| 真机数据/性能观感 | 聊天页大量虚拟化、按需媒体加载 | 200 条首批、微信/QQ source-aware 分页、真实媒体缓存 | 各有优势；Mosu 后端数据链路更硬 |

### 1.2 “简陋”主要来自哪里

不是数据底座，而是产品呈现层。当前最明显的六个短板：

1. **聊天页交互密度不足**：没有日期跳转、右键菜单、消息多选、图片灯箱、视频/语音播放、批量操作、详情面板。
2. **AI 产品化不足**：没有 AI 克隆、分身语音通话、日记、宠物、长期记忆、回复建议。
3. **应用外壳偏静态**：固定侧栏、少动画、少悬浮反馈、无 Dock/侧栏布局切换、无多窗口工作流。
4. **设置页只有“模型接入”一条主线**：缺少数据库、缓存、STT/TTS、Embedding/Rerank、ImageGen、插件、安全、激活、更新等专业页签。
5. **缺少生态层**：没有插件 SDK、Skills 编辑、MCP 客户端管理、手机遥控/设备连接。
6. **媒体浏览不够“像聊天软件”**：图片/视频/语音/实况照片/文件卡片/链接卡片的呈现与操作还比较简单。

---

## 2. 应用外壳与整体 UX

| 功能点 | CipherTalk-SafeFork | Mosu | 差异结论 |
|---|---|---|---|
| 单窗口主框架 | React Router + 左侧 Sidebar / 底部 Dock 两种导航布局 | Iced 固定左侧 210px 导航 + 顶部状态栏 | **CipherTalk 可切换布局；Mosu 固定布局** |
| 侧栏折叠 | 支持展开/折叠、折叠后 Tooltip | 无折叠 | ❌ Mosu 缺 |
| 底部 Dock | 支持 macOS 风格 Dock，自动隐藏、鼠标触底浮出 | 无 | ❌ Mosu 缺 |
| 多窗口工作流 | 聊天/朋友圈/图片/视频/浏览器/聊天总结/海报/回复磁贴/桌宠等独立窗口 | 所有功能在主窗口 Tab 内 | ❌ Mosu 缺，体感“像后台管理台” |
| 导航分组/组名 | 首页、AI、聊天、数据、设置等分组语义更强 | 11 个 Tab 平铺，信息架构偏工程化 | ⚠️ Mosu 需要重构导航分组 |
| 主题/外观 | Appearance 页签；主题模式、背景、液态玻璃、引用样式等 | 仅浅色/深色切换 | ⚠️ Mosu 只有基础主题 |
| 动画与反馈 | Framer Motion、Lottie、Toast、悬浮 Tooltip、玻璃折射 | 少量静态切换，缺少全局 Toast/过渡 | ❌ Mosu 明显偏静态 |
| 窗口标题栏 | 自定义玻璃窗口控制、macOS/Windows 适配 | 原生系统标题栏 | ⚠️ 不是缺陷，但精致度低 |
| 空态/加载态 | 明确的 Skeleton/Spinner/Empty/Progress 组件 | 有基础文案与加载提示 | ⚠️ Mosu 可补齐 |
| 响应式/窗口尺寸 | 侧栏 + Dock + 多窗口，按窗口职责拆分 | 单窗口固定布局，窄窗口体验未充分优化 | ⚠️ Mosu 缺 |
| 版本公告/What's New | 版本公告弹窗、更新状态 | 无 | ❌ Mosu 缺 |
| 更新/安装包 | 自动更新、更新诊断、安装进度 | 需手动下载/替换 | ❌ Mosu 缺 |
| 锁屏/激活 | LockScreen + ActivationPage + 设置激活页 | 无 | ❌ Mosu 缺（是否要做取决于产品定位） |

**结论**：CipherTalk 的第一眼“成熟”主要来自 Dock/侧栏、多窗口、玻璃视觉、动画与丰富的状态反馈；Mosu 目前更像一个原生工程控制台。

---

## 3. 数据接入、解密与账号

| 功能点 | CipherTalk-SafeFork | Mosu | 差异结论 |
|---|---|---|---|
| 微信数据源 | WCDB/解密数据库，设置页可选数据库目录并测试连接 | `WeChatDataSource`：参数化 SQLCipher、图片 V0/V2、表情 seed、朋友圈 | ✅ 双方都有，Mosu 原生链路更透明 |
| QQ NT 数据源 | 未发现 QQ NT 实现（README 定位为微信工具） | 真实 `nt_msg.db` 解密、WAL 合并、QQ 登录/群资料、媒体索引 | ✅ **Mosu 独有且已真机验证** |
| 多源统一索引 | 未发现跨微信/QQ 的统一索引 | `unified_messages` / `unified_sessions` / FTS5 | ✅ **Mosu 领先** |
| 多账号管理 | 设置中账号编辑、删除、切换、自动更新数据库 | 当前主要依配置目录/密钥；GUI 无完整账号 CRUD | ❌ Mosu 缺账号管理层 |
| 数据目录扫描 | 设置页选择目录、连接测试 | 数据接入页扫描微信目录 / QQ nt_msg.db | ✅ 双方都有 |
| 密钥输入/验真 | 设置页数据库/解密配置 | 微信 key/ img key、QQ 库头+密钥验真 | ✅ 双方都有；Mosu QQ 验真更明确 |
| 账号资料/头像 | 有 userInfo、头像/昵称、设备状态 | 统一 Contact/Account；QQ login.db 账号映射 | ⚠️ Mosu 有数据，UI 展示弱 |
| 自动更新数据库 | 设置项 `autoUpdateDatabase` | 需手动“同步/刷新索引” | ❌ Mosu 缺 |
| 完整性检查/跳过检查 | 有数据库完整性与 skipIntegrityCheck 设置 | QQ/微信页级 HMAC 校验，但 UI 无完整设置 | ⚠️ 能力有，产品化弱 |
| 媒体缓存管理 | 数据管理页：图片/表情包网格、下载、删除缩略图 | 数据接入只做同步；无缓存浏览器 | ❌ Mosu 缺 |
| 微信扫码连接 | DeviceConnectDialog：扫码连接/断开 | 无 | ❌ Mosu 缺 |
| 手机遥控/ClawLink | 配对二维码、绑定设备、在线状态、远程 AI | 无 | ❌ Mosu 缺 |
| 跨平台 | Windows 主定位，另有 macOS 构建脚本；Electron runtime | Linux/Windows/macOS 原生 Rust 编译 | ✅ Mosu 架构更轻，跨平台目标更清晰 |

**结论**：数据底座是 Mosu 的最强项；CipherTalk 的优势在“账号/设备/缓存/远程连接”的产品化外壳。

---

## 4. 聊天浏览页（差异最大）

| 功能点 | CipherTalk-SafeFork | Mosu | 差异结论 |
|---|---|---|---|
| 会话列表 | `SessionSidebar`，搜索、头像、最近消息、未读/置顶等 | 基础会话列表：来源标签、标题、预览、消息数、搜索 | ⚠️ Mosu 偏基础 |
| 会话筛选 | 搜索、会话类型、联系人/日期等组合筛选 | 会话名称/ID 搜索 + 微信/QQ/全部来源筛选 | ⚠️ Mosu 缺联系人/未读/时间等筛选 |
| 消息分页 | 虚拟化无限滚动 + 日期跳转游标 | 真实 DB 分页，一次 200 条，上滑再 200 条 | ✅ Mosu 已打穿真实分页；CipherTalk 有虚拟列表 |
| 虚拟列表 | `virtua` 虚拟化，长会话性能稳定 | 无虚拟化，200 条 Column 渲染 | ❌ **Mosu 高优先级缺口** |
| 日期跳转 | DateJumpPicker + 日期游标加载 | 无 | ❌ Mosu 缺 |
| 日期分隔 | 有 | 有 | ✅ 双方都有 |
| 消息右键菜单 | ContextMenuPortal：复制/回复/定位/多选等 | 无 | ❌ Mosu 缺 |
| 消息多选/批量操作 | 有选择模式与消息选择态组件 | 无 | ❌ Mosu 缺 |
| 消息详情面板 | ChatHeader/详情侧栏，联系人/群信息入口 | 无 | ❌ Mosu 缺 |
| 图片气泡 | `ImageBubble`，加载态/失败态/点击查看 | 内联缩略图，无灯箱 | ⚠️ Mosu 需补灯箱 |
| 图片组 | `ImageStackBubble`，多图折叠/展开 | 无 | ❌ Mosu 缺 |
| 实况照片 | LivePhoto 图标 + 视频播放 | 无 | ❌ Mosu 缺 |
| 视频气泡 | `VideoBubble` + VideoWindow | 仅占位/文本 | ❌ Mosu 缺播放 |
| 语音气泡 | `VoiceBubble`，播放、进度、转写联动 | 目前主要是占位/文本 | ❌ Mosu 缺 |
| 文件气泡 | 文件卡片、打开/定位/下载 | 文件卡片较基础 | ⚠️ Mosu 需补文件操作 |
| 链接/卡片 | TextBubble 内链、浏览器窗口 | 多为纯文本/卡片文本 | ⚠️ Mosu 缺内嵌浏览器 |
| 引用消息 | 支持 default/WeChat/card 三种引用样式 | 有引用卡片，样式单一 | ⚠️ Mosu 可增强样式选择 |
| 系统消息 | SystemBubble，拍一拍/撤回等特殊样式 | 系统消息居中文本 | ⚠️ Mosu 需补特殊系统类型 |
| 红包/转账 | red envelope status hook/卡片 | 无专门渲染 | ❌ Mosu 缺 |
| 表情包 | 微信内置/自定义/商城表情、图片 token 处理 | 微信内置 + QQ 自定义表情，图片索引已接入 | ✅ 双方都较完整；Mosu QQ 侧刚打通 |
| 消息复制 | 右键/按钮复制 | Iced 文本选择/复制能力有限，无菜单 | ❌ Mosu 缺 |
| 会话详情 | 联系人/群资料、头像、朋友圈入口 | 无 | ❌ Mosu 缺 |
| 聊天内搜索/定位 | 有 | 全文检索另页，浏览页无内搜 | ⚠️ Mosu 缺页内搜索 |
| 回复建议 | ReplySuggestBar：自然/短/正式/幽默/温暖/像我，含图片/语音转写上下文 | 无 | ❌ Mosu 缺 |
| 克隆自己/克隆好友 | CloneSelfModal、Persona 构建、会话隔离画像 | 无 | ❌ Mosu 缺 |
| 海报分享 | SharePosterModal、PosterStyleWindow、ReplyTileWindow | 无 | ❌ Mosu 缺 |
| 聊天总结 | ChatSummaryWindow | 无 | ❌ Mosu 缺 |
| 批量解密图片 | BatchDecryptModal，按日期选择 | 仅当前页媒体按需加载 | ❌ Mosu 缺 |
| 批量转写语音 | BatchTranscribeModal，按日期选择 | 无 | ❌ Mosu 缺 |
| 图片预览/灯箱 | ImageWindow，支持缩放/切换 | 无 | ❌ Mosu 缺 |
| 视频预览 | VideoWindow | 无 | ❌ Mosu 缺 |

**结论**：聊天页是 Mosu 当前“简陋感”的最大来源。即使后端已经很强，前端仍缺少成熟聊天客户端应有的“消息对象、上下文动作、媒体操作、批量任务”四层能力。

---

## 5. 搜索、分析与画像

| 功能点 | CipherTalk-SafeFork | Mosu | 差异结论 |
|---|---|---|---|
| 全文检索 | 有 FTS/搜索能力 | `IndexStore::search` + FTS5 trigram + LIKE fallback | ✅ 双方都有；Mosu 跨微信/QQ |
| 搜索过滤 | 联系人/日期/类型/语音转写等组合过滤 | 关键词 + 来源过滤 | ⚠️ Mosu 缺高级过滤 |
| 搜索结果上下文跳转 | 有聊天定位 | 有“查看上下文”并加载消息窗口 | ✅ 双方都有 |
| 语音转写检索 | 有 STT 缓存/搜索链路 | 无 | ❌ Mosu 缺 |
| 24h 活跃分布 | 未见独立分析路由（`/analytics` redirect `/home`） | 独立 Canvas 柱状图 | ✅ **Mosu 领先** |
| Top 会话/联系人 | 未见独立分析页 | 高频联系榜/会话排行 | ✅ **Mosu 领先** |
| 关键词 Top | 未见独立分析页 | 热词卡 | ✅ **Mosu 领先** |
| 情感分布 | 未见独立分析页 | 离线中文情感分布 | ✅ **Mosu 领先** |
| 用户画像 | AI 克隆/记忆产品线 | 离线用户画像与联系人画像 | ⚠️ 方向不同：CT 偏 AI 分身，Mosu 偏统计画像 |
| 年度报告/群分析 | 分析路由已 redirect，代码中仍有历史组件痕迹 | 无专门年度报告 | ⚠️ 双方都不是当前主路径 |
| 分析导出 | 有导出能力 | HTML/JSON/CSV/TXT 导出 | ✅ 双方都有 |

**结论**：这块反而是 Mosu 的优势。CipherTalk 当前更偏“AI 消费场景”，Mosu 有真正独立的本地统计分析页。

---

## 6. 朋友圈

| 功能点 | CipherTalk-SafeFork | Mosu | 差异结论 |
|---|---|---|---|
| 朋友圈入口 | 独立 MomentsWindow | 主窗口 Moments Tab | CT 是独立窗口，Mosu 是页面 |
| 图片/视频 | 图片、视频、实况照片、缩略图、下载/播放 | 仅正文/点赞/评论，未渲染 Media | ❌ **Mosu 明显缺媒体** |
| 图片查看器 | ImageWindow | 无 | ❌ Mosu 缺 |
| 评论表情包 | 有 | 无 | ❌ Mosu 缺 |
| 联系人/日期筛选 | 有联系人筛选、日期跳转 | 无 | ❌ Mosu 缺 |
| 长文折叠 | 有 | 无 | ❌ Mosu 缺 |
| 分享/链接卡片 | 有公众号/链接卡片处理 | 纯文本为主 | ❌ Mosu 缺 |
| 朋友圈导出 | HTML + 媒体批量下载、并发控制 | 无专门朋友圈导出 | ❌ Mosu 缺 |
| 数据源过滤 | 微信 | 微信（模型支持 source，但页面以微信为主） | ⚠️ Mosu 可扩展 QQ 朋友圈/空间 |

**结论**：Mosu 的朋友圈页只是一个时间线骨架，离 CipherTalk 的“媒体朋友圈”差距较大。

---

## 7. 导出与数据管理

| 功能点 | CipherTalk-SafeFork | Mosu | 差异结论 |
|---|---|---|---|
| 聊天导出 | 独立 ChatExportPanel | 主窗口导出中心 | ✅ 双方都有 |
| 导出格式 | ChatLab、ChatLab JSONL、JSON、HTML、TXT、Excel、PostgreSQL SQL | HTML、JSON、CSV、TXT | ⚠️ Mosu 格式少 |
| 会话多选/全选 | 有 | 只能全部/单会话 | ❌ Mosu 缺 |
| 会话搜索/类型筛选 | 有 | 无 | ❌ Mosu 缺 |
| 日期范围导出 | 有 DateRangePicker | 无 | ❌ Mosu 缺 |
| 导出头像 | 开关 | 无 | ❌ Mosu 缺 |
| 导出图片/视频/表情/语音/文件 | 五项开关 | 无媒体内容开关 | ❌ Mosu 缺 |
| 导出进度/结果弹窗 | 有 | 有导出状态但无同等弹窗模型 | ⚠️ Mosu 可补 |
| 导出目录选择 | 有 | 有 | ✅ 双方都有 |
| 数据库明文导出 | DatabaseExportPanel，多库选择 | 无 | ❌ Mosu 缺 |
| 图片/表情缓存管理 | 数据管理页网格、下载、删除缩略图 | 无 | ❌ Mosu 缺 |
| 增量导出 | 有（Mosu 有 `.mosu_export_state.json`） | 有 | ✅ 双方都有 |
| 导出失败恢复/打开目录 | 有结果弹窗与打开目录 | 有状态/目录输入，恢复细节弱 | ⚠️ Mosu 可增强 |

**结论**：Mosu 的导出后端已经可用，但前端选择器、媒体选项、数据库导出和进度体验明显不足。

---

## 8. IM 管家 / CT-Agent

| 功能点 | CipherTalk-SafeFork | Mosu | 差异结论 |
|---|---|---|---|
| AI 对话 | CT-Agent 完整会话页 | IM 管家自然语言提问 | ✅ 双方都有 |
| 流式输出 | 有流式 UI/transport | 有异步完成，但 UI 呈现较静态 | ⚠️ Mosu 缺流式体验 |
| 推理/思考过程 | ReasoningCanvas、chain-of-thought、reasoning effort | 无 | ❌ Mosu 缺 |
| 工具调用 | tool blocks、tool approval、MCP tool | SQL 工具/沙箱调用 | ⚠️ Mosu 工具编排较弱 |
| 审批条 | AgentApprovalBar：发送/导出/命令/MCP 审批 | 无交互式审批 | ❌ Mosu 缺 |
| 子代理 | AgentSubAgentProgress | 无 | ❌ Mosu 缺 |
| 长期记忆 | AgentMemoryIntro、MemoryTab | 无 | ❌ Mosu 缺 |
| 提及/上下文引用 | AgentMentions、文件/消息引用 | 无 | ❌ Mosu 缺 |
| 代码工作区 | CodeWorkspacePanel、文件树、diff、命令审批 | 无 | ❌ Mosu 缺 |
| 画布 | AgentCanvasPanel/Editor/History/Reference | 有分支树 Canvas（不同用途） | ⚠️ 双方都有 Canvas，但 CT 是通用工作画布，Mosu 是审计分支树 |
| 历史记录 | AgentRecordsMenu + 会话记录 | ~/.mosu/runs 运行记录 | ✅ 双方都有 |
| 用量统计 | AgentUsageStats | 无前端用量统计 | ❌ Mosu 缺 |
| 分享卡 | AgentShareCard | 无 | ❌ Mosu 缺 |
| 提示词预设 | prompt presets + toolbar | SQL 预设 | ⚠️ Mosu 预设偏 SQL |
| 语音输入 | hold-to-talk | 无 | ❌ Mosu 缺 |
| 模型路由 | 多 provider/AI SDK | 4 协议、9 家族、取证/成文双模型路由 | ✅ Mosu 审计路由更强 |
| 数字审计/契约 | 未发现同类强约束 | 分池数字审计 + 五环节契约 + 反幻觉 | ✅ **Mosu 领先** |
| 只读 SQL 沙箱 | 有数据访问但未见同等 Authorizer 强约束 | `ReadOnlySqlSandbox` + Authorizer | ✅ **Mosu 领先** |

**结论**：CipherTalk 的 Agent 是“通用 AI 工作台”，Mosu 的 Agent 是“取证/审计工作台”。不应该简单照搬，但应把流式、审批、记忆、子代理、上下文引用和代码工作区这些“工作台骨架”补上。

---

## 9. AI 克隆、语音、日记、宠物

| 功能点 | CipherTalk-SafeFork | Mosu | 差异结论 |
|---|---|---|---|
| AI 克隆联系人 | PersonasPage + PersonaChatPage | 无 | ❌ Mosu 缺 |
| 克隆我自己 | CloneSelfModal，按会话隔离自画像 | 无 | ❌ Mosu 缺 |
| 人设/风格 | Persona 记录、画像、聊天 | Bot 的 listener/mimic + StyleChecker | ⚠️ Mosu 有风格校验，无完整产品流 |
| 分身聊天 | 手机聊天式窄窗 | 单页测试对话 | ⚠️ Mosu 只是调试器 |
| 实时语音通话 | realtimeVoiceCall、通话记录、转写 | 无 | ❌ Mosu 缺 |
| STT | 本地/在线 STT 设置、批量转写 | 无 | ❌ Mosu 缺 |
| TTS | 多供应商 TTS、声音复刻、播放器 | 无 | ❌ Mosu 缺 |
| 日记 | DiaryPage：AI 生成、自定义 prompt、记忆线索、PNG 导出 | 无 | ❌ Mosu 缺 |
| AI 宠物 | PetsPage/PetWindow/PetSprite：桌宠、状态、气泡、TTS | 无 | ❌ Mosu 缺 |
| 远程手机使用 AI/克隆 | RemotePhone/ClawLink | 无 | ❌ Mosu 缺 |
| 数字分身旁路 | 音频、文本、克隆、记忆 | iLink、Dispatch、风格检查 | ⚠️ Mosu 偏“通道调试”，CT 偏“消费产品” |

**结论**：CipherTalk 的 AI 产品线是 Mosu 目前最大的“功能面缺口”；如果 Mosu 要继续做数字分身，这组能力迟早需要补。

---

## 10. MCP、Skills、插件与设备生态

| 功能点 | CipherTalk-SafeFork | Mosu | 差异结论 |
|---|---|---|---|
| MCP Server | 有 | 有 stdio JSON-RPC 2.0 Server | ✅ 双方都有 |
| MCP 工具列表 | 有工具/状态/调用 | 8 个只读 MCP 工具 + 配置片段 | ⚠️ Mosu 工具更偏只读分析 |
| MCP Client | 有配置 stdio/SSE/HTTP、服务器状态、工具探测 | 无 | ❌ Mosu 缺 |
| Skills | Skills 列表、预览、编辑、启用 | 无 | ❌ Mosu 缺 |
| 插件 SDK | `ciphertalk-plugin-sdk` + UI SDK + CLI | 无 | ❌ Mosu 缺 |
| 插件权限 | manifest 权限声明、启用确认 | 无 | ❌ Mosu 缺 |
| 插件 UI 注入 | 侧栏菜单、设置页签、聊天工具栏 | 无 | ❌ Mosu 缺 |
| 设备扫码连接 | 微信扫码连接、断开 | 无 | ❌ Mosu 缺 |
| 手机遥控 | 配对码/二维码、设备列表、网关开关 | 无 | ❌ Mosu 缺 |
| 本地 dispatch | Mosu 有 loopback Dispatch 诊断；CT 有设备连接链路 | 方向不同 | ⚠️ Mosu 有 Dispatch，但不是设备生态 |

**结论**：Mosu 目前只有“只读 MCP Server”，CipherTalk 已经做到“MCP + Skills + 插件 + 设备连接”的生态层。

---

## 11. 设置、安全、激活与更新

| 功能点 | CipherTalk-SafeFork | Mosu | 差异结论 |
|---|---|---|---|
| 设置页结构 | Tabs：外观、数据解密、STT、AI、记忆、数据、插件、安全、激活、关于，另有 Embedding/Rerank/ImageGen/TTS | 单页：模型接口、协议、自动发现、角色路由、主题、演示脱敏 | ❌ Mosu 缺大量设置分类 |
| 外观 | 主题、背景、玻璃、引用样式 | 浅/深色 | ❌ Mosu 缺 |
| 数据库 | 路径、账号、自动更新、完整性、映射 | 数据接入页有路径/密钥/同步 | ⚠️ 能力分散，缺设置层 |
| AI 供应商 | 多 Provider、AI SDK、本地编码 Agent、代理、Relay | 4 协议、9 家族、模型检测、角色路由 | ✅ 双方各有所长 |
| 记忆 | MemoryTab | 无 | ❌ Mosu 缺 |
| STT/TTS | 有独立专业页、供应商/音色/并发 | 无 | ❌ Mosu 缺 |
| Embedding/Rerank | 有专题页 | 无 | ❌ Mosu 缺 |
| ImageGen | 有专题页 | 无 | ❌ Mosu 缺 |
| 插件设置 | PluginsTab + 插件自定义设置页签 | 无 | ❌ Mosu 缺 |
| 安全 | SecurityTab、锁屏、激活 | 只读 SQL 沙箱、文件权限 | ⚠️ Mosu 有数据安全，缺界面安全 |
| 激活/许可证 | ActivationPage、设置激活页 | 无 | ❌ Mosu 缺（是否商业化可选） |
| 自动更新 | electron-updater、更新诊断 | 无 | ❌ Mosu 缺 |
| About/公告 | AboutTab、What'sNew | 无 | ❌ Mosu 缺 |
| 演示脱敏 | 未见同等 Mosu 的 MOSU_DEMO | Mosu 有一键演示脱敏 | ✅ **Mosu 领先** |

**结论**：CipherTalk 设置页像成熟软件；Mosu 设置页目前只覆盖“模型接入 + 基础外观”。

---

## 12. 架构、平台与工程差异

| 功能点 | CipherTalk-SafeFork | Mosu | 差异结论 |
|---|---|---|---|
| 前端技术 | Electron + React + TypeScript + Vite + HeroUI/Radix | Rust + Iced 0.13 | 路线不同，Mosu 更轻 |
| 多窗口 | Electron BrowserWindow 多窗口 | 单 Iced 窗口 | CT 更适合复杂桌面工作流 |
| 原生依赖 | WCDB DLL、原生图片解密、ffmpeg、silk 等 | 纯 Rust/SQLite；媒体本地解析 | Mosu 依赖更少 |
| 数据源 | 微信 | 微信 + QQ NT | **Mosu 领先** |
| 索引 | 本地数据库/服务层 | 统一 FTS5 索引 + 只读 SQL Authorizer | **Mosu 更强** |
| 异步/流式 | React 状态 + Electron IPC/worker | Iced Task + Tokio + spawn_blocking | 双方都有异步，CT 的 UI 呈现更成熟 |
| 插件 | 插件 SDK、沙箱、权限、UI 注入 | 无 | CT 领先 |
| 可访问性/状态 | Tooltip、Skeleton、Toast、Error/Loading/Empty | 基础状态提示 | CT 领先 |
| 可移植性 | Windows 为主，macOS 有移植/构建脚本 | Linux/Windows/macOS 目标明确 | Mosu 更偏跨平台 |
| 包体积/运行负担 | Electron/Chromium + Node 依赖较重 | 原生二进制，运行更轻 | **Mosu 领先** |
| 许可 | CC BY-NC-SA 4.0 | MIT | Mosu 更宽松；CipherTalk 限制商用/再分发 |

---

## 13. 推荐补齐路线（按前端体验优先级）

### P0：让聊天页从“能看”变成“像聊天软件”

1. **虚拟消息列表**：`virtua` 等价能力或 Iced 分段渲染；避免 200 条以上全部实例化。
2. **图片灯箱/图片组/视频窗口/语音播放**：chat bubble 按类型拆分。
3. **消息右键/复制/多选/详情**：消息操作菜单 + 联系人/群详情侧栏。
4. **日期跳转 + 页内搜索**：按日期游标加载，不再只靠“加载更早”。
5. **完善状态**：加载中、失败、空态、Toast、下载/解密进度。
6. **文件/链接/红包/系统消息**：各自使用专属卡片，不再全部退化为文本。

### P1：把“工作台”变成“产品”

1. **App shell**：侧栏折叠、Tooltip、全局 Toast、统一 Empty/Loading、可选 Dock 布局。
2. **设置页签化**：数据库、外观、AI、STT/TTS、Embedding/Rerank、ImageGen、MCP/插件、安全、关于。
3. **AI 交互**：流式输出、工具审批、上下文引用、历史记录、用量统计。
4. **回复建议 / 克隆自己 / 聊天总结 / 分享海报**：优先做“回复建议 + 克隆自己”，这是 CipherTalk 最有差异化的聊天 AI 体验。

### P2：生态与消费场景

1. **AI 克隆/分身聊天/实时语音**。
2. **日记/AI 宠物/远程手机/ClawLink**。
3. **插件 SDK + Skills + MCP Client**。
4. **自动更新/激活/锁屏**（如果 Mosu 要走商业化桌面产品路线）。

### 不建议直接照搬

- 不建议把 Mosu 改成 Electron；现有 Rust/Iced 的原生、轻量和双源能力是优势。
- 不建议直接复制 CipherTalk 的源码、文案、图形资产（CC BY-NC-SA 4.0）。
- 不建议为了“功能数量”牺牲 Mosu 的只读沙箱、审计契约和 QQ 真机链路。

---

## 14. 证据索引

### CipherTalk-SafeFork

- 路由与主窗口：`src/App.tsx`
- 导航/侧栏/Dock：`src/components/Sidebar.tsx`、`src/components/BottomDock.tsx`
- 首页：`src/pages/HomePage.tsx`
- 聊天：`src/pages/chat/ChatPage.tsx`、`src/pages/chat/components/MessageListVirtual.tsx`
- 聊天工具栏：`src/pages/chat/components/ChatHeader.tsx`
- 媒体气泡：`src/pages/chat/components/messageBubble/*`
- 批量解密/转写：`src/pages/chat/components/BatchDecryptModal.tsx`、`BatchTranscribeModal.tsx`
- 回复建议/克隆：`src/pages/chat/components/ReplySuggestBar.tsx`、`CloneSelfModal.tsx`
- 朋友圈：`src/pages/MomentsWindow.tsx`
- 导出：`src/pages/export/ExportPage.tsx`、`src/pages/export/components/*`
- 数据管理：`src/pages/DataManagementPage.tsx`
- AI Agent：`src/pages/agent/*`
- AI 克隆：`src/pages/PersonasPage.tsx`、`src/pages/PersonaChatPage.tsx`
- 日记/宠物：`src/pages/DiaryPage.tsx`、`src/pages/PetsPage.tsx`、`src/pages/PetWindow.tsx`
- MCP/Skills：`src/pages/McpPage.tsx`
- 插件：`plugin-sdk/*`、`src/features/plugins/*`
- 设备连接：`src/components/DeviceConnectDialog.tsx`、`RemotePhoneDialog.tsx`
- 设置：`src/components/settings/SettingsLayout.tsx`、`src/components/settings/tabs/*`
- 激活/锁屏：`src/pages/ActivationPage.tsx`、`src/pages/LockScreen.tsx`

### Mosu

- 应用壳/导航：`crates/mosu-gui/src/views/mod.rs`、`crates/mosu-gui/src/state.rs`
- 首页：`crates/mosu-gui/src/views/home.rs`
- 聊天浏览：`crates/mosu-gui/src/views/browse.rs`、`crates/mosu-gui/src/backend.rs`
- 搜索：`crates/mosu-gui/src/views/search.rs`、`crates/mosu-index/src/ingest.rs`
- 数据分析：`crates/mosu-gui/src/views/analytics.rs`
- 朋友圈：`crates/mosu-gui/src/views/moments.rs`
- 导出：`crates/mosu-gui/src/views/export.rs`、`crates/mosu-analytics/src/export.rs`
- IM 管家：`crates/mosu-gui/src/views/agent.rs`、`crates/mosu-agent/*`
- 分身旁路：`crates/mosu-gui/src/views/bot_channel.rs`、`crates/mosu-bot/*`
- MCP：`crates/mosu-gui/src/views/mcp.rs`、`crates/mosu-mcp/*`
- 数据接入：`crates/mosu-gui/src/views/data_center.rs`
- 设置：`crates/mosu-gui/src/views/settings.rs`
- 微信/QQ 数据源：`crates/mosu-source-wechat/*`、`crates/mosu-source-qqnt/*`
- 真机验证：`docs/verification/iter15-qqnt-real.json`

---

## 15. 最终判断

如果按“消费级聊天软件”的用户体验评分，CipherTalk 在**聊天页、AI 场景、设置深度、插件/设备生态、视觉精致度**上明显领先；Mosu 在**双源数据、QQ NT、原生性能、只读审计、CLI 自动化**上领先。

因此，Mosu 下一阶段不应先去铺更多新页面，而应优先把已有的 **聊天浏览页 + 应用外壳 + 设置页** 做到 CipherTalk 的交互成熟度；之后再补 AI 克隆/语音/日记/宠物与插件生态。
