# 更新日志

本项目的重大变更都记录在此。格式遵循
[Keep a Changelog](https://keepachangelog.com/zh-CN/1.1.0/)。

## [2.0.0-alpha.8] - 2026-12-29

### 重构与视觉升级
- **Tauri 2 + React 19 + Tailwind v4 原生桌面工作台**：完整替代旧版 Iced 界面，保留深松绿 + 宣纸档案浅深色美学、4 类独立弹出窗口（聊天/管家/媒体灯箱/置顶提醒）、系统托盘驻留、`Ctrl+K`/`Ctrl+F`/`Ctrl+L` 一键隐私锁屏与 `mosu-media://` 本地解密协议。
- **全新 V2「砚池飞鸿」品牌图标 & 启动水墨动画**：全套 16–512px 透明圆角 PNG + SVG + Windows `.ico` + macOS `.icns`，修复 Linux COSMIC/Wayland 底部任务栏 `mosu-gui.desktop` 匹配，新增 0ms 防白屏帷幕与「砚池云起」阶段进度启动动画。

### 实时同步与朋友圈永久归档
- **双层真·增量实时解密引擎**：新增 PBKDF2 派生密钥内存缓存、Linux Btrfs/XFS 零拷贝克隆（`FICLONE`）以及基于 `.macs` 的页级 MAC 差分增量解密——仅 `-wal` 变化时 0 字节触碰主库，主库 checkpoint 时仅解密变动脏页；微信/QQ 拆分为独立增量通道，后台热更新秒级刷新会话列表与当前聊天窗，全库统计按需/5 分钟节流更新。
- **原生级朋友圈永久归档**：完整解析微信 4.x `<SnsDataItem>`（点赞/评论回复链/地点/链接/视频号卡片）、增量合并不丢历史互动、内置纯 Rust 64 位 ISAAC64 解密固化原图与视频至 `~/.mosu/moments_media/`（支持 HTTP Range 视频拖动）、支持离线 HTML 相册导出。

### AI 管家与交互体验精修
- **全链路 AI 深度修复与 Antigravity Harness 交互**：修复 4 协议 SSE 流式工具调用与 UTF-8 跨块截断、提升默认上下文窗口与思维模型输出预算、实现全管道 API Key 脱敏；管家界面新增 Live Focus 状态胶囊、可折叠步骤清单、流式思考链计时折叠、行内可点击原文证据锚点与智能追问 Chips。
- **聊天、画廊、双人报告与体检中心**：聊天接入离线真实联系人头像、悬停快捷栏、引用卡片、浮动回到底部/新消息胶囊、`Esc`/方向键快捷键及右侧「图片/视频画廊」抽屉（灯箱支持 `←/→` 切图与回原消息）；洞察新增「双人互动报告」与离线 HTML 纪念页；数据中心新增「一键全链路体检」与本地缓存可视化安全清理；离线 HTML 导出升级为宽屏可折叠筛选阅读器；支持自动记忆窗口几何与界面偏好。

## [2.0.0-alpha.7] - 2026-12-20

- 统一 13 个桌面页面的导航、上下文侧栏、浅深色主题、窄窗口抽屉与底部 Dock，保留独立窗口和原生中文输入。
- 首页聊天回忆可切换、摘录和返回原文。聊天支持常用筛选，并可转入会话内检索、导出及限定平台和对象的管家会话。
- 新增本地日记、日历与摘录。支持原文跳转、管家问题草稿、Markdown 和 SVG 图片导出。新增置顶提醒窗口及重复日程。
- 分身沙盒支持有界多轮上下文，并可明确选择附带本次生成的会话画像。MCP 页新增本地 Skills 文本模板。
- 分离图形界面的状态、阻塞查询和视图模块，加入持久化、数据源隔离、导出和原生窗口流程回归。
- [桌面功能对照](docs/desktop-workbench.md)记录当前可用范围与待补齐的部分。新增 Windows x64 与 macOS 双架构的原生 CI、打包及启动检查。

## [2.0.0-alpha.6] - 2026-12-17

### 修复

- 桌面框架升级至 Iced 0.14，接通拼音等输入法的预编辑、候选选字和中文提交；新增搜索框与真实 X11/Fcitx5 输入回归检查。
- Linux 安装器改为原子替换二进制，修复应用运行时升级出现 `Text file busy` 的问题。
- 旧 Python CI 迁移为 Rust 工作区测试、Clippy、GUI 格式检查、release 构建、输入法检查和安装包校验；真实数据测试显式跳过。

### 改进

- 调整首页、搜索和分析页排版与窄窗口侧栏比例，更新应用图标。
- 提供可复现的 Linux 打包脚本及 SHA-256 校验，包内记录构建源提交。

## [2.0.0-alpha.3] - 2026-12-16

### 新增

- **桌面工作台重设计**：56px 图标轨 + 48px 顶栏 + 可折叠/可拖拽调宽的上下文侧栏；
  统一浅色/深色 Token、Lucide 线性图标、命令栏 `Ctrl/Cmd+K` 与可用性反馈。
- **聊天三栏体验**：消息按发送者与 5 分钟窗口分组、会话详情/选中消息侧栏、固定 composer、
  多选与日期跳转、媒体卡、草稿上的回复建议面板；回复建议仅填草稿，不自动发送。
- **Agent 与分析工作台**：Agent 单列对话、运行详情折叠区、子代理分支与数字审计展示、
  内联外部动作审批、记忆候选；分析页紧凑筛选、KPI、24 小时主图、AI 摘要、会话排行和情感。
- **AI 通道升级**：新增纯 Rust `mosu-ai` 统一多协议客户端、流式 SSE/工具调用聚合、
  OneBot 11 通道与 iLink 能力；兼容旧版 camelCase 网关配置。

### 修复

- 修复 OpenAI Chat 流式 `tool_calls` 分片未聚合导致 Agent 任务提前结束。
- 兼容 `openai_chat` / `openai_responses` 配置别名，并在解析失败时不再静默丢失网关模型。

### 验证

- 真机 `~/.mosu/index.db` 启动与隔离 Xvfb 截图验收；3008 网关 `deepseek-v4.1-flash`
  实测回复建议、分析摘要和 Agent 只读取证。
- `cargo test --workspace`、`cargo clippy --workspace --all-targets -- -D warnings` 与
  真实索引分页/媒体/语音门禁通过。

## [Unreleased]

### 新增

- **QQ NT 真机解密与统一浏览完成**（2026-12-14）
  - 真实 `nt_msg.db` 120,682 页解密、0 HMAC 失配、27 个 WAL 帧合并；
    `login.db` 固定密钥解密、`profile_info.db` / `group_info.db` 账号与群资料接入。
  - 真实 `c2c_msg_table` / `group_msg_table` 数值列适配；方向、发送者、
    群名片、昵称、Unix 秒时间与图片/表情/引用/合并转发 Protobuf 清洗。
  - QQ 定向分页使用 `40027` 索引；媒体按本地 `Pic/Emoji/Ptt/File/Video`
    一次性建索引，真实图片解析成功。
  - 聊天浏览默认一次加载 **200 条**，按真实 `SourceKind` 区分微信/QQ，
    上滑再取 200 条；搜索结果跳转上下文保持 source 一致。

- **QQ NT 数据库解密**（`mosu qq`）：SQLCipher 层参数化，微信与 QQ 共用同一份
  页处理与 HMAC 代码
  - `core/sqlcipher/`：`CipherSpec` 承载 header_len / page_size / reserve /
    kdf_iter / kdf_hash / mac_hash，`WECHAT_PC` 与 `QQ_NT` 是两个预设；
    `core/sqlcipher4.py` 退化为微信预设的薄封装，对外常量与函数签名逐一不变
  - `core/qqnt_wrapper.py`：识别 1024 字节私有外壳（`SQLite header 3\0` +
    `QQ_NT DB` 标记），salt 取自外壳之后的 `[1024:1040]`——可见头里的 hex 是
    key_meta，不是密钥
  - `core/qqnt.py`：页参数 4096/48、PBKDF2-SHA512×4000、页 MAC HMAC-SHA1；
    逐页校验、错 key 不落盘、输出首 16 字节强制为标准 SQLite 魔数
  - `mosu qq locate|info|verify|unlock`：`--key` 接受 16 字符口令 /
    64 位 hex / `x'<64hex><32hex>'` 三种形态；不构造 Dataset，没有微信
    数据目录也能跑
  - 文档 `docs/qqnt.md`（布局与参数对照，未验证项逐条标出），
    验证记录 `docs/verification/iter14-qqnt.json`（L3，含 not_run 清单）

- **增长试点包**（docs/growth/）：智能原生案例借鉴的落地物料——Free/Pro 分层定价表
  （¥68 买断 + ¥9/月，含「为什么不做技术锁定」的诚信边界）、MCP 上架字段级文案、
  仓库 README 发现向改版草案（三处定向增强，未合入）、DEV.to/知乎/V2EX 首发帖、
  闲鱼 Pro 授权商品文案（含 IM 快捷回复话术）、3 天试点行动包与 Day 3 判定规则、
  数据追踪表（tracker.csv，UTF-8 BOM Excel 直开）
- **前端功能全景补齐**（CLI 20 组命令 100% 覆盖）：
  - **微信通道页**（新）：扫码登录（服务端用 qrcode 包渲染 PNG，前端零二维码库
    零外网）、二维码轮询状态机（wait/scanned/confirmed，expired 自动换码最多
    3 次，need_verifycode 弹数字输入）、常驻安装/卸载（计划任务状态结构化展示）、
    断开连接。对应 CLI `mosu wechat login|install|uninstall`
  - **个人语料页**（新）：一键生成 bot 素材（全库扫描 1-2 分钟走 TaskHub 异步，
    已有产物时重生成需显式确认防误点）、语料统计磁贴、风格画像 md 预览、
    md/jsonl 副本下载（路径锁死防穿越）。对应 CLI `mosu persona`
  - **MCP 服务页**（新）：12 工具清单、mcp.json 配置片段一键复制（本机绝对
    路径）、一键自检（真实数据冒烟，daemon 线程 + 150s 超时 + 持 _ds_lock）。
    对应 CLI `mosu mcp config|selftest`
  - **控制台「分身 API」磁贴**：8787 服务GUI 内起停（`make_server` 从 run_server
    拆出，CLI 行为不变），端口被外部占用时不抢、明确告知。对应 CLI `mosu bot serve`
  - **设置页多账号管理**：账号列表/设为当前/删除/添加（原来只有只读的「当前账号」）。
    对应 CLI `mosu account`
  - 导航新增「连接」分组（微信通道/MCP 服务），「洞察」组加入个人语料
- **导出目的地可选**（用户原话：「导出时产物放哪不应该是可选的吗」）：
  导出卡片加「保存到」选择器——项目目录（默认）/ 桌面 / 下载 / 文档四个预设
  （只列真实存在的，OneDrive 重定向桌面自动认领）+ 自定义绝对路径（不存在
  即拒并给可读报错，不替用户 mkdir）。产物落 `dest/<任务号>/`，`INDEX.jsonl`
  登记簿记录每次导出的实际位置（桌面/自定义目录也能进「导出记录」随时重下）；
  下载端点按登记簿拼路径 + 防穿越校验。启动清理只动项目目录内 14 天前的
  产物——桌面/自定义目录是用户自选落脚点，不经过同意伸手删越权
- **导出产物落盘 + 导出记录**（修「导出完东西找不到」）：产物目录从 `.cache/gui_export`
  搬到 `export/gui/`（.cache 是「可随时清」的快照家，导出是成果，不该放那儿）；
  文本/zip 全部写盘，任务结果带 `filename/bytes/path`；新端点 `/api/exports`
  （磁盘记录，服务重启后依然在）+ `/api/export/download?task&name`（按文件重下，
  防目录穿越）。启动清理从「无条件 rmtree」改为「只清 14 天前」——原先重启一次
  GUI 就连磁盘副本一起删，导出即永失。前端完成卡显示文件名/大小/所在目录，
  新增「导出记录」卡片可随时重下
- **画像统计段人话排版**（`ProfileStats` 组件）：总览磁贴 / 24 小时条形+一行结论 /
  话题筹码 / 高频词筹码 / 风格三格 / 社交条形 / 互动快慢对比 / 情绪均分 / 信号三格，
  未知结构仍回落 JsonView。用户原话痛点：「画像根本不是给人看的，更像是给 ai 看的」
- **GUI「AI 人格分析」按钮**（画像页右上角）：按需生成，不搞成页面默认动作——
  `/api/profile` 的 AI 章节改为显式 opt-in（`ai=1` 才开；CLI/MCP 仍 auto），
  否则每次打开画像页都烧一次 LLM 额度。点击走 TaskHub 异步任务（约 1 分钟），
  完成后只把 `ai` 章节合并进当前数据，不整体重渲染。AI 章节专属排版
  （`AiProfileView`）：总体侧写 → 维度 → 引文证据（带 uid/时间/方向，可回
  浏览页核对原话）→ 反例，置信度徽标复用心理学维度的语义色
- **画像 AI 人格分析层**（`core/aiprofile.py`）：统计画像之上挂 AI 章节，六维度
  （性格特质/情绪模式/社交模式/认知与思维/表达风格/价值观，联系人画像加关系动态）。
  配了大模型自动生成，没配自动降级纯统计（离线铁律不破），`--no-ai` 可关：
  - **引文锚定防编造**：prompt 里每条消息样本带 uid，AI 每条证据必须报 uid +
    逐字原话；校验器逐条核对（uid 不存在 / quote 与样本对不上 → 证据整条丢弃），
    维度丢了全部证据标 insufficient，不留"看着有据其实无据"的判断
  - **方向硬规则**：描述对方的维度，证据不能全取自本人消息——真机联调实测
    deepseek 把本人的短回复（「没有」「6个人」）当成对方的说话风格，整个判断
    张冠李戴；单句 prompt 提醒靠不住，改为校验器硬拦 + 样本方向实名标注
    （「我/对方」会被推理模型误读成分析对象）
  - **禁诊断性语言**：抑郁症/焦虑症/人格障碍等词干出现即整维丢弃（沿用 psych 纪律）
  - **置信度纪律**：证据 <2 条不得标 high，<1 条必须 insufficient
  - 推理模型兼容：解析器扫描所有配对花括号从后往前找 JSON（deepseek-v4-flash
    实测会把思考过程吐进 content）；失败自动带反馈重试一次
  - 结果缓存带 `PROMPT_VERSION`：改 prompt 缓存自动失效；键含模型与数据签名
  - 演示模式（截图脱敏）一律不调用 AI；GUI 侧 AI 章节在 `_ds_lock` 外生成
    （LLM 调用 30-90s，占锁会瘫痪整个控制台的数据 API）
  - 真机验证：联系人画像（若风 28 样本 12.2s）+ 全库个人画像（180 样本 32.2s），
    引文全部锚定真实消息，结论经方向规则纠偏后准确
- `tests/test_aiprofile.py`：32 例离线测试（FakeLlm 注入，零网络零花费），
  锁引文锚定/方向规则/诊断词/置信度/缓存/重试/降级七类纪律

### 修复

- **演示模式泄漏真实 id**（安全相关）：`/api/report` 的 `summary.topContacts[].wxid`
  在 MOSU_DEMO=1 下混着真实 wxid/群号（shots.py 黑名单截年报页时实测抓到
  wxid_t5hx… 与 10000000001@chatroom）——demo 数据层换 displayName，但这个
  字段走另一条路径不会被换。api_report 已补脱敏；tests/test_demo_masking.py
  3 例回归钉住（自起 demo 实例断言黑名单，CI 无数据机器自动跳过）
- **GUI 导出「点了感觉啥也没有」**（用户实测反馈）：完成卡片读的 `done.id`/`done.filename`
  从未被赋值（poll 里漏了 id），下载链接是 `/api/export/download?task=undefined`，
  必然失败；叠加产物只存内存 + 启动即 rmtree，「导出的东西放哪里了」无解。
  现已落盘 + 记录 + 修字段三件套
- `LlmClient` 未配置 key 时抛 `SystemExit`（非 `Exception` 子类），画像 AI 层的
  三处降级链漏放它——没配大模型的用户跑 `mosu profile` 会直接崩而非优雅降级，
  现已按 `BaseException` 语义接住
- README 测试数 516 → 548（test_docs.py 防腐化测试锁定的实际值）
- 洞察四模块技术文档（`docs/modules/`）：逐模块写清架构、数据结构、接口契约、
  性能边界与已知问题，与代码逐条对齐
- **AI 的四种可切换角色**（`core/bot/personas.py`）：倾听者 / 分析者 / 安慰者 / 模仿者。
  每个角色有自己的身份、红线、**可看数据范围**与长度上限——倾听者与模仿者拿不到
  任何数据，因此默认状态下 AI 无法编造关于你的事实
- **事实层**（`core/bot/facts.py`）：把数据库统计压成可直接引用的短事实（往来体量、
  发起模式、回复间隔、情绪、话题），带口径标注与超时保护
- **对话上下文持久化**（`core/bot/store.py`）：常驻进程重启后能接上话，每会话保留
  最近 20 轮，磁盘故障静默降级为纯内存
- **手机版图片查看器**（`gui/assets/lightbox.js`）：缩略图打底 → 原图加载 → 失败重试
  → 滚轮缩放拖拽
- **朋友圈图片代理**（`core/remoteimg.py`）：带 token 抓微信 CDN 并落盘缓存，含
  24 小时可用性探测缓存
- **桌面快捷方式与应用图标**：双击桌面即用；常驻三通道自动降级（计划任务 →
  schtasks → 启动文件夹守护）
- **左侧导航改用手绘线性 SVG 图标**（`gui/assets/icons.js`），替换全部 emoji；
  界面动作（折叠/主题/命令面板/灯箱关闭）也统一到同一套图标

### 修复

- **朋友圈视频被误当图片走代理导致无意义 404**：`api_moments` 给所有带 url 的媒体统一标 `remote`，前端一律按图片走 `/api/remote`，而视频域名（`snsvideodownload`/`video.qq.com`）不在 `remoteimg` 白名单内必 404，首屏约 5 个视频各产生一连串失败请求。现服务端按 url 域名识别视频并标 `video`，前端渲染「🎬 视频暂不支持预览」占位且不发起请求。验证：`/api/remote` 失败请求从 225 降到 23（剩余均为历史图片 CDN token 过期，属微信机制的能力边界，前端已用「图片不可用」优雅降级）。
- **洞察模块 8 处数据正确性缺陷**（多智能体并行审查发现）：
  - 高频词任务前后端字段名不一致（后端 `taskId` / 前端读 `d.id`）导致功能静默失效
  - 画像星期下标错位一天（SQLite `%w` 的 0 是周日）
  - `/api/contact` 的子串兜底可能命中**另一个人**并展示其数据
  - `social` 以 displayName 为键，两个同名会话被合并成一个人
  - `insights` 声称「周末输出高于工作日」，但代码从未比较过两组总量
  - `questionRate` 只统计半角 `?`，中文全角 `？` 全漏
  - 画像采样取到每个会话**最早** N 条而非最近 N 条（14 万条大群只贡献开头部分）
  - 空库时 `render_markdown` 对 `peakHour=None` 格式化崩溃
- **`truncated` 恒为 false：上限生效了却没人知道**（前端在真实数据上撞出）。
  14.9 万条消息的群画像只取回 59994 条、丢弃约 9 万条，`meta.truncated` 却报
  `false`，用户不会被告知。根因是判据写成了「多取 1 条看是否超过上限」，而
  `raw_messages` 的**去重发生在跨分片合并之后**——每个分片各取 limit 条，合并时
  重复行被丢弃，合并后总数必然 ≤ limit，所以 `len(rows) > limit` 恒为假。
  新增 `Dataset.raw_messages_page()` 显式回报是否截断，判据改为**去重之前**：
  任一分片能取到第 `limit+1` 条即视为截断（探针行不参与去重与返回）。
  `raw_messages()` 保持原签名，现有调用方零改动
- **本人画像（`self_profile`）同样会被采样截断却不上报**：23 万条的库必然触到
  60000 上限，但 `meta` 里没有 `truncated` / `maxMsgs`，本人画像页永远不会提示。
  现已与联系人画像用同一套契约补齐
- **同一公众号账号在两个页面显示不同类型**：`_session_type` 只判了 `gh_` 前缀，
  漏掉 `wxid_gh`（公众号的 wxid 形式），于是「数据浏览」页显示「单聊」、
  「联系人」页显示「公众号」，`session_type=2` 时还会显示成「群聊」。
  前端曾用同一张中文映射表把 `private` 翻成「好友」，恰好把这个矛盾盖住了。
  现在两处判定对齐（`core/dataset.py`）。**两套词表本身不合并**——通讯录看
  `delete_flag`、会话看 `session_type`，各有存在理由
- 聊天记录里的群聊消息残留 `wxid_xxx:` 发送者前缀
- 界面一致性：设置齿轮缺 2 齿且左右不对称；导航选中态蓝底配绿字；焦点环与图表
  色板残留蓝色；折叠态分组标题与徽标溢出、图标未居中；命令面板选中行绿标题配灰图标

### 变更

- **应用 Logo 重做**：定位从「数据溯源工具」调整为「倾听者 / 陪伴式对话助手」，
  图形改为「对话气泡 + 三道声波弧」，保留微信绿品牌底
- 品牌色由蓝改为微信绿（令牌、渐变、焦点环、图表色板统一）
- 统计接口的字段标签改为中文可读（占比显示 `50%`、时长显示「4 分钟」）；
  年报改为专属版式，不再倾倒原始 JSON
- 统计接口统一返回 `taskId`（此前混用 `id`/`taskId`，前端读不到）
- **默认 AI 人格改为「倾听者」**（原为「模仿者」）：logo 与文案都把墨溯定位成陪伴助手，
  默认人格却是模仿者，等于产品承诺与第一句话不一致。倾听者「不给建议、不看数据」，
  也是四条红线里最不容易出错的一条
- **对话上下文按人格分桶**（`{conv_id}::{persona}`）：分桶而非过滤——过滤会让
  「切人格后 AI 忘了刚才说的话」，分桶既保住同一人格内的连续性，又杜绝跨人格串味。
  存量不带 `::` 的历史文件自成旧桶，不迁移不删除
- **微信首次回复后告知可换风格**（进程内只发一次，不落盘）：微信里没有下拉框，
  对方只看到一个陌生账号在说话，不知道能发 `/模仿`、`/分析`、`/安慰`
- **统计口径透明化**：`global_stats` / `session_stats` 新增 `deduped: false`。
  统计走 `count(*)` 不去重而浏览页去重，两页数字会不等——写进返回值比让用户自己
  发现「统计怎么比列表多」要好。写死 false 是诚实的，将来真去重再改 true
- **时间分布补零**：`hour` 恒 24 桶、`weekday` 恒 7 桶。只返回出现过的桶会让柱状图
  **在视觉上撒谎**——凌晨没消息的小时不画，看起来像「数据缺失」而非「真的没有」。
  `month` / `date` 刻意不补（空月份是噪声）
- **统计接口支持时间范围**：`/api/stats/global|contacts|time` 各接受可选
  `from` / `to`，缺省＝全量，既有行为不变
- `/api/profile` 新增 `?async=1` 走 TaskHub（结果经 `/api/task` 取）。**不带该参数
  仍走同步旧路径**——CLI / MCP 间接依赖 `ProfileDistiller`，一次切换爆炸半径不值
- **README 的 MCP 工具数加了防腐化测试**：本轮出现过一次「README 写 12、实际 16」的
  误传，复核后发现两边都没错（是复核方数错了）。README 里的数字是对的，因此**一个字
  都没改**——写死数字让读者能自己核对，而「写死数字会腐化」这个风险交给
  `tests/test_docs.py` 锁住：README 里所有「N 工具 / N tools」必须等于 `len(TOOLS)`，
  反向再锁 `len(TOOLS) == 12`，另加工具名集合双向断言
- `report()` 返回体新增 `summary.firstMessage` / `summary.lastMessage`
  （会话口径；非会话为 `null`）——这两个值此前已查出来却没进返回值，纯浪费
- `contact_profile` 加上限 `CONTACT_MAX_MSGS=60000`，命中时 `overview.truncated=true`。
  原先 `raw_messages(limit=10**9)` + 同步持锁，是唯一能打挂整个服务的路径
- **⚠️ 行为变更：`contact_profile` 的采样方向从「最早 N 条」改为「最近 N 条」**
  （`order="asc"` → `"desc"`）。画像的用途是"了解这个人现在的样子"，取最早 cap 条
  等于让两年前的聊天决定今天的画像——与本轮修掉的「画像采样方向反了」是同一类错误。
  取数降序后内部**排回升序**再统计，`milestones.firstMessage` / `lastMessage` 语义不变。
  **副作用**：14.9 万条大群的话题与风格统计会改变（从开头 6 万条变为最近 6 万条），
  这是预期内的正确行为。截断时 `milestones.firstMessage` 会带 `sampledOnly: true`
  ——样本内最早一条并非会话真实首条，不标注会被前端当"他们第一次聊天"展示
- `keyword_stats` 服务端硬上限从 200000 收到 20000，`_texts()` 每 5000 条让出一次 GIL
- 快捷方式图标：macOS 生成 `.icns` 并放桌面（`.command` 在 Finder 侧绑不了图标），
  Linux 按 freedesktop 规范写 `Icon=` 指向已安装的 PNG。四级降级，任何一级缺失都
  不影响入口可用，退出码恒 0
- `remove_shortcut()` 扩展到 macOS / Linux（原先非 Windows 直接返回）。
  **不删** `~/.local/share/icons` 下那份——那是共享目录，别的 `.desktop` 可能正引用
- `spanDays` 本人画像与联系人画像统一为 `float`：JS 里 `3 !== 3.0` 为 `true`，
  类型不一致会让跨页分段判断错乱

### 视觉与交互升级（原生 CSS，零依赖）

- 主按钮 Aurora 渐变流 + Shiny 扫光 + Soft Glow 悬停光晕；加载态不再抖动布局
  - 玻璃拟态（Liquid Glass）令牌；输入框聚焦品牌光环；卡片悬停抬升
  - 控制台：思考点动画（Thinking Dots）+ 回复打字机流式 + 可点击建议问题
  - 统计页：**活跃度热力图**（GitHub 式一年日历，活跃天数/最长连续天数）、
    指标磁贴化（带趋势语义配色，涨红跌绿）
  - 密钥扫描进度从"滚动条"升级为**进度环**（阶段加权 + 阶段内细分进度）
  - 空态全部换为细线 SVG 插画（随主题变色），聊天消息悬停显示复制按钮
- `strip_sender_prefix`（`core/msgparse.py`）

### 修复

- **群聊消息正文残留 `wxid_xxx:` 发送者前缀**（CLI 导出与 GUI 同时受影响），
  现已在解析层剥除；URL 冒号结尾的行不会被误伤
- 群成员拿不到昵称时界面直接显示原始 wxid，改为优雅兜底

## [0.3.0] - 2026-10

### 新增

- **密钥自动获取**（`mosu key find` / GUI 首启向导）——新电脑零门槛：
  - 只读内存扫描（`ReadProcessMemory`，不注入不 hook），微信 4.1.15.13 实测
    还原密钥与 HMAC 权威校验逐字节一致，约 30 秒
  - 原理：版本 XOR 掩码从 `Weixin.dll` 代码段静态提取（零依赖 PE 解析），
    堆内结构锚点定位候选，PBKDF2+HMAC 并行校验（hashlib 释放 GIL，8 线程）
  - 环境预检 `/api/key/selftest`（进程/dll/掩码/数据目录逐项检查）
  - 失败降级：手动填密钥 / 诊断摘要（不含敏感值）交给任意大模型分析
- **GUI 全面重做为工业级界面**（设计系统 + 应用外壳 + 组件化）：
  - 设计令牌双主题（浅/深/跟随系统），改主题不动组件
  - 侧边栏分组导航、命令面板（Ctrl+K）、Toast、骨架屏、空态、灯箱
  - 首启向导：欢迎 → 环境检测 → 一键取密钥（SSE 实时进度，可取消）→ 完成
  - 数据浏览：会话搜索/筛选高亮、按天分组、连续消息归并、向上翻页保滚动位
  - 统计/画像/年报自适应渲染（结构化递归组件，任何数据结构不白屏）
  - 设置页：密钥管理、大模型配置（URL/API Key/模型 + 连通性测试）、外观
- **大模型配置持久化**（`core/llmconfig.py`）：GUI 里填 URL/API Key/模型名，
  落 `~/.mosu/config.json`；环境变量优先；`/api/llm/test` 真实连通性测试；
  LlmClient 自动读配置（核心功能依然全离线，不需要大模型）
- `mosu key find` 子命令（`--no-save` 只看不写）
- `gui/assets/`：前端拆分模块（theme/app.css + core/views/app.js），无构建链

### 修复

- QQ 图片并发生成数据源时争用同一解密缓存，前端可能出现
  `No such file or directory` → 数据源初始化改为互斥串行，媒体解密并发上限 4，
  200 条消息含大量图片时 CPU/内存峰值显著下降。
- QQ 会话被错误当成微信源查询，导致 QQ 浏览空白 → GUI 消息页现在携带
  `SourceKind`，微信/QQ 同 ID 也不会串源。
- QQ 转发消息泄露原始 XML、图片泄露下载 token、系统消息泄露裸 NT UID、
  Ark/JSON 卡片显示 JSON 原文 → 统一清洗为占位符或 `prompt/title/desc` 可读文本。
- 群聊按会话反复全表扫描 → 先用 `40027` 索引定向过滤并分页，472MB 真机库
  可稳定同步与浏览。

- `/api/status` 的 `data.ready` 误用懒加载状态（进程刚启动必然 false，
  导致每次重启都误弹首启向导）→ 改为判定配置链（密钥+目录）
- 撤回消息显示原始 `<sysmsg>` XML → 翻译成「撤回了一条消息」等可读文本
- `/api/messages` 契约补齐：稳定 id、createTime、senderName/senderId、
  hasMore 分页元数据（前端向上翻页与归并依赖）
- 静态资源路由泛化为 `/vendor/` + `/assets/` 双目录（前端拆分后所需）

## [0.2.0] - 2026-10

### 新增

- **GUI 本地控制台**（`mosu gui`）：浏览器打开 `127.0.0.1:8788`，五个标签页
  - 控制台：数字分身对话调试 + 微信消息流水 + 状态详情
  - 数据浏览：三栏（会话列表 / 微信气泡消息流 / 全库搜索），
    聊天图片解密直出（`/api/media?md5=`）
  - 数据统计：全局卡片 + 小时/星期/月分布 + 联系榜 + 关键词 Top30
    （自绘 SVG 图表，不引图表库）
  - 朋友圈：正文/图片/点赞/评论信息流，offset 分页
  - 导出：HTML zip / JSON / CSV / TXT，异步任务 + 耗时回显
  - 常驻双通道：Windows 计划任务优先，AtLogOn 被策略禁时自动降级
    启动文件夹 + VBS 守护
- **微信通道**（`mosu wechat`）：微信官方 Bot API（iLink）自研客户端，
  扫码登录 / 长轮询收发 / 游标持久化 / context_token 管理 / 心跳判活 /
  常驻安装（`login/serve/status/install/uninstall/task`）
- 数字分身 bot（`mosu bot`）：云端 LLM（OpenAI 兼容，任意后端）+
  RAG 风格锚点 + 规则硬校验（AI 腔/长度/感叹号/照抄检测），
  端到端消融验证三组件缺一不可
- `Moments.entries()` 支持 offset 分页与 `meta.cost` 耗时回传
- `Dataset.collect_session_rows()`：跨分片消息收集归位数据层
  （CLI 与 GUI 导出共用）

### 修复

- SQLite 跨线程崩溃：多线程 HTTP + 懒加载 Dataset 时连接被跨线程复用，
  `conn()` 加 `check_same_thread=False` + 数据 API 全程 RLock 串行
- VBS 守护脚本 `Set q = Chr(34)` 类型不匹配静默崩 → `q = Chr(34)`
- PowerShell 5.1 输出 GBK 导致 Python subprocess 读线程 UnicodeDecodeError
  → `encoding="utf-8", errors="replace"`
- `wechat get_updates` 曾把异常全吞（token 失效时假装在跑），
  现区分「超时=正常控制流」与「4xx/5xx=真故障」
- `bot` prompt 曾把风格约束与知识边界混在一条规则里
  （语料外话题一律答「不知道」），已解耦；长度校验上限 80→200

### 安全

- GUI 导出/静态资源防目录穿越（`resolve()` + `startswith`，
  `../` 与 `..%2f` 均 404）；导出产物目录固定，无任意文件读写
- 前端消息文本全走自动转义；SVG 图表用 `v-for` 渲染不拼 HTML 字符串
- `.env`、`persona/`（真实语料）、`.cache/`、`export/` gitignore

### 测试

- 离线测试 37 → 90 例（新增 GUI 导出序列化 / zip / TaskHub 覆盖）

## [0.1.0] - 2026-10

### 新增

- 自有 SQLCipher 4 解密引擎（PBKDF2-HMAC-SHA512 × 256000，
  AES-256-CBC + HMAC-SHA512），零 DLL、零网络、零授权检查
- 消息/联系人/群/语音/视频/朋友圈全格式解析，多分片自动合并去重
- CLI 13 组命令 + 五种输出格式（json/jsonl/table/csv/markdown）
- MCP Server（12 工具，stdio）
- 画像蒸馏（全库画像 + 单联系人深度画像）+ 离线中文情感分析
- HTML 气泡导出（图片视频内嵌）+ 增量导出 + 多账号切换
- 媒体解密：图片 V0（XOR）与 V2（私有容器 AES-128-ECB + 尾部 XOR）、
  语音 SILK → MP3
