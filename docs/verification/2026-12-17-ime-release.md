# Linux 输入法修复与 alpha.6 发布验证

2026-12-17 · PR #3 · Iced 0.14。

GUI 使用 Iced 0.14 的原生输入法事件；兼容层保留既有启动、焦点和控件调用接口。
搜索控件回归测试覆盖拼音预编辑与中文提交，预编辑不改变应用搜索内容，选字提交后才发布内容变更。

## 自动检查

GitHub 的旧 Python 工作流已迁移为 `.github/workflows/ci.yml` 中的 Rust CI：

- GUI 和兼容层格式检查；其他 crate 的历史格式差异留待单独处理。
- 工作区 Clippy（禁止警告）、锁定依赖的工作区测试、GUI/CLI release 构建。
- 使用 release GUI 在独立 Xvfb、D-Bus 和 Fcitx5 配置中检查真实拼音输入。
- 打包、校验 SHA-256、在临时前缀安装、回读 CLI 版本、比较 GUI 字节及校验桌面入口。
- 上传 Linux 发行包、校验文件与输入法截图/日志。

四个依赖真实索引/媒体的测试已显式标记为 ignored。运行它们需要配置
`MOSU_REAL_INDEX_DB` 及数据源/媒体配置，然后显式使用 `cargo test -p mosu-gui -- --ignored`。
默认测试输出不会再把缺少真实数据而提前返回的测试计作通过。

## 本机独立验收与复现

PR 初始提交 `ef7145c3bd18e2500ecccd899c3e24ff7ddf6ce5` 已通过独立编译、
119 项有效测试、Clippy、格式检查和原生 X11 输入验证。
Fcitx5 5.1.23 中，键入 `nihao` 出现候选并提交“你好”；`zhongwen` 提交“中文”；
中英切换得到“中文 Rust123测试”；`Ctrl+K` 聚焦命令框后输入“设置”可正确跳转。

从仓库根目录复现：

```bash
cargo test --workspace --locked
cargo fmt -p mosu-gui -p mosu-iced-compat -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo build --release --locked -p mosu-gui -p mosu-cli
bash packaging/linux/verify-ime-x11.sh target/release/mosu-gui /tmp/mosu-ime-evidence
bash packaging/linux/package.sh
```

X11 输入测试需要 Xvfb、xprop、xdotool、xclip、ImageMagick、D-Bus、Fcitx5 拼音模块和中文字体，
完整依赖安装命令在 CI 工作流中。脚本新建空归档和输入法配置，所有输入及截图均来自合成内容。

发行包仅收录 GUI/CLI、安装器、图标、许可证、公开文档和 `BUILD-INFO.txt`；
后者记录构建源提交。安装器通过同目录原子重命名替换二进制，支持应用运行时升级；
已经运行的旧进程需要退出后重新打开，才能使用新版本。

## 验证边界

原生输入验证覆盖 Linux X11/XIM。Wayland 候选位置与焦点切换、Windows/macOS 输入法、
真实聊天数据和真实模型调用未由这套测试验证。正式运行状态和发行附件以 PR 的最新
GitHub Actions 结果及 Releases 为准：

- [PR #3](https://github.com/baimocn/mosu/pull/3)
- [Rust CI](https://github.com/baimocn/mosu/actions/workflows/ci.yml)
- [GitHub Releases](https://github.com/baimocn/mosu/releases)
