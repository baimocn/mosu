# mosu 通用密钥方案（Linux / passphrase 模式）改造设计

> 状态：设计完成，待「取 Linux passphrase 成功」后实施并推送到 github.com/baimocn/mosu。
> 原则：最小侵入、向后兼容（现有 Windows `keyHex` 流程零改动）、凭据不落日志、全程可审计。

## 背景

微信 4.1.10.31+ 内存里只保留 32 字节 passphrase（登录时现算，每台设备/每次登录不同）；
每个 DB 的真实 key = `PBKDF2-HMAC-SHA512(passphrase, per-DB salt, 256000, 32)`，
页 1 HMAC-SHA512 验证。mosu 现状：
- `core/sqlcipher4.py`：已实现 password → enc_key 派生 + 页 1 HMAC 校验（**正好就是 passphrase 模式**）。
- `core/dataset.py`：`load_key_hex()` 只认 64 位 hex `keyHex`（这是派生后的 enc_key，仅适用于 Windows 旧版）。
- `core/keyfinder.py`：Windows 专用（XOR 掩码 + ReadProcessMemory），Linux 返回 PLATFORM_UNSUPPORTED。
- `~/.mosu/config.json` 的 account 只有 `keyHex`（32 字节 hex）。

## 改造内容（4 处，均为新增/可选字段）

### 1. config 增加 `passphraseHex`（可选，与 `keyHex` 并存）
`accounts[wxid]` 新增字段：
- `keyMode`: `"enc-key"`（默认，旧行为）/ `"passphrase"`（新）
- `passphraseHex`: 64 位 hex（32 字节 passphrase，0600 文件，CLI 输出打码）
- 兼容：`load_key_hex()` 保持原样；新增 `load_passphrase_hex()`；`Dataset.__init__` 按 `keyMode` 选分支。

### 2. Dataset 支持 passphrase 模式
- 新增 `self.passphrase`（bytes）与 `self.key_mode`。
- `_enc_key(snap, rel)`：enc-key 模式沿用 salt 派生逻辑（实际当前实现是从 `keyHex` 当 password 派生——
  需在测试阶段确认语义；passphrase 模式明确为 `derive_enc_key(passphrase, salt)`）。
- **每个库用各自的 salt**：passphrase 模式下 `_enc_key` 必须按 rel 读对应库首 16 字节 salt，
  不能用单一 enc_key 复用（这是与 enc-key 模式的核心差异）。
- `status`/`messages`/`sessions` 等所有入口无需改动（它们只调 `plain(rel)`）。

### 3. CLI 新增 `mosu key set-passphrase <hex>`
- 写 `passphraseHex` + `keyMode=passphrase` 到当前账号（复用 `cmd_key` 的 set 分支结构）。
- 写入前用 `verify_password(passphrase, <db>)` 做页 1 HMAC 验真；失败拒绝写入。
- stdout 只显示打码值（沿用 `k[:8] + '*'*48 + k[-8:]`）。

### 4. 新增 `core/linux_key.py` —— 通用 passphrase 获取（**调用开源工具，不重写**）
- 不自行实现 ptrace/gdb；作为适配层：
  - `from_chatlog_keeper()`: 读 `~/.local/share/chatlog-keeper/secrets/` 的缓存 key（用户先用
    `chatlog-keeper extract-key --method active` 抓一次；见本项目文档）。
  - `from_env()`: 读 `MOSU_WECHAT_PASSPHRASE`（用户手动提供）。
  - `derive_per_db(passphrase, db_paths)`: 逐库派生 + HMAC 验真，返回 `{rel: ok}`。
- CLI 增加 `mosu key import-passphrase --from chatlog-keeper|env`，验真后写入 config。
- **不内置**任何绕过/破解算法；mosu 本身仍是"本地解密 + 导出"工具，密钥来源由用户用开源工具或环境变量提供。

## 平台与版本适配表（README 增补）

| 微信版本 | 平台 | key 形态 | mosu 模式 |
|---|---|---|---|
| ≤4.1.12 | Windows/Linux | 明文 key（内存可扫） | `enc-key`（现有）|
| 4.1.13+ | Windows/Linux | 32B passphrase（登录现算） | `passphrase`（新增）|
| 任意 | 任意 | 用户手动提供 | `MOSU_KEY_HEX` / `MOSU_WECHAT_PASSPHRASE` |

注明：passphrase 抓取请用开源工具 `chatlog-keeper`（Yama=1 非 root 可用）或 `wxextract`；
mosu 只负责"用 passphrase 解密"，不负责"从进程取 passphrase"。

## 测试（本地可全部离线完成，无需真实微信 key）

1. **合成夹具**：构造已知 passphrase + salt + 页 1（用 `hashlib.pbkdf2_hmac` + HMAC 自算），
   验证 `derive_per_db` 对正确 passphrase 返回 True、错误返回 False。
2. **回归**：现有 Windows `keyHex` 流程（用 11-15 语料对应的库快照）保持 0 差异。
3. **CLI**：`key set-passphrase` 打码输出、错误 key 拒绝写入。
4. **实机**：用户取到 Linux passphrase 后，`status` 期望 `keyValid=True`、会话数 >201。

## 推送步骤（取钥成功后才执行）

1. 在 Linux 以原仓库为源重新 clone（`git clone https://github.com/baimocn/mosu.git`），
   配置 `user.name/email` 与本机一致（Mingsheng Fu / 2630647415@qq.com）。
2. 认证：使用已验证可用的 `~/.ssh/id_rsa_mosu_push`（`ssh -T git@github.com` 已通过），
   remote 改 `git@github.com:baimocn/mosu.git`。
3. 新建分支 `feat/linux-passphrase-key`，提交上述 4 处改动 + 测试 + README 更新。
4. 本地全部测试通过后 `git push origin feat/linux-passphrase-key`。
5. **是否开 PR / 合并 main：再问用户**（合并 main 是更大范围对外动作，需单独确认）。

## 当前状态

- ✅ 设计定稿；✅ SSH 推送通道已验证可用；✅ 工具已克隆装好。
- ✅ Linux passphrase 已取到并验真（23/23 库通过），`mosu status` 返回 `keyValid=True`。
- ✅ 代码已实现：`core/linux_key.py`（只读适配层）、`core/dataset.py` 兜底链、`cli/mosu.py key import-passphrase`。
- ✅ 已提交并推送分支 `feat/linux-passphrase-key`（`651b4be` passphrase 导入、`b25cc34` 跨平台表情 seed、`b0cb2b3` 文档同步）。
- ✅ 2026-12-03 经用户授权开 PR 并 squash 合并入 `main`：PR [#1](https://github.com/baimocn/mosu/pull/1)，合并提交 `c54fd0e`。
