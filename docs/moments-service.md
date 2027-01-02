# Linux 朋友圈后台归档

服务仅处理本地微信已同步的朋友圈数据，不启动或操作微信，无法保证每条动态都能同步。请先在 Mosu 配置微信数据源，完成首次同步，并开启自动同步和朋友圈媒体下载。

## 安装

使用 Linux 发行包时，解压后在包目录执行 `sh install.sh`。配置好微信并同步后，按需运行 `bash install-moments-service.sh`。可选读取器使用 `bash install-moments-reader.sh` 安装。

从源码安装时，在仓库根目录执行以下命令。若已安装桌面版，先备份原程序。安装脚本会启用并启动当前用户的 systemd 服务。

```bash
(cd crates/mosu-gui/web && pnpm install --frozen-lockfile && pnpm run build)
cargo build --release --locked -p mosu-desktop-core --bin mosu-moments -p mosu-gui --bin mosu-gui
install -Dm755 target/release/mosu-gui "$HOME/.local/bin/mosu-gui"
bash packaging/linux/install-moments-service.sh
```

可选的本地媒体读取器通过 `bash packaging/linux/install-moments-reader.sh` 安装，脚本会下载并校验固定版本，也可传入已下载的归档包。视频转换依赖 FFmpeg。

## 使用

- 服务随 systemd 用户管理器启动。未启用 linger 的系统通常在登录后启动。桌面端运行时优先接管同步，完全退出后后台接手。桌面临时隐私锁随进程退出结束。
- 关闭自动同步后，仅处理已入库媒体。关闭媒体下载后，后台暂停采集。已开始的任务可能完成。
- 用 `systemctl --user status mosu-moments` 查看进程，用 `~/.local/bin/mosu-moments --status` 查看最近一次检查。报告约每五分钟更新，先确认 checked_at。source_modified 为主库及 WAL 最新写入时间，latest_post 为索引内最新动态发布时间。source_quiet_24h 仅代表源文件静默。missing 包含等待重试或源更新的媒体。
- `~/.local/bin/mosu-moments --history` 显示最近 100 个历史版本，可追加一个动态 ID。首次启用后，正文、互动和媒体关联等发生变化时保存旧记录。历史引用原文件，不能替代备份。命令输出含私人内容。
- 配置、索引和媒体默认位于 `~/.mosu`。请保护本机文件和备份。停用服务可执行 `systemctl --user disable --now mosu-moments`，桌面端仍使用应用内开关。
