# -*- coding: utf-8 -*-
"""表情 seed 查找测试（全离线，不依赖真实微信/进程/root）。

覆盖本轮修复的核心：原先 find_emoticon_seed 只走 PowerShell 枚举进程，
在没有 root 的 Linux 上必然返回 None，导致自定义表情全部解不出来。
现在改为「环境变量 → 本机配置文件 → 进程内存」三级，前两级跨平台且免权限。
"""
import hashlib
import os
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))

import core.media as media  # noqa: E402

WXID = "wxid_qscqqvaviqat22"
SEED = "506617149"


def img_key_hex_for(seed: str, wxid: str = WXID) -> str:
    """由 seed 反推 imgKeyHex（真实微信里 imgKeyHex 就是这串 ASCII 的 hex）。"""
    return hashlib.md5((seed + wxid).encode()).hexdigest()[:16].encode().hex()


class SeedMatchTest(unittest.TestCase):
    def test_seed_matches_positive(self):
        target = hashlib.md5((SEED + WXID).encode()).hexdigest()[:16]
        self.assertTrue(media._seed_matches(SEED, WXID, target))

    def test_seed_matches_negative(self):
        target = hashlib.md5((SEED + WXID).encode()).hexdigest()[:16]
        self.assertFalse(media._seed_matches("123456789", WXID, target))

    def test_seed_matches_accepts_int(self):
        target = hashlib.md5((SEED + WXID).encode()).hexdigest()[:16]
        self.assertTrue(media._seed_matches(int(SEED), WXID, target))


class SeedFromFilesTest(unittest.TestCase):
    """第 2 级：扫配置文件。用临时目录模拟 ~/.xwechat。"""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name) / "xwechat"
        self.root.mkdir(parents=True)
        self.target = hashlib.md5((SEED + WXID).encode()).hexdigest()[:16]

    def tearDown(self):
        self.tmp.cleanup()

    def test_finds_seed_in_filename(self):
        # 真实微信把 uin 写进统计文件名，形如 key_<uin>_<ver>_...
        (self.root / f"key_{SEED}_4067695901_1_1795700004_1_3600_input.statistic").write_bytes(b"\x00")
        got = media._seed_from_files(WXID, self.target, extra_roots=[self.root],
                                     include_default_roots=False)
        self.assertEqual(got, SEED)

    def test_finds_seed_in_file_content(self):
        (self.root / "conf.bin").write_bytes(b"\x01\x02uin=" + SEED.encode() + b"\x09\x09")
        got = media._seed_from_files(WXID, self.target, extra_roots=[self.root],
                                     include_default_roots=False)
        self.assertEqual(got, SEED)

    def test_returns_none_when_absent(self):
        (self.root / "a.dat").write_bytes(b"nothing-here-999999999999")
        got = media._seed_from_files(WXID, self.target, extra_roots=[self.root],
                                     include_default_roots=False)
        self.assertIsNone(got)

    def test_ignores_oversized_files(self):
        big = self.root / "big.bin"
        big.write_bytes(b"\x00" * 64 + SEED.encode())
        got = media._seed_from_files(WXID, self.target, extra_roots=[self.root], max_bytes=8,
                                     include_default_roots=False)
        self.assertIsNone(got, "超过 max_bytes 的文件必须跳过，避免扫 GB 级媒体")


class FindEmoticonSeedTest(unittest.TestCase):
    """三级入口的优先级与退化行为（全部打桩，不碰真实环境）。"""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)
        self.key_hex = img_key_hex_for(SEED)

    def tearDown(self):
        self.tmp.cleanup()

    def test_env_wins(self):
        with mock.patch.dict(os.environ, {"MOSU_EMOTICON_SEED": "111222333"}):
            got = media.find_emoticon_seed(WXID, self.key_hex)
        self.assertEqual(got, "111222333")

    def test_no_key_returns_none(self):
        with mock.patch.dict(os.environ, {}, clear=True):
            self.assertIsNone(media.find_emoticon_seed(WXID, ""))

    def test_files_before_process(self):
        """配置文件命中时不应触碰进程路径（Linux 无 root 也能用）。"""
        target = hashlib.md5((SEED + WXID).encode()).hexdigest()[:16]
        sf = mock.patch.object(media, "_seed_from_files", return_value=SEED)
        wp = mock.patch.object(media, "_wechat_pids", side_effect=AssertionError("不该走进程路径"))
        with sf as m_sf, wp:
            with mock.patch.dict(os.environ, {}, clear=True):
                got = media.find_emoticon_seed(WXID, self.key_hex)
        self.assertEqual(got, SEED)
        m_sf.assert_called_once()

    def test_falls_back_to_none_without_process(self):
        """配置文件没找到、也拿不到进程 → 返回 None，而不是抛异常。"""
        with mock.patch.object(media, "_seed_from_files", return_value=None), \
             mock.patch.object(media, "_wechat_pids", return_value=[]):
            with mock.patch.dict(os.environ, {}, clear=True):
                self.assertIsNone(media.find_emoticon_seed(WXID, self.key_hex))

    def test_bad_img_key_hex_returns_none(self):
        with mock.patch.dict(os.environ, {}, clear=True):
            self.assertIsNone(media.find_emoticon_seed(WXID, "not-hex"))


class WechatPidsTest(unittest.TestCase):
    """进程枚举不应崩，也必在非 Windows 上不调用 powershell。"""

    def test_returns_list_on_this_platform(self):
        got = media._wechat_pids()
        self.assertIsInstance(got, list)
        for pid in got:
            self.assertIsInstance(pid, int)

    def test_linux_path_never_calls_powershell(self):
        if sys.platform == "win32":
            self.skipTest("仅验证非 Windows 分支")
        with mock.patch("subprocess.run") as run:
            run.return_value = mock.Mock(stdout="")
            media._wechat_pids()
            for c in run.call_args_list:
                argv = c[0][0]
                self.assertNotIn("powershell", " ".join(argv).lower())


class EmoticonDecryptTest(unittest.TestCase):
    """用 seed 派生密钥解一张合成表情（验证 KDF 与 AES-CBC iv=key 约定）。"""

    def test_derive_and_decrypt_roundtrip(self):
        from Crypto.Cipher import AES

        seed = SEED
        key = hashlib.md5((seed + WXID + "EMOTICON").encode()).digest()
        png = b"\x89PNG\r\n\x1a\n" + b"\x00" * 24
        pad = 16 - len(png) % 16
        raw = AES.new(key, AES.MODE_CBC, key).encrypt(png + bytes([pad]) * pad)
        dec = media._strip_pkcs7(media._aes_cbc_decrypt(key, raw))
        self.assertEqual(dec, png)
        self.assertEqual(media.sniff_ext(dec), "png")


if __name__ == "__main__":
    unittest.main()
