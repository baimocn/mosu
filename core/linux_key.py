# -*- coding: utf-8 -*-
"""墨溯 · Linux / 微信 4.1.13+ passphrase 密钥导入适配层。

背景
----
微信 4.1.10.31+ 不再把 `x'<key><salt>'` 明文留在内存，只保留一个 32 字节
passphrase（登录时现算，随设备/会话变化）。每个数据库的真实 key 由
``PBKDF2-HMAC-SHA512(passphrase, <该库 salt>, 256000, 32)`` 派生 —— 这正是
``core.sqlcipher4.derive_enc_key`` 已有的逻辑。因此墨溯只要拿到 passphrase，
现有解密核心无需改动即可工作。

本模块 **不实现任何 ptrace / gdb / 内存扫描 / 绕过算法**，只做三件事：
  1. 从用户已配置好的可信来源读取 passphrase（环境变量 / 开源工具缓存）；
  2. 用数据库的页 1 HMAC（``core.sqlcipher4.verify_password``）验真；
  3. 返回 64 位 hex 供 ``Dataset`` 使用。

passphrase 的抓取请用开源工具（用户自行运行、另行授权）：
  - chatlog-keeper: ``extract-key --source wechat --method active``
    https://github.com/labazhou2024/chatlog-keeper
  - wxextract: https://github.com/boujuan/extract-wechat-messages-linux
墨溯只在用户明确调用 ``mosu key import-passphrase`` 时读取这些来源的缓存，
绝不自行抓取、绝不联网、绝不把 passphrase 写入日志或异常信息。
"""
from __future__ import annotations

import os
import re
from pathlib import Path
from typing import Optional

# 页 1 HMAC 验真是唯一权威判据，直接复用解密核心，不另起炉灶。
from core.sqlcipher4 import verify_password

HEX64 = re.compile(r"[0-9a-fA-F]{64}")


class PassphraseError(Exception):
    """passphrase 来源缺失、格式错误或 HMAC 验真失败。消息中绝不含密钥值。"""


def _valid_hex(value: str) -> Optional[str]:
    v = (value or "").strip()
    return v.lower() if HEX64.fullmatch(v) else None


def from_env(env_name: str = "MOSU_WECHAT_PASSPHRASE") -> Optional[str]:
    """从环境变量读取 32 字节 passphrase（64 位 hex）。未设置或不合法返回 None。"""
    return _valid_hex(os.environ.get(env_name, ""))


def _chatlog_keeper_secret_files() -> list[Path]:
    """列出 chatlog-keeper 缓存的密钥文件（只列路径，不读内容到日志）。

    兼容两种缓存布局：
      ~/.local/share/chatlog-keeper/secrets/**/*.key
      $XDG_DATA_HOME/chatlog-keeper/secrets/**/*.key
    """
    roots = []
    xdg = os.environ.get("XDG_DATA_HOME")
    roots.append(Path(xdg) / "chatlog-keeper" if xdg else Path.home() / ".local/share/chatlog-keeper")
    out: list[Path] = []
    for root in roots:
        secrets = root / "secrets"
        if secrets.is_dir():
            out.extend(sorted(secrets.rglob("*.key")))
    return out


def from_chatlog_keeper() -> Optional[str]:
    """从 chatlog-keeper 缓存读取 passphrase（纯读取，不触发取钥）。

    缓存文件格式：64 个 hex 字符（32 字节），或含 64-hex 字段的 JSON。
    有多个账号缓存时返回第一个能通过``verify_db`` 的（由调用方验真）。
    这里只返回第一个可解析的候选，验真交给 ``import_passphrase``。
    """
    import json

    for p in _chatlog_keeper_secret_files():
        try:
            raw = p.read_text(encoding="utf-8").strip()
        except OSError:
            continue
        direct = _valid_hex(raw)
        if direct:
            return direct
        # JSON 包装：找任意 64-hex 字符串值
        try:
            data = json.loads(raw)
        except (ValueError, TypeError):
            continue
        if isinstance(data, dict):
            for v in data.values():
                got = _valid_hex(v) if isinstance(v, str) else None
                if got:
                    return got
    return None


def read_candidates(prefer_chatlog_keeper: bool = True) -> list[tuple[str, str]]:
    """返回 ``[(来源名, 64-hex passphrase)]``，按优先级排序，供验真逐个尝试。"""
    out: list[tuple[str, str]] = []
    env = from_env()
    if env:
        out.append(("env:MOSU_WECHAT_PASSPHRASE", env))
    if prefer_chatlog_keeper:
        ck = from_chatlog_keeper()
        if ck and all(src != "chatlog-keeper" for src, _ in out):
            out.append(("chatlog-keeper", ck))
    return out


def verify_passphrase(passphrase_hex: str, db_paths: list[str]) -> tuple[bool, dict]:
    """用页 1 HMAC 验真 passphrase。

    ``db_paths`` 传一个或多个加密库路径；**全部**通过才算有效（避免只匹配到某个
    尚未 re-key 的库就误判）。返回 ``(是否全部通过, {路径: bool})``。
    """
    key = bytes.fromhex(passphrase_hex)
    results: dict[str, bool] = {}
    for db in db_paths:
        try:
            ok, _ = verify_password(key, db)
        except OSError:
            ok = False
        results[db] = ok
    return all(results.values()) if results else False, results
