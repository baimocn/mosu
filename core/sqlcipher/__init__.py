# -*- coding: utf-8 -*-
"""墨溯 core.sqlcipher —— 参数化的 SQLCipher 解密引擎。

为什么要有这一层：微信与 QQ 的库都是 SQLCipher，但**参数完全不同**，
早期把微信那一套（4096/80/256000/SHA512）写死在 core/sqlcipher4.py 里，
再想接一家就只能复制一份密码学代码。这里把差异收敛成 CipherSpec 数据，
页面处理、密钥派生、HMAC 校验全走同一份实现。

各家用例见 spec.py 的预设：WECHAT_PC / QQ_NT。
"""
from .spec import CipherSpec, WECHAT_PC, QQ_NT, PRESETS, spec_by_name  # noqa: F401
from .engine import (  # noqa: F401
    Key,
    derive_keys,
    page_mac,
    verify_page,
    verify_key,
    decrypt_page,
    decrypt_stream,
    parse_key,
    read_salt,
    first_page,
)

__all__ = [
    "CipherSpec", "WECHAT_PC", "QQ_NT", "PRESETS", "spec_by_name",
    "Key", "derive_keys", "page_mac", "verify_page", "verify_key",
    "decrypt_page", "decrypt_stream", "parse_key", "read_salt", "first_page",
]
