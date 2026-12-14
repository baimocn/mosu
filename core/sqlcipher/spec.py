# -*- coding: utf-8 -*-
"""SQLCipher 参数表。

一页密文的通用布局（iv_off = page_size - reserve）：

    第 1 页：[0:16] salt | [16:iv_off] 密文 | [iv_off:iv_off+16] IV | [mac_off:mac_off+mac_len] MAC | padding
    第 N 页：[0:iv_off] 密文 | [iv_off:iv_off+16] IV | [mac_off:...] MAC | padding

各家只是 reserve / KDF 迭代次数 / 摘要算法不同，外加有的产品在整库前面
套一层自家文件头（QQ NT 是 1024 字节），因此 header_len 也要进参数表。
"""
from dataclasses import dataclass

_DIGEST_SIZES = {"sha1": 20, "sha256": 32, "sha512": 64}


@dataclass(frozen=True)
class CipherSpec:
    """一套 SQLCipher 参数。不可变，可安全跨线程共享。"""

    name: str
    page_size: int
    reserve: int
    kdf_iter: int
    kdf_hash: str
    mac_hash: str
    header_len: int = 0        # 整库前置的私有文件头长度（微信 0 / QQ NT 1024）
    mac_key_len: int = 32      # mac_key 的派生长度（两家实测都是 32）

    # ---- 派生偏移 ----
    @property
    def iv_off(self) -> int:
        return self.page_size - self.reserve

    @property
    def mac_off(self) -> int:
        return self.iv_off + 16

    @property
    def mac_len(self) -> int:
        return _DIGEST_SIZES[self.mac_hash]

    @property
    def data_end(self) -> int:
        """密文终点，等于 IV 起点。老代码里的 DATA_END。"""
        return self.iv_off

    @property
    def salt_off(self) -> int:
        """salt 在文件里的偏移：微信在 0，QQ NT 在 1024。"""
        return self.header_len

    def as_dict(self) -> dict:
        return {
            "name": self.name, "page_size": self.page_size, "reserve": self.reserve,
            "kdf_iter": self.kdf_iter, "kdf_hash": self.kdf_hash,
            "mac_hash": self.mac_hash, "header_len": self.header_len,
            "iv_off": self.iv_off, "mac_off": self.mac_off, "mac_len": self.mac_len,
        }


# 微信 PC 4.x（core/sqlcipher4.py 的历史参数，一行都不能变）
WECHAT_PC = CipherSpec(
    name="wechat-pc-4.x",
    page_size=4096, reserve=80,
    kdf_iter=256000, kdf_hash="sha512", mac_hash="sha512",
)

# QQ NT（桌面 9.9.x 与移动端 NTQQ 共用这一套页参数）
# 1024 字节私有头 + 标准 SQLCipher 流；KDF 仍是 SHA512 但只有 4000 轮，
# 页认证退回 HMAC-SHA1 —— 这两处与微信相反，混用必失败。
QQ_NT = CipherSpec(
    name="qqnt",
    page_size=4096, reserve=48,
    kdf_iter=4000, kdf_hash="sha512", mac_hash="sha1",
    header_len=1024,
)

PRESETS = {s.name: s for s in (WECHAT_PC, QQ_NT)}


def spec_by_name(name: str) -> CipherSpec:
    try:
        return PRESETS[name]
    except KeyError:
        raise ValueError(f"未知的 cipher 预设：{name}（可选：{', '.join(PRESETS)}）") from None
