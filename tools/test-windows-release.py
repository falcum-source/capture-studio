"""Offline release contract checks. Never write to the remote repository."""
import runpy
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

ship = runpy.run_path(str(Path(__file__).with_name("ship-windows.py")))
exe = ship["EXE"]
tag = "v1.2.3"
assets = {exe: (123456, "sha256:" + "a" * 64)}
item = dict(name=exe, state="uploaded", size=assets[exe][0], digest=assets[exe][1],
            browser_download_url=f"https://github.com/{ship['REPO']}/releases/download/{tag}/{exe}")
release = dict(tag_name=tag, draft=False, prerelease=False, assets=[item])


class WindowsRelease(unittest.TestCase):
    def test_updater_contract(self):
        ship["verify"](release, tag, assets, False)
        for override in (dict(tag_name="v1.2.2"), dict(draft=True), dict(prerelease=True),
                         dict(assets=[]), dict(assets=[item, item])):
            with self.assertRaises(SystemExit):
                ship["verify"]({**release, **override}, tag, assets, False)
        for override in (dict(name="other.exe"), dict(size=3), dict(digest="wrong"),
                         dict(state="new"), dict(browser_download_url="https://example.com/")):
            with self.assertRaises(SystemExit):
                ship["verify"](dict(release, assets=[{**item, **override}]), tag, assets, False)

    def test_retry_resumes_only_matching_assets(self):
        draft = dict(release, draft=True)
        both = dict(assets, archive=(10, "sha256:" + "b" * 64))
        self.assertEqual(ship["missing_assets"](draft, tag, both), {"archive": both["archive"]})
        for other in (release, dict(draft, assets=[dict(item, size=1)]),
                      dict(draft, assets=[item, item]), dict(draft, assets=[dict(item, name="unknown")])):
            with self.assertRaises(SystemExit):
                ship["missing_assets"](other, tag, both)

    def test_package_is_repeatable(self):
        with tempfile.TemporaryDirectory() as tmp:
            directory = Path(tmp)
            binary = directory / "test.exe"
            binary.write_bytes(bytes(65536))
            with self.assertRaises(SystemExit):
                ship["package"](binary, directory)
            data = bytearray(binary.read_bytes())
            data[:2] = b"MZ"
            data[60] = 128
            data[128:134] = b"PE\0\0\x64\x86"
            binary.write_bytes(data)
            first = ship["package"](binary, directory)
            self.assertEqual(first, ship["package"](binary, directory))
            self.assertEqual(set(first), {exe, "Capture-Studio-Windows-x64.zip"})

    def test_older_latest_response_retries_and_wrong_bytes_fail(self):
        with tempfile.TemporaryDirectory() as tmp, patch("time.sleep"), patch("subprocess.run"), patch("builtins.print"), \
                patch("json.loads", side_effect=[dict(release, tag_name="v1.2.2"), release, release]), \
                patch("subprocess.check_output", return_value="{}"):
            directory = Path(tmp)
            (directory / exe).write_bytes(b"expected")
            (directory / "public.exe").write_bytes(b"expected")
            ship["verify_public"](tag, assets, directory)
            (directory / "public.exe").write_bytes(b"different")
            with self.assertRaises(SystemExit):
                ship["verify_public"](tag, assets, directory)


if __name__ == "__main__":
    unittest.main()
