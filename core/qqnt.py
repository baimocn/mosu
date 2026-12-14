# -*- coding: utf-8 -*-
"""QQ NT 数据库解密。

对外只做三件事：认出库、验 key、整库解密。密码学全部走 core/sqlcipher。

参数（已由公开实现与真实库交叉验证）：
    1024 字节私有头 → salt 在其后 [1024:1040]
    page 4096 / reserve 48 / PBKDF2-HMAC-SHA512 × 4000 / 页 MAC = HMAC-SHA1
与微信 PC（256000 轮 + SHA512 MAC + 无私有头）是两套参数，不能混用。
"""
from __future__ import annotations

import os
import sys
from pathlib import Path

from core.sqlcipher import QQ_NT, decrypt_stream, parse_key, verify_key
from core.qqnt_wrapper import HEADER_LEN, NotQQNTError, sniff

DB_NAME = "nt_msg.db"


def default_db_dirs() -> list[Path]:
    """各平台 QQNT 数据目录候选（只列，不创建）。"""
    home = Path.home()
    out: list[Path] = []
    if sys.platform == "win32":
        base = Path(os.environ.get("APPDATA", home / "AppData/Roaming"))
        out += [base / "Tencent" / "QQNT", base / "QQ", base / "Tencent" / "QQ"]
        docs = Path(os.environ.get("USERPROFILE", home)) / "Documents"
        out.append(docs / "Tencent Files")
    elif sys.platform == "darwin":
        out += [home / "Library/Application Support/QQ",
                home / "Library/Containers/com.tencent.qq/Data/Library/Application Support/QQ"]
    else:
        out += [home / ".config/QQ", home / ".local/share/QQ",
                Path("/opt/QQ/resources/app"), home / "Documents/Tencent Files"]
    return [p for p in out if p.exists()]


def locate(root=None) -> list[Path]:
    """在给定目录（或平台默认目录）下找 nt_msg.db，按大小降序。"""
    roots = [Path(root)] if root else default_db_dirs()
    hits: list[Path] = []
    for r in roots:
        if not r.exists():
            continue
        try:
            hits += [p for p in r.rglob(DB_NAME) if p.is_file()]
        except OSError:
            continue
    return sorted(set(hits), key=lambda p: p.stat().st_size, reverse=True)


def info(db_path) -> dict:
    """库的元信息：头识别 + 参数表 + 体积。不解密。"""
    h = sniff(db_path)
    p = Path(db_path)
    return {
        "path": str(p),
        "bytes": p.stat().st_size,
        "header_len": h.header_len,
        "salt": h.salt.hex(),
        "marker": h.marker,
        "rand": h.rand,
        "spec": QQ_NT.as_dict(),
    }


def verify(db_path, key_text: str) -> tuple[bool, dict]:
    """验 key。返回 (是否有效, 详情)。"""
    sniff(db_path)                      # 先确认是 QQ 库，别拿微信库试
    return verify_key(db_path, parse_key(key_text), QQ_NT)


def unlock(db_path, key_text: str, out_path, allow_mismatch: int = 2,
           progress=None) -> dict:
    """整库解密到 out_path（标准 SQLite）。返回统计信息。"""
    h = sniff(db_path)
    out = Path(out_path)
    if out.resolve() == Path(db_path).resolve():
        raise ValueError("输出路径不能与输入相同——解密产物是另一份数据")
    out.parent.mkdir(parents=True, exist_ok=True)

    stats = decrypt_stream(db_path, out, parse_key(key_text), QQ_NT,
                           allow_mismatch=allow_mismatch, progress=progress)
    stats.update({"out": str(out), "header_len": h.header_len,
                  "salt": h.salt.hex()})
    return stats


def main(argv=None) -> int:
    """独立用法：python -m core.qqnt <nt_msg.db> --key <口令> --out <plain.db>"""
    import argparse
    ap = argparse.ArgumentParser(description="QQ NT 数据库解密")
    ap.add_argument("db", nargs="?", help="nt_msg.db 路径；省略则自动搜索")
    ap.add_argument("--key", required=True, help="16 字符口令，或 x'<64hex><32hex>'")
    ap.add_argument("--out", help="输出 sqlite 路径（默认同名 _plain.db）")
    ap.add_argument("--info", action="store_true", help="只打印库信息，不解密")
    a = ap.parse_args(argv)

    db = a.db
    if not db:
        hits = locate()
        if not hits:
            print("❌ 没找到 nt_msg.db，请显式给路径", file=sys.stderr)
            return 2
        db = hits[0]
        print(f"· 自动选中：{db}  ({Path(db).stat().st_size:,} 字节)")

    try:
        meta = info(db)
    except NotQQNTError as e:
        print(f"❌ {e}", file=sys.stderr)
        return 2
    print(f"· 库：{meta['bytes']:,} 字节，头 {meta['header_len']}，"
          f"salt {meta['salt']}，标记 {meta['marker'] or '-'}")
    if a.info:
        return 0

    ok, detail = verify(db, a.key)
    print("· key 校验：", "✅ 通过" if ok else "❌ 失败")
    if not ok:
        return 1

    out = a.out or str(Path(db).with_name(Path(db).stem + "_plain.db"))
    stats = unlock(db, a.key, out)
    print(f"✅ 已写出 {stats['out']}（{stats['pages']} 页，"
          f"HMAC 失配 {stats['mismatched']} 页）")
    return 0


if __name__ == "__main__":
    sys.exit(main())
