# -*- coding: utf-8 -*-
"""QQ NT 库外壳识别。

QQ NT 不是裸 SQLCipher：整库前面压了 1024 字节私有头，文件魔数也被改过——
标准 SQLite 是 ``SQLite format 3\\0``，QQ NT 是 ``SQLite header 3\\0``，
后面跟 ``QQ_NT DB`` 标记与一段元数据，0x100 之后补零。

真正的 SQLCipher 流从偏移 1024 开始，**它的前 16 字节才是 salt**。
把可见头里的 hex 当密钥是最常见的误判（那是 key_meta / 库标识，不是密钥）。

本模块只做「认出来 + 告诉调用方 salt 在哪」，解密一律交给 core/sqlcipher。
"""
from __future__ import annotations

import re
from dataclasses import dataclass
from pathlib import Path

HEADER_LEN = 1024
SQLITE_MAGIC = b"SQLite format 3\x00"
QQ_MAGIC = b"SQLite header 3\x00"
QQ_TAG = b"QQ_NT DB"


class NotQQNTError(ValueError):
    """不是 QQ NT 数据库（或长度不足以判定）。"""


@dataclass(frozen=True)
class QQHeader:
    header_len: int
    salt: bytes
    marker: str = ""          # 头里那段可读标记（如 HMAC_SHA1）
    rand: str = ""            # 移动端头里的随机串，参与密钥推导（桌面端为空）

    @property
    def ok(self) -> bool:
        return bool(self.salt) and len(self.salt) == 16


def sniff(db_path) -> QQHeader:
    """识别 QQ NT 库并取出真正的 salt。不猜、不修文件。"""
    p = Path(db_path)
    if not p.exists():
        raise NotQQNTError(f"文件不存在：{p}")
    size = p.stat().st_size
    if size <= HEADER_LEN:
        raise NotQQNTError(f"文件太短（{size} 字节），不足一个 QQ NT 头")

    with open(p, "rb") as f:
        head = f.read(HEADER_LEN)
        salt = f.read(16)

    if not (head.startswith(QQ_MAGIC) or head.startswith(SQLITE_MAGIC)):
        raise NotQQNTError("文件头既不是 'SQLite header 3' 也不是 'SQLite format 3'")
    if QQ_TAG not in head and head.startswith(SQLITE_MAGIC):
        raise NotQQNTError("像是普通 SQLite/微信库，没有 'QQ_NT DB' 标记")
    if len(salt) != 16:
        raise NotQQNTError("取不到 salt（文件可能被截断）")

    text = head.decode("latin-1", "replace")
    marker = ""
    m = re.search(r"(HMAC_SHA\d+)", text)
    if m:
        marker = m.group(1)
    rand = ""
    # 移动端头里带一个 8 字符随机串，形如 "Z68aUxXX"，在 "QQ_NT DB" 之后
    m = re.search(r"QQ_NT DB\s+([A-Za-z0-9]{8})", text)
    if m:
        rand = m.group(1)

    return QQHeader(header_len=HEADER_LEN, salt=salt, marker=marker, rand=rand)


def is_qqnt(db_path) -> bool:
    try:
        sniff(db_path)
        return True
    except (NotQQNTError, OSError):
        return False
