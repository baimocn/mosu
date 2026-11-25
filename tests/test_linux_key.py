# -*- coding: utf-8 -*-
"""Linux / 微信 4.1.13+ passphrase 导入测试（全离线合成夹具，不依赖真实 key）。

页 1 按 SQLCipher 4 规则合成：salt(16) + 密文占位 + IV(16) + HMAC-SHA512(64)。
验真只需要页 1 的 salt/HMAC，密文部分任意即可。
"""
import hashlib
import hmac
import json
import os
import struct
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))

from core.sqlcipher4 import PAGE_SIZE, HMAC_OFF, KDF_ITER  # noqa: E402
import core.linux_key as lk  # noqa: E402

PASS = "11" * 32   # 32 字节 passphrase（64 hex）
WRONG = "22" * 32


def make_db(path: Path, passphrase_hex: str):
    """合成一个仅页 1 可被 verify_password 验真的假库。"""
    salt = bytes(range(16))
    key = bytes.fromhex(passphrase_hex)
    enc_key = hashlib.pbkdf2_hmac("sha512", key, salt, KDF_ITER, 32)
    mac_salt = bytes(b ^ 0x3A for b in salt)
    mac_key = hashlib.pbkdf2_hmac("sha512", enc_key, mac_salt, 2, 32)
    # verify_password 用 page1[16:HMAC_OFF] 作 body（4016B，已含 IV 区），
    # 其后直接是 64B HMAC。总长 = 16 + 4016 + 64 = 4096。
    body = b"\x00" * (HMAC_OFF - 16)
    mac = hmac.new(mac_key, body + struct.pack("<I", 1), hashlib.sha512).digest()
    page = salt + body + mac
    assert len(page) == PAGE_SIZE
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(page)


class LinuxKeyTestCase(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.db = Path(self.tmp.name) / "session.db"
        make_db(self.db, PASS)

    def tearDown(self):
        self.tmp.cleanup()

    def test_verify_passphrase_ok_and_wrong(self):
        ok, detail = lk.verify_passphrase(PASS, [str(self.db)])
        self.assertTrue(ok)
        self.assertTrue(detail[str(self.db)])
        ok2, _ = lk.verify_passphrase(WRONG, [str(self.db)])
        self.assertFalse(ok2)

    def test_verify_all_required(self):
        db2 = Path(self.tmp.name) / "message0.db"
        make_db(db2, PASS)
        ok, _ = lk.verify_passphrase(PASS, [str(self.db), str(db2)])
        self.assertTrue(ok)
        ok2, detail2 = lk.verify_passphrase(PASS, [str(self.db), str(self.db) + ".missing"])
        self.assertFalse(ok2)
        self.assertFalse(detail2[str(self.db) + ".missing"])

    def test_from_env(self):
        with mock.patch.dict(os.environ, {"MOSU_WECHAT_PASSPHRASE": PASS}):
            self.assertEqual(lk.from_env(), PASS)
        with mock.patch.dict(os.environ, {}, clear=True):
            self.assertIsNone(lk.from_env())

    def test_from_chatlog_keeper_hex_file(self):
        fake = Path(self.tmp.name) / "secrets" / "account.key"
        fake.parent.mkdir(parents=True)
        fake.write_text(PASS)
        with mock.patch.object(Path, "home", return_value=Path(self.tmp.name)):
            # from_chatlog_keeper 用 XDG_DATA_HOME 或 ~/.local/share
            xdg = Path(self.tmp.name) / "xdg"
            (xdg / "chatlog-keeper" / "secrets").mkdir(parents=True)
            (xdg / "chatlog-keeper" / "secrets" / "k.key").write_text(PASS)
            with mock.patch.dict(os.environ, {"XDG_DATA_HOME": str(xdg)}):
                self.assertEqual(lk.from_chatlog_keeper(), PASS)

    def test_from_chatlog_keeper_json_file(self):
        xdg = Path(self.tmp.name) / "xdg2"
        sec = xdg / "chatlog-keeper" / "secrets"
        sec.mkdir(parents=True)
        (sec / "k.key").write_text(json.dumps({"wxid": "x", "passphrase": PASS}))
        with mock.patch.dict(os.environ, {"XDG_DATA_HOME": str(xdg)}):
            self.assertEqual(lk.from_chatlog_keeper(), PASS)

    def test_read_candidates_env_first(self):
        with mock.patch.dict(os.environ, {"MOSU_WECHAT_PASSPHRASE": PASS}, clear=True):
            cands = lk.read_candidates()
        self.assertTrue(cands)
        self.assertEqual(cands[0][0], "env:MOSU_WECHAT_PASSPHRASE")
        self.assertEqual(cands[0][1], PASS)

    def test_invalid_hex_rejected(self):
        self.assertIsNone(lk._valid_hex("zz" * 32))
        self.assertIsNone(lk._valid_hex(""))


if __name__ == "__main__":
    unittest.main()
