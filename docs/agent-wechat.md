# 个人微信后台回复

适用于带有 `mosu-cli wechat agent` 的开发构建。需要另外安装 [Agent WeChat 4.12.0](https://github.com/thisnick/agent-wechat/releases/tag/v4.12.0) 的 `wx`。本文以 Linux、Bash、jq 和本机独立测试账号为例。已有的 iLink、聊天索引、IM 管家任务与此通道分别运行。

**先确认登录能否共存。** 本机曾出现 Agent WeChat 从在线变为需要重新认证的情况，原因未确定。同一微信账号能否在官方桌面端与 Agent WeChat 持续同时在线仍需验证。若两端互相挤下线，停止测试，保留日常官方客户端，改用独立账号或仅使用本地预演。单独的进程和数据目录只隔离本地文件，无法改变微信服务端的设备会话限制。

## 1. 建立独立连接

首次使用时运行 `mosu-cli wechat agent init`。它只创建本地配置模板，已有配置不会被覆盖。下文以默认 `~/.mosu` 为例。修改 `MOSU_HOME` 时，GUI、命令行和后台服务应使用同一目录。

在一个终端让 `wx` 使用独立目录。无需读取官方微信的数据文件，不要加 `--official`。示例从一个全新目录开始，已有测试实例可沿用原来的端口和数据目录。

```bash
umask 077
mkdir -p "$HOME/.local/state/mosu/wx-test"
wx --data-dir "$HOME/.local/state/mosu/wx-test" --listen 127.0.0.1:6174 serve
```

在第二个终端登录测试号，保持第一个终端运行。已有账号槽可跳过创建。

```bash
set -o pipefail
umask 077
hub=(wx --data-dir "$HOME/.local/state/mosu/wx-test" --server http://127.0.0.1:6174)
"${hub[@]}" accounts create --alias test
"${hub[@]}" --account test auth login
"${hub[@]}" --json --account test accounts status |
  jq '{id, ownUsername, authenticated, connection}'
```

将返回的 `id`、`ownUsername` 分别写入 `~/.mosu/agent-wechat/config.json` 的 `account_id`、`own_username`，同时核对 `port`。两者均要精确匹配，不接受别名或昵称代替。

给该账号单独创建只读令牌。新令牌仅显示一次，下面的函数直接写入私有文件。Mosu 不需要管理员令牌。创建命令若中途中断，先用 `"${hub[@]}" tokens list` 核对，避免重复创建。

```bash
channel="$HOME/.mosu/agent-wechat"
account=$(jq -er '.account_id | select(length > 0)' "$channel/config.json")
save_channel_token() {
    local temp
    temp=$(mktemp "$channel/.token.XXXXXX") || return 1
    if "${hub[@]}" --json tokens create mosu --accounts "$account" --scopes read "$@" |
        jq -er '.token | strings | select(length > 0)' > "$temp"
    then
        mv "$temp" "$channel/token"
    else
        rm -f "$temp"
        return 1
    fi
}
save_channel_token
chmod 600 "$channel"/{config.json,token}
```

## 2. 只读观察同号在线

```bash
mosu-cli wechat agent observe --seconds 300
```

这个命令每三秒读取一次绑定账号的状态。它不拉取聊天、不调用模型、不代为登录，首次失败时停止并显示时间。用 `--seconds 0` 可只查一次。观察期间在隔离的官方微信窗口用**同一个测试号**登录，人工确认官方端未退出并仍可操作。不要切换日常账号，也不要让两个客户端共享资料目录。

返回的 `agent_online_samples` 仅代表 Agent WeChat 的在线采样。命令无法读取官方端状态，因此 `official_client_verified` 始终为 false。若没有可用的官方测试窗口，将共存结论保留为待测。掉线、续登被拒或反复要求扫码时停止，避免两边反复登录。

## 3. 配置接收范围与预演

从已建立的测试会话中找出准确的 ID。下面的命令仅显示名称、类型、ID，重名时先在测试账号上核实。群聊和私聊可只配置一种。

```bash
"${hub[@]}" --json --account "$account" chats list --limit 100 |
  jq '.items[] | {id, kind, displayName}'
```

示例配置中的账号、联系人、群和模型地址都需要换成自己的值。令牌单独存放，配置文件不要填密钥。Mosu 使用已有 `config.json` 的 `llm` 配置或 `MOSU_LLM_BASE_URL`、`MOSU_LLM_API_KEY`、`MOSU_LLM_MODEL` 等环境变量。模型须支持 OpenAI Chat Completions。通道的 `model_endpoint` 要与当前模型地址一致，支持 HTTPS 和本机 HTTP。

```json
{
  "port": 6174,
  "account_id": "account-example",
  "own_username": "wxid_test",
  "direct_ids": ["wxid_friend"],
  "group_ids": ["123456@chatroom"],
  "allow_send": false,
  "persona": "listener",
  "model_endpoint": "http://127.0.0.1:3008/v1",
  "max_age_secs": 90,
  "cooldown_secs": 30,
  "max_per_hour": 20
}
```

```bash
mosu-cli wechat agent check
mosu-cli wechat agent run --show-preview
```

`check` 检查绑定账号、配置的每个会话和事件读取，并核对模型配置。它不探测模型响应或发送权限。预演**会将通过筛选的文字提供给所选模型**，可选本地模型。仅在交互终端加 `--show-preview` 才显示草稿。普通 `run` 仅输出状态和计数。首次运行定位到事件队尾，启动后再发送测试文字。退出用 Ctrl+C。

只接收名单内的新鲜、实时、入站纯文字，最多 4096 字节。群聊必须包含可验证的本人提及且未提及所有人。系统、本人、补拉、图片、撤回和未知提及均跳过。仅处理仍为会话最新一条的消息，若生成过程中已有更新或人工接管便放弃。默认同一会话 30 秒冷却，所有会话一小时合计最多进入生成 20 次，预演和失败尝试也计入。模型的风格检查不能保证内容正确，请从测试对象开始。

## 4. 明确启用实发和后台运行

确认预演结果、发件身份与对话对象后，停止原进程，在上面的第二个终端运行 `save_channel_token --scopes send` 换成只含该账号 read、send 权限的新令牌。用 `wx tokens list` 和 `wx tokens revoke` 管理不再需要的旧令牌。把通道配置的 `allow_send` 改为 true，再显式运行 `mosu-cli wechat agent run --send`。缺任一开关均不会对外发送。更换配置或令牌后重启进程。

后台运行采用用户级 systemd。保持 `wx serve` 在线，或使用其独立的服务管理。下列模板只管理 Mosu，不自动打开或重新登录微信。默认使用 `~/.local/bin/mosu-cli` 和 `~/.mosu`，包内模板位于解压根目录，源码模板位于 `packaging/linux/`。安装后先用预演模式核对。

```bash
install -Dm644 mosu-agent-wechat.service "$HOME/.config/systemd/user/mosu-agent-wechat.service"
systemctl --user daemon-reload
systemctl --user start mosu-agent-wechat.service
mosu-cli -f json wechat agent status
journalctl --user -u mosu-agent-wechat.service -n 20
```

若确定启用后台实发，在已安装的 unit 的 `ExecStart` 末尾添加 `--send`，然后执行 `systemctl --user daemon-reload` 和 `systemctl --user restart mosu-agent-wechat.service`。主配置文件比临时终端环境变量更适合后台运行。模板不内置账号或密钥。退出 GUI 不会停止后台进程。

| 操作 | 效果 |
| --- | --- |
| “分身与通道”页面，或 `mosu-cli wechat agent status` | 显示处理进程心跳、最近状态和累计计数。心跳超过 90 秒视为未运行 |
| `mosu-cli wechat agent pause` | 跨重启暂停新处理。已经提交的请求无法撤回 |
| `mosu-cli wechat agent resume` | 恢复后跳到队尾，不追发暂停期间的消息。不会启动服务 |
| `systemctl --user stop mosu-agent-wechat.service` | 仅停止 Mosu 回复进程。若曾设置登录自启，可用 disable --now 关闭 |
| `mosu-cli wechat agent run --once` | 预演最多一页。首次只建立游标，适合诊断 |

## 5. 故障与数据边界

- 微信离线、令牌失效、身份不符、配置变化时停止处理。在线恢复后仍执行新鲜度和最新消息检查。切换模式、改配置、恢复暂停或游标过期后重新定位队尾。
- 以原会话 ID 为唯一发送目的地。发送前再次核对账号、原文、最新消息和暂停状态。最后一次检查与服务接收之间仍有短暂竞态，无法完全排除人工与自动回复同时到达。
- 一个目录只允许运行一个处理进程。生成前落盘记录尝试，发送前保存幂等键。失败或进程中断可能漏回一条。已提交请求仅按原键查询，绝不自动再发。queued 和 submitting 等待确认，accepted 代表微信接受，不代表对方已读。
- 结果未知会阻止后续发送。先查看微信和 `wx messages sends` 的实际结果，确认无需补发后停止服务，执行 `mosu-cli wechat agent acknowledge-review`，然后再启动。此命令清除本地待核对标记并跳过积压，无法取消已经提交给微信的请求。
- 会话历史仅在进程内保留，按会话和发言人隔离，最多取最近四轮已接受的对话，全进程最多保存 64 轮。重启后不恢复正文。分身没有查库和执行工具的权限。Mosu 通道目录保存配置、令牌、心跳、暂停标记、消息与会话标识、游标及计数。不要分享这个目录。Agent WeChat 自身的聊天存储和模型提供方的留存策略另计。

## 验收与接口依据

离线回归使用 `cargo test --workspace --locked`，构建后执行 `python3 packaging/linux/verify-agent-wechat.py target/release/mosu-cli`。脚本使用临时目录、模拟微信和模拟模型，运行真实 CLI 进程。它不能证明平台送达或同号共存。

实机需独立验证双方在线、私聊收发、群内普通消息无回复、明确 @ 本人只回复一次、关闭 GUI 后仍可收发和人工接管。每次测试间隔须超过冷却期，使用经确认的测试账号、联系人及测试群。收件端要独立确认发件人身份和实际到达次数。

适配依据为 [4.12.0 的事件目录](https://github.com/thisnick/agent-wechat/blob/v4.12.0/interfaces/http/events.txt)、[请求与响应定义](https://github.com/thisnick/agent-wechat/blob/v4.12.0/interfaces/http/openapi.json)和 [HTTP 接入说明](https://thisnick.github.io/agent-wechat/api/overview/)。升级 wx 后需重验身份、群提及、事件游标及回执。
