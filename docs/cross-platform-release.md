# 三端构建与发行

三端共用 Rust/Iced 界面，使用系统中文字体与原生窗口。MOSU_HOME 可指定整套数据目录。没有设置时使用用户目录下的 .mosu。Windows 兼容 USERPROFILE，macOS 与 Linux 使用 HOME。

CI 分别在 Ubuntu 24.04、Windows 2022、macOS 15 Apple Silicon 和 macOS 15 Intel 上构建。各平台运行工作区测试，构建 Release 二进制并打包。Windows 和 macOS 额外执行隔离样例启动检查。此检查确认程序存活和工作区初始化，不包含输入法、媒体与真实微信的人工验收。

| 平台 | 发行文件 | 使用方式 |
| --- | --- | --- |
| Linux x64 | tar.gz | 解压后运行 mosu-gui，或运行 install.sh 安装到用户目录 |
| Windows x64 | zip | 解压后运行 mosu-gui.exe，Install.ps1 可安装到当前用户目录并添加开始菜单快捷方式 |
| macOS Apple Silicon | aarch64.zip | 解压后将 Mosu.app 拖到 Applications |
| macOS Intel | x86_64.zip | 使用对应 Intel 包，将 Mosu.app 拖到 Applications |

各包包含 CLI、BUILD-INFO 和 SHA-256 校验文件。run-preview 脚本默认在包旁建立样例目录，已有 MOSU_HOME 环境变量时尊重该变量。

Windows x64 的 C 运行库静态链接，并在打包时检查可执行文件的依赖。Windows 程序尚无 Authenticode 签名。macOS 包使用临时签名，尚未进行 Apple Developer ID 签名与公证。系统可能提示来源未验证。请从项目 Release 下载并核对校验值。发布说明记录每次 CI 结果及已知限制，不能仅凭同一套源代码宣称三端已完成人工验收。
