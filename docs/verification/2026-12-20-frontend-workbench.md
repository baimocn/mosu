# 桌面工作台重构验收记录

本地开发版基于 6083b44，在 codex/im-agent-conversations 分支完成。包内 BUILD-INFO.txt 记录实际打包时的源码提交。此轮使用合成聊天和独立用户目录，没有登录微信、接入个人归档或向联系人发送消息。

## 交付范围

重构 13 个页面的外壳、上下文侧栏、字号、导航、状态反馈和明暗主题，保留 Iced 0.14 原生中文输入与多窗口。实现主页原文回看、聊天到会话检索或管家草稿、摘录、日历日记、一次和重复提醒、分身沙盒上下文与可编辑文本模板。实现细节和功能缺口见[桌面使用说明](../desktop-workbench.md)。

迁入了主工作目录中已有的界面草稿，并在开发分支接回连续对话、多窗口与个人微信控制。主工作目录的未提交修改保留原状。新增持久化笔记与导出使用独立文件。

## 自动检查

| 检查 | 结果与范围 |
| --- | --- |
| GUI 与兼容层格式 | cargo fmt 检查通过 |
| 工作区静态检查 | clippy 全部目标启用 -D warnings，通过 |
| 工作区测试 | 238 passed，0 failed，5 ignored |
| Release 构建 | 本机 Linux x86_64 的 mosu-gui 与 mosu-cli 构建成功 |
| 个人微信通道 | 14 个本地模拟场景通过，覆盖白名单、暂停、重复消息和失败处理等 |
| 原生中文输入 | 独立 X11、D-Bus 与 fcitx5 下逐字读回“你好”“中文”“中文 Rust123测试”“设置”，命令面板回车进入设置 |
| 窗口与页面 | 13 个页面分别检查浅色和深色，1280×820 与 720×520，共 52 张页面截图 |
| 安装包 | 打包后校验 SHA-256，在独立 PREFIX 安装，核对两份二进制、CLI 版本、启动器与七档 PNG 图标 |

5 个显式忽略项依赖真实网关、个人索引、真实媒体或 SILK 样本。其他命名带 when_configured 的测试在缺少样本时也不能作为真实平台验收证据。上述结果不证明微信同号共存、真实消息收发、正式归档性能或跨系统兼容性。

## 实际点击与文件回读

packaging/linux/verify-workbench-x11.sh 在每次运行时新建样例数据目录，自动完成以下操作。

1. 从首页摘录一条消息，回读 notebook-sample.json，检查记录存在。
2. 从聊天打开检索，检查窗口标题。返回聊天后点击管家，回读 ai.db，确认草稿限定为微信会话 wxid_alice，同时轮次数仍为 0。
3. 在日记中插入当天原文、导出 SVG 并保存。回读笔记和 SVG，确认样例正文一致。检查没有创建正式归档的 notebook.json。
4. 打开独立提醒窗，在提醒窗按 Ctrl+L，检查两个窗口都隐藏内容，标题都变为 Mosu。
5. 恢复显示后进入外观设置，切换底部 Dock，缩窄窗口。退出后回读导航偏好、摘录和日记，确认均保留。

可复跑命令如下。需要 Xvfb、xdotool、ImageMagick 和 Python 3。脚本不使用真实桌面显示，也不需要真实模型账户。

    bash packaging/linux/verify-workbench-x11.sh target/release/mosu-gui /tmp/mosu-workbench-evidence
    bash packaging/linux/verify-ime-x11.sh target/release/mosu-gui /tmp/mosu-ime-evidence
    python3 packaging/linux/verify-agent-wechat.py target/release/mosu-cli

全部日志、52 张页面截图和额外的流程截图保存在本地 dist/frontend-preview/verification。CI 已配置生成并归档图形界面证据，但尚未触发远端运行。

## 选取的界面证据

以下图片均来自本轮合成数据验收。

![首页](screenshots/frontend-2026-12-20/home.png)

![限定联系人后的管家草稿](screenshots/frontend-2026-12-20/agent.png)

![日记](screenshots/frontend-2026-12-20/diary.png)

![深色聊天](screenshots/frontend-2026-12-20/chat-dark.png)

![底部导航与窄窗口](screenshots/frontend-2026-12-20/dock-small.png)

![独立提醒窗](screenshots/frontend-2026-12-20/reminder.png)

## 当前限制

- 参考项目中的在线桌宠库、完整 MCP 客户端管理、插件运行时、多个长期分身和语音合成仍未实现。
- 日记自动生成目前需要准备提问、确认发送、审阅和保存。SVG 导出包含当前正文，没有定时生成、字体包和水印设置。
- 笔记是本机明文文件，不会自动合并多个进程对同一文件的修改。Ctrl+L 只遮挡显示，没有密码验证。
- 提醒只在 Mosu 运行时生效。后台微信通道与沙盒分开配置，此次前端验收未测试真实收发。
- 发布包仍沿用 2.0.0-alpha.6 的基础版本号，以源码提交区分本次开发预览。已在独立 PREFIX 安装预览副本，未推送 GitHub、发布 Release 或覆盖日常安装。
