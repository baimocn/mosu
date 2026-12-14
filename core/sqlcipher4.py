# -*- coding: utf-8 -*-
"""
墨溯 core —— SQLCipher 4 解密核心（微信 4.1.x 参数）

本文件是「微信 PC 预设」的薄封装：真实实现在 core/sqlcipher/（参数化引擎），
这里只保留历史常量与函数签名，保证 CLI / dataset / decrypt_db / keyfinder
等既有调用点一行都不用改。

页布局（page_size=4096, reserve=80）：
    [0:16]    salt
    [16:4016] 加密数据
    [4016:4032] IV
    [4032:4096] HMAC-SHA512(64B)
密钥派生：enc_key = PBKDF2-HMAC-SHA512(password, salt, 256000, 32)
HMAC 校验（SQLCipher 4 标准）：
    mac_salt = salt XOR 0x3a
    mac_key  = PBKDF2-HMAC-SHA512(enc_key, mac_salt, 2, 32)
    valid    = HMAC-SHA512(mac_key, ct + iv + pack('<I',1)) == page1[4032:4096]

接 QQ 请用 core/sqlcipher 的 QQ_NT 预设，别在这里加分支。
"""
import os
import re
import struct

from Crypto.Cipher import AES

from core.sqlcipher import (
    WECHAT_PC as SPEC,
    Key,
    decrypt_page as _decrypt_page,
    derive_keys,
    read_salt,
    first_page,
    verify_key,
)

PAGE_SIZE = SPEC.page_size
RESERVE = SPEC.reserve
DATA_END = SPEC.data_end            # 4016
IV_OFF = SPEC.iv_off                # 4016
HMAC_OFF = SPEC.mac_off             # 4032
KDF_ITER = SPEC.kdf_iter
MAGIC = b"SQLite format 3\x00"


def derive_enc_key(password: bytes, salt: bytes) -> bytes:
    """password(32B) + salt -> enc_key(32B)"""
    enc_key, _ = derive_keys(Key(password, raw=False), salt, SPEC)
    return enc_key


def verify_password(password: bytes, db_path: str) -> tuple:
    """用数据库第一页做 HMAC 权威校验。返回 (是否有效, 详情)"""
    ok, info = verify_key(db_path, Key(password, raw=False), SPEC, check_header=False)
    return ok, info


def decrypt_page1(password: bytes, db_path: str) -> bytes:
    """解密第一页，返回完整 4096 字节明文页"""
    page1 = first_page(db_path, SPEC)
    enc_key, _ = derive_keys(Key(password, raw=False), read_salt(db_path, SPEC), SPEC)
    return _decrypt_page(page1, enc_key, 1, SPEC)


def decrypt_page(enc_key: bytes, page_data: bytes, pgno: int) -> bytes:
    """解密任意页（WAL 帧页同样适用）"""
    return _decrypt_page(page_data, enc_key, pgno, SPEC)


if __name__ == "__main__":
    # 独立自测：python core/sqlcipher4.py <session.db 路径> [64位hex密钥]
    # 密钥也可以走环境变量 MOSU_KEY_HEX；两者都不给则只打印页面布局常量。
    import sys
    if len(sys.argv) < 2:
        print(f"PAGE_SIZE={PAGE_SIZE} RESERVE={RESERVE} DATA_END={DATA_END} "
              f"IV_OFF={IV_OFF} HMAC_OFF={HMAC_OFF}")
        sys.exit(0)
    db = sys.argv[1]
    key_hex = (sys.argv[2] if len(sys.argv) > 2
               else os.environ.get("MOSU_KEY_HEX", "")).strip()
    if not re.fullmatch(r"[0-9a-fA-F]{64}", key_hex):
        sys.exit("[x] 需要 64 位 hex 密钥（参数或 MOSU_KEY_HEX）")
    key = bytes.fromhex(key_hex)
    ok, info = verify_password(key, db)
    print("HMAC 校验:", "✅ 通过" if ok else "❌ 失败")
    print("  salt   =", info["salt"])
    if ok:
        p1 = decrypt_page1(key, db)
        print("  解密页头:", p1[:32])
        print("  page_size 字段:", struct.unpack(">H", p1[16:18])[0])
    else:
        print("  expect =", info["expect"][:32], "...")
        print("  actual =", info["actual"][:32], "...")
