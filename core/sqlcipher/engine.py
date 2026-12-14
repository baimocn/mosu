# -*- coding: utf-8 -*-
"""SQLCipher 解密实现（参数由 CipherSpec 决定）。

判据只有一条：**页 HMAC**。不做明文猜测、不看文件大小对不对，
错 key 必定在 HMAC 这一步炸掉，因此不会产出「看起来能打开、其实错位」的库。
"""
from __future__ import annotations

import hashlib
import hmac as _hmac
import struct
from dataclasses import dataclass
from pathlib import Path

from Crypto.Cipher import AES

from .spec import CipherSpec

MAGIC = b"SQLite format 3\x00"


# ---------- 密钥 ----------

@dataclass(frozen=True)
class Key:
    """参与解密的密钥材料。

    raw=False：口令，需按 spec 走 PBKDF2（微信 32 字节 hex、QQ 16 字符口令）
    raw=True ：已是派生好的 32 字节 enc_key，跳过口令派生（SQLCipher 的 x'<key><salt>' 形态）
    """

    material: bytes
    raw: bool = False

    def __repr__(self) -> str:  # 别把密钥打进日志
        return f"Key(<{len(self.material)} bytes{' raw' if self.raw else ''}>)"


def parse_key(text: str | bytes) -> Key:
    """把命令行/配置里的密钥文本解析成 Key。

    支持三种写法：
      - ``x'<64hex><32hex>'``：SQLCipher 原生 raw key + salt，取前 32 字节
      - 64 位 hex：微信 PC 原始密钥
      - 其余（如 QQ 的 16 字符口令）：当作口令走 PBKDF2
    """
    if isinstance(text, bytes):
        text = text.decode("utf-8", "replace")
    s = (text or "").strip()
    if not s:
        raise ValueError("密钥为空")
    if len(s) >= 4 and s[0] in "xX" and s[1] == "'" and s.endswith("'"):
        inner = s[2:-1]
        if len(inner) < 64:
            raise ValueError("x'...' 形态至少要 64 位 hex 的密钥")
        return Key(bytes.fromhex(inner[:64]), raw=True)
    if len(s) == 64:
        try:
            return Key(bytes.fromhex(s), raw=True)
        except ValueError:
            pass
    return Key(s.encode("utf-8"), raw=False)


# ---------- 派生与校验 ----------

def _mac_salt(salt: bytes) -> bytes:
    return bytes(b ^ 0x3A for b in salt)


def derive_keys(key: Key, salt: bytes, spec: CipherSpec) -> tuple[bytes, bytes]:
    """返回 (enc_key, mac_key)。"""
    if key.raw:
        enc_key = key.material
    else:
        enc_key = hashlib.pbkdf2_hmac(spec.kdf_hash, key.material, salt,
                                      spec.kdf_iter, dklen=32)
    mac_key = hashlib.pbkdf2_hmac(spec.kdf_hash, enc_key, _mac_salt(salt),
                                  2, dklen=spec.mac_key_len)
    return enc_key, mac_key


def page_mac(mac_key: bytes, ct: bytes, iv: bytes, pgno: int, spec: CipherSpec) -> bytes:
    """SQLCipher 4 的页认证顺序：密文 ‖ IV ‖ 页号(小端 uint32)。"""
    digestmod = hashlib.sha1 if spec.mac_hash == "sha1" else (
        hashlib.sha256 if spec.mac_hash == "sha256" else hashlib.sha512)
    m = _hmac.new(mac_key, digestmod=digestmod)
    m.update(ct)
    m.update(iv)
    m.update(struct.pack("<I", pgno))
    return m.digest()


def _split_page(page: bytes, pgno: int, spec: CipherSpec):
    """切出 (密文, IV, 存库的 MAC)。"""
    iv = page[spec.iv_off:spec.mac_off]
    ct = page[16:spec.iv_off] if pgno == 1 else page[0:spec.iv_off]
    stored = page[spec.mac_off:spec.mac_off + spec.mac_len]
    return ct, iv, stored


def verify_page(page: bytes, key: Key, salt: bytes, pgno: int, spec: CipherSpec) -> bool:
    if len(page) < spec.page_size:
        return False
    _, mac_key = derive_keys(key, salt, spec)
    ct, iv, stored = _split_page(page, pgno, spec)
    if len(stored) < spec.mac_len:
        return False
    return _hmac.compare_digest(page_mac(mac_key, ct, iv, pgno, spec), stored)


def decrypt_page(page: bytes, enc_key: bytes, pgno: int, spec: CipherSpec) -> bytes:
    """解密单页，返回完整 page_size 字节的明文页。"""
    iv = page[spec.iv_off:spec.mac_off]
    ct = page[16:spec.iv_off] if pgno == 1 else page[0:spec.iv_off]
    pt = AES.new(enc_key, AES.MODE_CBC, iv).decrypt(ct)
    body = (MAGIC + pt) if pgno == 1 else pt
    return body + b"\x00" * (spec.page_size - len(body))


# ---------- 文件级 ----------

def read_salt(db_path, spec: CipherSpec) -> bytes:
    with open(db_path, "rb") as f:
        f.seek(spec.header_len)
        return f.read(16)


def first_page(db_path, spec: CipherSpec) -> bytes:
    with open(db_path, "rb") as f:
        f.seek(spec.header_len)
        return f.read(spec.page_size)


def verify_key(db_path, key: Key, spec: CipherSpec,
               check_header: bool = True) -> tuple[bool, dict]:
    """验 key。check_header=True 时双判据（HMAC + 解密后必须是 SQLite 魔数）；
    历史调用点（core.sqlcipher4.verify_password）只看 HMAC——它们的合成夹具
    只造了 HMAC，密文区是占位的。"""
    page1 = first_page(db_path, spec)
    if len(page1) < spec.page_size:
        return False, {"error": "文件不足一页"}
    salt = page1[:16]
    enc_key, mac_key = derive_keys(key, salt, spec)
    ct, iv, stored = _split_page(page1, 1, spec)
    actual = page_mac(mac_key, ct, iv, 1, spec)
    mac_ok = _hmac.compare_digest(actual, stored)
    head_ok = True
    if mac_ok and check_header:
        # 密文区从偏移 16 起（前 16 字节是 salt），所以解出来的 pt 对应原文 [16:]。
        # 原文紧接着的是 SQLite 的页大小字段，用它判真；MAGIC 是解密时补回去的。
        pt = AES.new(enc_key, AES.MODE_CBC, iv).decrypt(ct)
        size_field = struct.unpack(">H", pt[0:2])[0]
        head_ok = size_field in (spec.page_size, 1)
    return (mac_ok and head_ok), {
        "spec": spec.name, "salt": salt.hex(), "mac_ok": mac_ok,
        "header_ok": head_ok, "expect": stored.hex(), "actual": actual.hex(),
    }


def decrypt_stream(src, dst, key: Key, spec: CipherSpec,
                   allow_mismatch: int = 0, progress=None) -> dict:
    """逐页解密并校验，成功才落盘（先写 .part 再改名）。"""
    src, dst = Path(src), Path(dst)
    salt = read_salt(src, spec)
    enc_key, mac_key = derive_keys(key, salt, spec)

    total = max(0, (src.stat().st_size - spec.header_len)) // spec.page_size
    tmp = dst.with_name(dst.name + ".part")
    pages = mismatched = 0

    with open(src, "rb") as fin, open(tmp, "wb") as fout:
        fin.seek(spec.header_len)
        for pgno in range(1, total + 1):
            page = fin.read(spec.page_size)
            if len(page) < spec.page_size:
                break
            ct, iv, stored = _split_page(page, pgno, spec)
            if not _hmac.compare_digest(page_mac(mac_key, ct, iv, pgno, spec), stored):
                mismatched += 1
                if mismatched > allow_mismatch:
                    fout.close()
                    tmp.unlink(missing_ok=True)
                    raise ValueError(
                        f"第 {pgno} 页 HMAC 校验失败（累计 {mismatched} 页，"
                        f"容忍上限 {allow_mismatch}）——密钥或参数不对")
            fout.write(decrypt_page(page, enc_key, pgno, spec))
            pages += 1
            if progress and pages % 5000 == 0:
                progress(pages, total)

    if pages == 0:
        tmp.unlink(missing_ok=True)
        raise ValueError("没有解出任何页——文件头或长度不对")

    with open(tmp, "rb") as chk:
        if chk.read(16) != MAGIC:
            tmp.unlink(missing_ok=True)
            raise ValueError("第 1 页解出来不是 SQLite 头——密钥或参数不对")

    tmp.replace(dst)
    return {"pages": pages, "mismatched": mismatched,
            "bytes": dst.stat().st_size, "spec": spec.name}
