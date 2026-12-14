#!/usr/bin/env python3
"""Android 微信 EnMicroMsg.db 解密器 —— SQLCipher 3 / 4 双参数自动探测。

与 core/sqlcipher4.py（PC 微信 4.x，固定 4096/256000/SHA512）并列：
本脚本面向**手机端**微信库，参数不固定，因此逐组试探 + HMAC 权威校验。

用法
----
    # 有 root：整个 data 目录拷出来，一条命令跑完
    python3 scripts/android_unlock.py --data-dir ./com.tencent.mm --out ./out

    # 只有 db 文件：手动给 uin 与 IMEI/deviceid
    python3 scripts/android_unlock.py --db EnMicroMsg.db --uin -1234567890 \
        --imei 863912345678901 --out EnMicroMsg.sqlite

    # 候选密码从文件读（每行一个）
    python3 scripts/android_unlock.py --db EnMicroMsg.db --passwords cands.txt --out a.sqlite

原理
----
密码：md5(IMEI + uin) 取前 7 位小写（uin 为负数时连负号一起拼）。
        Android 10+ 微信改用 deviceid 替代 IMEI，同样拼 uin。
密钥：enc_key = PBKDF2-HMAC(hash, password, salt=page1[0:16], iter, 32)
      mac_key = PBKDF2-HMAC(hash, enc_key, mac_salt=salt XOR 0x3a, 2, mac_dklen)
      校验   = HMAC(mac_key, page[iv_off+16 : data_end] + uint32(pgno), hash)
Page：page1 = salt(16) | IV(16) | ciphertext | HMAC | padding
      其余页 = IV(16) | ciphertext | HMAC | padding
      第 1 页明文以 "SQLite format 3\\0" 开头（同样被加密）。

判定命中的唯一依据是 HMAC 比对通过，不做明文猜测 —— 不会给假阳性。
"""
from __future__ import annotations

import argparse
import hashlib
import hmac as _hmac
import re
import struct
import sys
from pathlib import Path

try:
    from Crypto.Cipher import AES
except ImportError:  # pragma: no cover
    sys.exit("需要 pycryptodome：pip install pycryptodome")

MAGIC = b"SQLite format 3\x00"

# (page_size, kdf_iter, hmac_name, reserve)
# 顺序按命中概率排：Android 微信绝大多数落在第一组
PARAM_SETS = [
    (1024, 4000, "sha1", 48),      # 微信 8.0.x 及更早（SQLCipher 3 默认）
    (1024, 64000, "sha1", 48),     # 部分 8.0.3x 版本
    (4096, 256000, "sha512", 80),  # SQLCipher 4 默认
    (4096, 64000, "sha512", 80),
    (1024, 256000, "sha512", 80),
]


def _mac_salt(salt: bytes) -> bytes:
    return bytes(b ^ 0x3A for b in salt)


def _hash_name(hmac_name: str) -> str:
    return "sha1" if hmac_name == "sha1" else "sha512"


def _mac_len(hmac_name: str) -> int:
    return 20 if hmac_name == "sha1" else 64


def derive_keys(password: bytes, salt: bytes, iters: int, hmac_name: str):
    """返回 (enc_key, mac_key)。"""
    hn = _hash_name(hmac_name)
    enc_key = hashlib.pbkdf2_hmac(hn, password, salt, iters, dklen=32)
    mac_key = hashlib.pbkdf2_hmac(hn, enc_key, _mac_salt(salt), 2, dklen=_mac_len(hmac_name))
    return enc_key, mac_key


def _hmac_page(mac_key: bytes, payload: bytes, pgno: int, hmac_name: str) -> bytes:
    digestmod = hashlib.sha1 if hmac_name == "sha1" else hashlib.sha512
    return _hmac.new(mac_key, payload + struct.pack("<I", pgno), digestmod).digest()


def data_end_of(page_size: int, reserve: int) -> int:
    """密文终点（= HMAC 起点）。

    SQLCipher 的页布局里 reserve 覆盖「IV 之后全部非数据区」：
      page 1  : salt(16) | IV(16) | ct | HMAC | padding
      page N  : IV(16) | ct | HMAC | padding
    取 reserve=48/hmac=SHA1 时终点 1024-48+16=992；
    取 reserve=80/hmac=SHA512 时终点 4096-80+16=4032（与 core/sqlcipher4.py 的 HMAC 偏移一致）。
    """
    return page_size - reserve + 16


def verify(page1: bytes, password: bytes, params) -> bool:
    """用第 1 页的 HMAC 做权威校验。"""
    page_size, iters, hmac_name, reserve = params
    if len(page1) < page_size:
        return False
    page1 = page1[:page_size]
    salt = page1[:16]
    try:
        _, mac_key = derive_keys(password, salt, iters, hmac_name)
    except Exception:
        return False
    data_end = data_end_of(page_size, reserve)
    ml = _mac_len(hmac_name)
    expect = page1[data_end:data_end + ml]
    if len(expect) < ml:
        return False
    actual = _hmac_page(mac_key, page1[16:data_end], 1, hmac_name)
    return _hmac.compare_digest(actual, expect)


def decrypt_all(db: Path, out: Path, password: bytes, params) -> int:
    """整库逐页解密，写出可被 sqlite3 直接打开的文件。返回页数。"""
    page_size, iters, hmac_name, reserve = params
    with open(db, "rb") as f:
        salt = f.read(16)
    enc_key, _ = derive_keys(password, salt, iters, hmac_name)
    data_end = data_end_of(page_size, reserve)

    pages = db.stat().st_size // page_size

    with open(db, "rb") as fin, open(out, "wb") as fout:
        for pgno in range(1, pages + 1):
            page = fin.read(page_size)
            if len(page) < page_size:
                page += b"\x00" * (page_size - len(page))
            iv_off = 16 if pgno == 1 else 0
            iv = page[iv_off:iv_off + 16]
            ct = page[iv_off + 16:data_end]
            pt = AES.new(enc_key, AES.MODE_CBC, iv).decrypt(ct)
            body = (MAGIC + pt) if pgno == 1 else pt
            body += b"\x00" * (page_size - len(body))
            fout.write(body[:page_size])
    return pages


# ---------- 候选密码生成 ----------

def read_uin(data_dir: Path):
    """从 shared_prefs/auth_info_key_prefs.xml 取 _auth_uin。"""
    for p in data_dir.glob("**/auth_info_key_prefs.xml"):
        try:
            txt = p.read_text(encoding="utf-8", errors="replace")
        except OSError:
            continue
        m = (re.search(r'name="_auth_uin"[^>]*value="(-?\d+)"', txt)
             or re.search(r'value="(-?\d+)"[^>]*name="_auth_uin"', txt))
        if m:
            return int(m.group(1))
    return None


def read_device_ids(data_dir: Path):
    """IMEI / deviceid 候选：system_config_prefs.xml + CompatibleInfo.cfg。"""
    cands = []
    for p in data_dir.glob("**/system_config_prefs.xml"):
        try:
            txt = p.read_text(encoding="utf-8", errors="replace")
        except OSError:
            continue
        for name in ("default_imei", "default_imei0", "default_deviceid"):
            m = re.search(rf'name="{name}"[^>]*value="([^"]+)"', txt)
            if m and m.group(1).strip():
                cands.append(m.group(1).strip())
    for p in data_dir.glob("**/CompatibleInfo.cfg"):
        try:
            raw = p.read_bytes()
        except OSError:
            continue
        for m in re.finditer(rb"\b(\d{14,15})\b", raw):
            cands.append(m.group(1).decode())
    return list(dict.fromkeys(cands))


def build_passwords(uins, ids):
    out, seen = [], set()

    def add(key: bytes):
        if key not in seen:
            seen.add(key)
            out.append(key)

    for uin in uins:
        for ident in ids:
            add(hashlib.md5(f"{ident}{uin}".encode()).hexdigest()[:7].encode())
            add(hashlib.md5(f"{uin}{ident}".encode()).hexdigest()[:7].encode())
        add(hashlib.md5(str(uin).encode()).hexdigest()[:7].encode())
    return out


def unlock(db: Path, passwords, verbose=True):
    """返回 (命中参数, 命中密码) 或 (None, None)。"""
    head = db.open("rb").read(4096)
    for params in PARAM_SETS:
        page_size, iters, hmac_name, reserve = params
        page1 = head[:page_size]
        for pw in passwords:
            if verify(page1, pw, params):
                if verbose:
                    print(f"✅ 命中：page={page_size} iter={iters} "
                          f"hmac={hmac_name} reserve={reserve} password={pw.decode()}")
                return params, pw
        if verbose:
            print(f"   × page={page_size} iter={iters} hmac={hmac_name} reserve={reserve}")
    return None, None


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description="Android 微信 EnMicroMsg.db 解密")
    ap.add_argument("--db", help="EnMicroMsg.db 路径")
    ap.add_argument("--data-dir", help="com.tencent.mm 目录（自动找 db 与 uin）")
    ap.add_argument("--uin", type=int, help="_auth_uin 值（可负）")
    ap.add_argument("--imei", action="append", default=[], help="IMEI / deviceid，可多次给")
    ap.add_argument("--passwords", help="候选密码文件，每行一个")
    ap.add_argument("--out", required=True, help="输出 sqlite 路径")
    ap.add_argument("--dry-run", action="store_true", help="只探测参数，不解密")
    a = ap.parse_args(argv)

    db = Path(a.db) if a.db else None
    data_dir = Path(a.data_dir) if a.data_dir else None

    if data_dir and not db:
        hits = sorted(data_dir.glob("**/EnMicroMsg.db"),
                      key=lambda p: p.stat().st_size, reverse=True)
        if not hits:
            print("❌ 在 data-dir 里没找到 EnMicroMsg.db", file=sys.stderr)
            return 2
        db = hits[0]
        print(f"· 数据库：{db}  ({db.stat().st_size:,} 字节)")

    if not db or not db.exists():
        print("❌ 找不到数据库文件", file=sys.stderr)
        return 2

    uins = []
    if a.uin is not None:
        uins.append(a.uin)
    if data_dir:
        u = read_uin(data_dir)
        if u is not None:
            uins.append(u)
            print(f"· uin：{u}（来自 shared_prefs）")

    ids = list(a.imei)
    if data_dir:
        ids += read_device_ids(data_dir)
        if ids:
            print(f"· 设备标识候选：{ids}")

    passwords = build_passwords(uins, ids)
    if a.passwords:
        for line in Path(a.passwords).read_text(encoding="utf-8").splitlines():
            if line.strip():
                passwords.append(line.strip().encode())

    if not passwords:
        print("❌ 没有可用候选：至少给 --uin，或 --imei，或 --passwords", file=sys.stderr)
        return 2
    print(f"· 候选密码 {len(passwords)} 条 × 参数组 {len(PARAM_SETS)} 组 "
          f"= {len(passwords) * len(PARAM_SETS)} 次 HMAC 校验")

    params, pw = unlock(db, passwords)
    if not params:
        print("❌ 全部未命中：uin/IMEI 不对，或该库不是标准 SQLCipher 参数")
        return 1
    if a.dry_run:
        return 0

    n = decrypt_all(db, Path(a.out), pw, params)
    print(f"✅ 已写出 {a.out}（{n} 页，{Path(a.out).stat().st_size:,} 字节）")
    return 0


if __name__ == "__main__":
    sys.exit(main())
