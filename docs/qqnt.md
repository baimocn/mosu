# QQ NT 数据库结构（已验证部分）

> 本文件只写**能给出出处、已核过**的事实。推导式、表结构这类还没钉死的
> 一概标「未验证」，不拿猜测填坑——上一轮把「可见头里的 hex 当密钥」
> 就是这种坑，代价是整条链路白跑。

## 一、文件布局

QQ NT（桌面 9.9.x 与移动端 NTQQ 共用）的消息库 `nt_msg.db` 不是裸 SQLCipher，
而是在前面压了 **1024 字节私有头**：

```
offset 0x000   ASCII "SQLite header 3\0"      ← 注意不是 "SQLite format 3"
offset 0x020   ASCII "QQ_NT DB" 标记 + 元数据 + 一段 hex（key_meta）
offset 0x100   之后补零，直到 0x400
offset 0x400   SQLCipher 数据流起点；其前 16 字节才是真正的 salt
```

两个常见误判：

1. **可见头里的 hex 不是密钥**。那是 `key_meta`（数据库标识），
   真正的口令是客户端登录时持有的 16 字符串（或 `x'<64hex><32hex>'` raw 形态）。
2. **文件魔数被改过**。用 `SQLite format 3` 去 grep 永远匹配不到，
   所以判断一个文件是不是 QQ NT 库，要看 `SQLite header 3` + `QQ_NT DB`。

## 二、加密参数（page 1 HMAC 反推，非猜测）

| 参数 | 值 |
|---|---|
| page_size | 4096 |
| reserve | 48（IV 16 + HMAC 20 + 12 字节对齐填充） |
| KDF | PBKDF2-**HMAC-SHA512**，**4000** 轮 |
| 页认证 | **HMAC-SHA1**，20 字节 |
| 页加密 | AES-256-CBC，逐页独立 IV |
| MAC 覆盖 | `ciphertext ‖ iv ‖ uint32(pgno)` |
| mac_key | `PBKDF2-HMAC-SHA512(enc_key, salt XOR 0x3a, 2, 32)` |

与微信 PC 的差别是两处，而且撞上就必然全错：

| 项 | QQ NT | 微信 PC 4.x |
|---|---|---|
| 外壳头 | 1024 字节 | 无 |
| KDF 轮数 | 4000 | 256000 |
| 页 MAC | HMAC-SHA1 | HMAC-SHA512 |
| reserve | 48 | 80 |

改一处不改另一处，症状都是「页 1 HMAC 直接不过」，看不出是哪一项错——
所以 `core/sqlcipher` 把整组参数当**一个整体**（`CipherSpec`）传，不做逐项开关。

## 三、页布局

```
page 1 : [0:16] salt | [16:4048] 密文 | [4048:4064] IV | [4064:4084] HMAC | 填充
page N : [0:4048] 密文 | [4048:4064] IV | [4064:4084] HMAC | 填充
```

解密时把 `SQLite format 3\0` 补回页 1 开头（它的位置被 salt 占了），
因此明文第 1 页的 `[16:18]` 就是页大小字段——这也成了「key 对不对」的第二道判据。

## 四、WAL 与 `login.db`

- QQ 运行时会保留 `nt_msg.db-wal`。只解主库会漏掉最近一个检查点之后的
  消息和登录状态，因此 `unlock` 现在会：
  1. 逐页解密主库到独立 `.part`；
  2. 校验 WAL 头、帧 checksum、页 HMAC；
  3. 在临时明文副本上让 SQLite `wal_checkpoint(TRUNCATE)`；
  4. 切回 `journal_mode=DELETE`，输出单个自包含 SQLite 文件。
- WAL 帧若来自正在写入的 QQ、checksum 不完整，则保留主库最后检查点，
  并在 `UnlockReport.wal_warning` 中明确报告，不静默丢数据。
- 全局 `login.db`（`~/.config/QQ/global/nt_db/login.db`）使用客户端内置的
  固定预登录口令 `BD156D6710D54D8782F4`，可在纯磁盘只读条件下解密。
  `mosu-source-qqnt` 会读取其中账号 UID/昵称/`nt_qq_*` 实例映射，并用
  同一套 WAL 合并逻辑。

## 五、口令边界（重要）

QQ NT 主库的 16 字节口令**不在磁盘上**：

- 头部 field2 的 128 hex 是 `key_meta`，只能向服务器换 key，不能离线推导；
- 客户端把主库 key 保存在已登录进程内存中；
- `mosu` 遵守“零进程干涉、纯磁盘只读”，不注入、不 Hook、不读进程内存。

因此主库真机解密必须由外部提供口令之一：

```bash
# CLI 参数
mosu qq unlock nt_msg.db --key '<16字符口令>' --out nt_msg_plain.db

# 或环境变量
MOSU_QQNT_KEY='<16字符口令>' mosu qq unlock nt_msg.db --out nt_msg_plain.db

# 或 config.json
{ "qqnt_db_path": "...", "qqnt_key": "<16字符口令>" }
```

`--key` 接受三种写法：16 字符口令、64 位 hex raw key、`x'<64hex><32hex>'`。
GUI 的“数据接入 → QQ NT”也有密钥输入框，等价于 `qqnt_key`。

## 六、真机表结构适配状态

已按公开验证的 QQ NT 数值列结构接入：

| 列 | 用途 |
|---|---|
| `40001` | 消息 ID |
| `40011` | 外层消息类型 |
| `40013` | 方向：0 收到、1/2 自己、3 系统 |
| `40020` | 发送者 NT UID |
| `40021` | 会话对象：私聊 peer UID / 群号字符串 |
| `40027` | 本地会话键（有索引，用于定向取消息） |
| `40030` | 私聊对象 QQ / 群号 |
| `40033` | 发送者 QQ |
| `40050` | 发送时间（Unix 秒） |
| `40090` | 群名片 |
| `40093` | 默认昵称 |
| `40800` | Protobuf 消息体 |

群聊分页改为先按 `40027` 定向过滤，再用 `40050/40001` 排序，避免按会话
反复全表扫描。

2026-12-14 已完成本机真机验收：

- `nt_msg.db`：120,682 页、0 HMAC 失配、27 个 WAL 帧；
- `c2c_msg_table` 6,491 行、`group_msg_table` 361k 行；
- `profile_info.db` / `group_info.db` 已解密并接入备注、群名、群名片；
- 统一索引：约 368k 条 QQ 消息、280 个 QQ 会话；
- 空 `sender_name`、裸 UID、XML 泄露、图片传输 token 泄露均为 0；
- 真实 QQ 图片解析至少 3 张本地图片成功，未下载项安全返回 `NotFound`；
- 真实索引随机 10 个微信 + 10 个 QQ 会话，每会话两页各 200 条，顺序正确且无重复。

## 七、命令速查

```bash
mosu qq locate                      # 自动找 nt_msg.db
mosu qq info  nt_msg.db             # 只打印头/参数/salt，不解密
mosu qq verify nt_msg.db --key <口令>   # 只验 key
mosu qq unlock nt_msg.db --key <口令> --out nt_msg_plain.db
```
