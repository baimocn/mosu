# -*- coding: utf-8 -*-
"""QQ NT 解密测试（离线，合成库）。

合成库按真实布局造：1024 字节私有头 + 标准 SQLCipher 流
（page 4096 / reserve 48 / PBKDF2-SHA512 × 4000 / 页 MAC = HMAC-SHA1）。

一处刻意差异：真实 QQ 库里页尾 reserve 区是 SQLite 预留的空洞，而用普通
sqlite3 造出来的明文库会把数据写到页尾。因此逐页比对只比前 iv_off 字节——
这正好是解密器实际负责还原的范围。
"""
import os
import sqlite3
import struct
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))

from Crypto.Cipher import AES  # noqa: E402

from core.sqlcipher import QQ_NT, Key, derive_keys, parse_key  # noqa: E402
from core import qqnt  # noqa: E402
from core.qqnt_wrapper import NotQQNTError, HEADER_LEN, sniff, is_qqnt  # noqa: E402

PASSPHRASE = "Z68aUxXXabcd1234"
MAGIC = b"SQLite format 3\x00"


def make_plain_sqlite(path, rows=120, page_size=4096):
    c = sqlite3.connect(path)
    c.execute(f"PRAGMA page_size={page_size}")
    c.execute("CREATE TABLE messages(id INTEGER PRIMARY KEY, peer TEXT, body TEXT)")
    c.executemany("INSERT INTO messages(peer,body) VALUES(?,?)",
                  [(f"u{i % 7}", f"消息 {i} " * 6) for i in range(rows)])
    c.commit()
    c.close()
    return Path(path).read_bytes()


def encrypt_qqnt(plain: bytes, passphrase: str, out_path,
                 header_meta: bytes = b"", salt: bytes | None = None) -> Path:
    spec = QQ_NT
    salt = salt or os.urandom(16)
    key = Key(passphrase.encode(), raw=False)
    enc_key, mac_key = derive_keys(key, salt, spec)

    head = bytearray(HEADER_LEN)
    head[0:16] = b"SQLite header 3\x00"
    head[0x20:0x20 + 8] = b"QQ_NT DB"   # 8 字节，多给一格会把头部挤成 1023
    head[0x60:0x60 + len(header_meta)] = header_meta[:64]

    pages = len(plain) // spec.page_size
    from core.sqlcipher.engine import page_mac
    with open(out_path, "wb") as f:
        f.write(head)
        for pgno in range(1, pages + 1):
            pt = plain[(pgno - 1) * spec.page_size: pgno * spec.page_size]
            page = bytearray(spec.page_size)
            iv = os.urandom(16)
            if pgno == 1:
                page[0:16] = salt
                ct = AES.new(enc_key, AES.MODE_CBC, iv).encrypt(pt[16:spec.iv_off])
                page[16:spec.iv_off] = ct
            else:
                ct = AES.new(enc_key, AES.MODE_CBC, iv).encrypt(pt[0:spec.iv_off])
                page[0:spec.iv_off] = ct
            page[spec.iv_off:spec.mac_off] = iv
            page[spec.mac_off:spec.mac_off + spec.mac_len] = page_mac(
                mac_key, ct, iv, pgno, spec)
            f.write(page)
    return Path(out_path)


class Base(unittest.TestCase):
    def setUp(self):
        self.td = tempfile.TemporaryDirectory()
        self.dir = Path(self.td.name)
        self.plain = self.dir / "nt_msg.plain"
        self.plain_bytes = make_plain_sqlite(self.plain)
        self.enc = encrypt_qqnt(self.plain_bytes, PASSPHRASE,
                                self.dir / "nt_msg.db")

    def tearDown(self):
        self.td.cleanup()


class TestSniff(Base):
    def test_header_and_salt(self):
        h = sniff(self.enc)
        self.assertEqual(h.header_len, 1024)
        self.assertEqual(len(h.salt), 16)
        self.assertTrue(h.ok)

    def test_salt_is_after_header(self):
        raw = self.enc.read_bytes()
        h = sniff(self.enc)
        self.assertEqual(raw[HEADER_LEN:HEADER_LEN + 16], h.salt)

    def test_reject_plain_sqlite(self):
        with self.assertRaises(NotQQNTError):
            sniff(self.plain)

    def test_reject_short_file(self):
        p = self.dir / "tiny.db"
        p.write_bytes(b"SQLite header 3\x00")
        with self.assertRaises(NotQQNTError):
            sniff(p)

    def test_is_qqnt(self):
        self.assertTrue(is_qqnt(self.enc))
        self.assertFalse(is_qqnt(self.plain))


class TestKey(Base):
    def test_right_key(self):
        ok, detail = qqnt.verify(self.enc, PASSPHRASE)
        self.assertTrue(ok, detail)
        self.assertTrue(detail["mac_ok"])
        self.assertTrue(detail["header_ok"])

    def test_wrong_key(self):
        ok, _ = qqnt.verify(self.enc, "WRONGKEY12345678")
        self.assertFalse(ok)

    def test_parse_key_forms(self):
        self.assertFalse(parse_key(PASSPHRASE).raw)
        self.assertTrue(parse_key("a" * 64).raw)
        self.assertTrue(parse_key("x'" + "b" * 96 + "'").raw)
        self.assertEqual(len(parse_key("x'" + "b" * 96 + "'").material), 32)


class TestUnlock(Base):
    def test_pages_match(self):
        out = self.dir / "nt_msg_plain.db"
        stats = qqnt.unlock(self.enc, PASSPHRASE, out)
        self.assertEqual(stats["mismatched"], 0)
        got = out.read_bytes()
        self.assertEqual(len(got), len(self.plain_bytes))
        iv_off = QQ_NT.iv_off
        for i in range(0, len(got), QQ_NT.page_size):
            self.assertEqual(got[i:i + iv_off], self.plain_bytes[i:i + iv_off],
                             f"第 {i // QQ_NT.page_size + 1} 页不一致")

    def test_output_has_sqlite_magic(self):
        out = self.dir / "o.db"
        qqnt.unlock(self.enc, PASSPHRASE, out)
        self.assertEqual(out.read_bytes()[:16], MAGIC)

    def test_wrong_key_raises_and_leaves_nothing(self):
        out = self.dir / "bad.db"
        with self.assertRaises(ValueError):
            qqnt.unlock(self.enc, "WRONGKEY12345678", out)
        self.assertFalse(out.exists())
        self.assertFalse(out.with_name(out.name + ".part").exists())

    def test_refuse_overwrite_input(self):
        with self.assertRaises(ValueError):
            qqnt.unlock(self.enc, PASSPHRASE, self.enc)

    def test_info(self):
        meta = qqnt.info(self.enc)
        self.assertEqual(meta["header_len"], 1024)
        self.assertEqual(meta["spec"]["kdf_iter"], 4000)
        self.assertEqual(meta["spec"]["mac_hash"], "sha1")


class TestLocate(Base):
    def test_find_by_root(self):
        root = self.dir / "qq"
        sub = root / "a" / "b"
        sub.mkdir(parents=True)
        (sub / "nt_msg.db").write_bytes(self.enc.read_bytes())
        hits = qqnt.locate(root)
        self.assertEqual(len(hits), 1)
        self.assertEqual(hits[0].name, "nt_msg.db")

    def test_locate_ranks_biggest_first(self):
        root = self.dir / "qq2"
        root.mkdir()
        (root / "nt_msg.db").write_bytes(self.enc.read_bytes()[:8192 + 1024])
        big = root / "deep"
        big.mkdir()
        (big / "nt_msg.db").write_bytes(self.enc.read_bytes())
        hits = qqnt.locate(root)
        self.assertEqual(len(hits), 2)
        self.assertGreaterEqual(hits[0].stat().st_size, hits[1].stat().st_size)


class TestCLI(Base):
    """真子进程跑 CLI：命令组的注册、退出码、短路口径都在这层锁住。"""

    def _run(self, *args):
        import subprocess
        return subprocess.run(
            [sys.executable, str(ROOT / "cli" / "mosu.py"), *args],
            capture_output=True, text=True, timeout=120,
            env={**os.environ, "HOME": str(self.dir), "NO_COLOR": "1"})

    def test_info(self):
        r = self._run("qq", "info", str(self.enc))
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertIn("1024", r.stdout)
        self.assertIn("sha1", r.stdout)

    def test_verify_right_and_wrong(self):
        ok = self._run("qq", "verify", str(self.enc), "--key", PASSPHRASE)
        self.assertEqual(ok.returncode, 0, ok.stderr)
        bad = self._run("qq", "verify", str(self.enc), "--key", "WRONGKEY12345678")
        self.assertEqual(bad.returncode, 1)

    def test_unlock(self):
        out = self.dir / "cli_plain.db"
        r = self._run("qq", "unlock", str(self.enc), "--key", PASSPHRASE,
                      "--out", str(out))
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertTrue(out.exists())
        self.assertEqual(out.read_bytes()[:16], MAGIC)

    def test_locate(self):
        r = self._run("qq", "locate", "--root", str(self.dir))
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertIn("nt_msg.db", r.stdout)

    def test_not_a_qq_db(self):
        r = self._run("qq", "info", str(self.plain))
        self.assertEqual(r.returncode, 2)
        self.assertIn("QQ", r.stdout + r.stderr)


if __name__ == "__main__":
    unittest.main()
