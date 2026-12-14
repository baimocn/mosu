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

## 四、还没验证的

- **移动端 rand → db_key 推导**：头部 `QQ_NT DB` 之后有个 8 字符随机串
  （如 `Z68aUxXX`），公开资料说它参与密钥推导，但具体式子未钉死，
  本仓库脚本目前**不接受**移动端库。
- **表结构**：`nt_msg.db` 里会话/消息/发送者/群的表名与字段，
  未做侦察，所以 `mosu qq sessions/messages` 没写。
- **口令取证**：桌面端 16 字符口令在进程内存里的定位方式未实现，
  当前只支持手动 `--key`。

## 五、命令速查

```bash
mosu qq locate                      # 自动找 nt_msg.db
mosu qq info  nt_msg.db             # 只打印头/参数/salt，不解密
mosu qq verify nt_msg.db --key <口令>   # 只验 key
mosu qq unlock nt_msg.db --key <口令> --out nt_msg_plain.db
```

`--key` 接受三种写法：16 字符口令、64 位 hex、`x'<64hex><32hex>'`。
