# 墨溯桌面工作台

本次开发版继续使用 Rust 和 Iced 0.14。交互参考 [CipherTalk-SafeFork 的路由](https://github.com/baimocn/CipherTalk-SafeFork/blob/HEAD/src/App.tsx)、[日记](https://github.com/baimocn/CipherTalk-SafeFork/blob/HEAD/src/pages/DiaryPage.tsx)、[桌宠](https://github.com/baimocn/CipherTalk-SafeFork/blob/HEAD/src/pages/PetsPage.tsx)和 [MCP](https://github.com/baimocn/CipherTalk-SafeFork/blob/HEAD/src/pages/McpPage.tsx)。对照基于参考项目 2026.829.2 的页面与代码。下面区分能在 Mosu 操作的功能和仍然缺少的部分。

## 打开本地预览

解压本地包后运行 run-preview.sh。默认会在包旁的 preview-data 目录使用样例数据，不需要安装。已有 MOSU_HOME 环境变量时按该变量选择归档目录。直接运行 mosu-gui 使用常规用户目录，install.sh 可安装到指定 PREFIX。

## 从一条聊天开始

1. 在首页换一条回忆，点击「回到原文」。聊天浏览按平台、会话和消息定位，找不到时会显示失败状态。首页从已加载的近期文字中轮换。
2. 点击对话顶部的「查找」可限制为当前会话。检索结果支持返回上下文。Ctrl+F 解除会话限制，保留当前关键词与日期，便于从局部扩展到全库。
3. 点击「问管家」会单独建立带平台和会话范围的会话，并填好问题草稿。预览取自本机已加载的文字消息，最多三条，点击可回看原文。核对对象和时间后再发送。后续追问可以保留历史、任务进度、证据和草稿。
4. 在聊天里右键选中消息后可摘录。也可多选，再从更多菜单摘录或切到当前会话的导出页。摘录会保存消息正文的本地副本。
5. 进入日记，按本地日期查看当天最多 50 条文字消息。可直接插入最多 6 条，或点击「请管家整理当天线索」准备限于当天的提问。完成的管家答复可以追加到按钮所示日期的草稿。复核后保存或导出。

## 功能对照

| 参考场景 | 这版可操作的范围 | 尚缺或有条件的部分 |
| --- | --- | --- |
| 欢迎、首页、导航 | 缺少索引时使用明确标注的内置示例。已有索引读取失败时显示错误。可接入数据、浏览回忆、查看最近会话、切换 Dock、主题与窄屏抽屉 | 没有复刻独立的首次启动向导 |
| 聊天与消息上下文 | 微信和 QQ NT 双源、置顶和未读筛选、按日期跳转、分页、多选、摘录、会话内检索、消息草稿、回复建议与管家入口 | 主聊天输入框仅制作草稿。语音和媒体依赖本地可用资源 |
| 图片与视频 | 独立图片窗可滚轮缩放和拖动，支持本地语音播放与外部媒体打开 | 无独立视频剪辑、语音转写和视频海报工具 |
| 朋友圈 | 按本页作者关键词、文字和媒体筛选，显示评论、点赞及媒体，导出该页筛选结果的文字和互动到 Markdown | 未接入远端同步、发帖和互动写回，不是全库导出 |
| 日记 | 日历、跨日保存、摘录检索、原文回跳、管家草稿、复制、Markdown、SVG 图片和二次确认删除 | SVG 只含日期和编辑器正文，最多 250 排版行。尚无定时生成、手写字体库与水印设置 |
| 分身 | 选择联系人或群聊和日期，生成风格画像。沙盒可选用画像、多轮对话、风格检查和清空历史 | 画像不会自动绑定到真实通道。没有多分身长期管理、语音合成或完整角色市场 |
| 桌宠和提醒 | 原创小猫置顶提醒窗，支持一次、每天、每年和到期计数。完成重复提醒后顺延 | 仅在 Mosu 运行时显示。没有在线领养、宠物包、语音播报和系统后台唤醒 |
| MCP 与 Skills | 复制只读 MCP 配置、查看工具和通道诊断。可粘贴、编辑、保存、删除和导出 Markdown 模板，填入新管家草稿 | 不执行随附脚本，不支持第三方 MCP 客户端连接管理、压缩包导入或插件窗口运行时 |
| 数据、设置与导出 | 双源数据接入、重建索引、模型目录、角色分配、隐私、外观与存储。支持按会话、日期和增量导出 HTML、JSON、CSV、TXT | 尚无与参考项目完全相同的缓存管理、云端备份和全部第三方导出格式 |
| 分析与个人微信 | 保留统计、年度回顾、只读工具与[个人微信通道](agent-wechat.md)的状态与暂停控制 | 官方微信与 Agent WeChat 同号同时在线、真实好友和群聊的自动收发仍需单独验证 |

## 文件、隐私和网络

- 默认用户目录为 ~/.mosu，设置 MOSU_HOME 可切换整套目录。样例和真实归档分别使用 notebook-sample.json 与 notebook.json。日记、摘录、模板、提醒和主题设置在本机明文保存。Linux 下新建笔记使用仅当前用户可读写的临时文件，写完后原子替换。解析失败时阻止覆盖。不同进程同时编辑同一文件不会自动合并。
- 导出日记、模板与朋友圈文字会在该目录的 exports 下创建独立文件。导出聊天时按界面指定的目录和格式执行。SVG 包含正文，分享前应自行检查。
- Ctrl+K 打开快速跳转。Ctrl+L 同时遮挡所有 Mosu 窗口，再按一次可恢复。遮挡没有密码验证。演示脱敏是单独的显示和操作限制，不会擦除或加密已有记录。
- 生成回复、画像、管家回答和模型检测会联系配置的服务。沙盒生成会带最近 12 条模拟消息，每条最多 1500 字。开启画像后额外附带最多 4000 字。切换角色或启停画像会清空沙盒历史。通道启停与沙盒分开控制。
- 启动图形界面无需启动个人微信后台服务。后台实发依赖单独配置，请核对现有通道状态。默认关闭实发。

## 回归入口

工作区使用 Cargo.lock 固定依赖。Linux 验收在独立 X11 屏幕、隔离目录和合成数据下执行。设置 MOSU_GUI_START_TAB 可直接进入 home、browse、search、moments、diary、analytics、agent、bot、companion、export、data、mcp 或 settings。设置 MOSU_GUI_START_THEME 为 dark 可检查深色主题。

    cargo fmt -p mosu-gui -p mosu-iced-compat -- --check
    cargo clippy --workspace --all-targets --locked -- -D warnings
    cargo test --workspace --locked
    cargo build --release --locked -p mosu-gui -p mosu-cli
    python3 packaging/linux/verify-agent-wechat.py target/release/mosu-cli
    bash packaging/linux/verify-ime-x11.sh target/release/mosu-gui
    bash packaging/linux/verify-workbench-x11.sh target/release/mosu-gui /tmp/mosu-workbench-evidence
    bash packaging/linux/package.sh

依赖真实模型网关、个人聊天索引、媒体和 SILK 样本的忽略项不计为已通过。观察实际收发、检查正式数据和部署个人服务需要独立验收。
