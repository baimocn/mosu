已完成独立测试环境准备（全程仅临时目录+合成数据，未编译、未安装系统、未改用户配置、未操作真实桌面/真实模型、未提交 git）。

## 1. X11 / 输入法测试台

根目录：`/tmp/mosu-ime-testbed`（包在 `pkgs/`，解包前缀在 `prefix/usr/bin`）

能力检查结果：

| 组件 | 状态 |
|---|---|
| Xvfb / xvfb-run / xauth | **原本缺失，已临时补齐**（解包 Arch 官方 `xorg-server-xvfb-26.1.0-4` + `xorg-xauth-1.1.5`） |
| xdotool、xprop、xclip | 系统已装 OK |
| fcitx5 + 拼音（fcitx5-chinese-addons）、fcitx5-remote | 系统已装 OK |
| 截图 import/magick/scrot | OK（脚本用 `import`） |
| dbus-run-session / dbus-update-activation-environment | OK |
| wmctrl、gnome-screenshot | 缺失，但脚本未使用，非必须 |

依赖缺口：只有 **Xvfb 系**（Xvfb/xvfb-run/xauth），已用解包前缀补齐，未全局安装。`DISPLAY` 未设置不等于不可行——由 Xvfb 提供隔离显示号。

实际验证（合成、无真实桌面）：`bin/ime-selftest.sh` 在 `dbus-run-session`+Xvfb+独立 XDG/fcitx profile 下，用合成 xterm 客户端经 xdotool 输入 `nihao`→空格→收到 **“你好”**，`XIM_SERVERS=@server=fcitx`、`fcitx5-remote -s pinyin` 均 OK，截图 `evidence/selftest/screens/pinyin-preedit.png`，**PASS**。用户现有 fcitx5 进程未受影响。

说明：仓库 `verify-ime-x11.sh` 完整 E2E 需要**已构建的 GUI 二进制**（`MOSU_IME_BIN`），按约束不编译，故以 xterm 合成等价链路证明环境就绪。有二进制后执行：
```bash
/tmp/mosu-ime-testbed/bin/run-verify-ime-x11.sh /abs/path/to/mosu-gui-binary
```
（包装脚本把 `prefix/usr/bin` 加入 PATH，再原样调用仓库脚本；细节见 `/tmp/mosu-ime-testbed/ENVIRONMENT.md`）

## 2. GUI 配置接口 + 临时测试配置模板

已读 `crates/mosu-gui/src/backend.rs` 的 `GuiConfig`/`GuiLlmConfig`（`$MOSU_HOME/config.json` 的 `llm` 段）。

- 合成 MOSU_HOME：`/tmp/mosu-im-testhome`（全新空目录）
- 模板：`/tmp/mosu-im-testhome/config.template.json`（同时已生成 `config.json` 副本）
- 字段说明：`/tmp/mosu-im-testhome/FILL-FIELDS.md`
- 已填：`base_url=http://127.0.0.1:3008/v1`，`model` 及各角色模型=`sn-kimi-k3-1-pro`，`protocol=open_ai_chat`；`api_key` 留空（唯一需编排模型注入的机密，仅从编排侧自有来源填写，勿读真实凭据）。

使用方式：编排模型把 `llm.api_key` 注入后，启动被测 GUI 时设 `MOSU_HOME=/tmp/mosu-im-testhome`，`ai.db` 会自动建库（合成数据），不访问真实模型、不指向真实库。

## 交付路径汇总
- 环境说明：`/tmp/mosu-ime-testbed/ENVIRONMENT.md`
- 自检脚本/证据：`/tmp/mosu-ime-testbed/bin/ime-selftest.sh`、`/tmp/mosu-ime-testbed/evidence/selftest/`
- E2E 包装：`/tmp/mosu-ime-testbed/bin/run-verify-ime-x11.sh`
- 测试配置：`/tmp/mosu-im-testhome/{config.template.json,config.json,FILL-FIELDS.md}`

未改动仓库任何产品代码/文档，未启动编译或测试。