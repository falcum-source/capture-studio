"""Offline release contract checks. Never write to the remote repository."""
import io
import json
import runpy
import subprocess
from contextlib import chdir
from urllib.error import HTTPError
from urllib.request import Request
import tempfile
import unittest
from pathlib import Path
from unittest.mock import Mock, patch

ship = runpy.run_path(str(Path(__file__).with_name("ship-windows.py")))
exe = ship["EXE"]
manifest = ship["MANIFEST"]
tag = "v1.2.3"
assets = {exe: (123456, "sha256:" + "a" * 64)}
item = dict(name=exe, state="uploaded", size=assets[exe][0], digest=assets[exe][1],
            browser_download_url=f"https://github.com/{ship['REPO']}/releases/download/{tag}/{exe}")
release = dict(tag_name=tag, draft=False, prerelease=False, assets=[item])
meta_asset = dict(item, name=manifest, size=8,
                  browser_download_url=item["browser_download_url"].replace(exe, manifest))
published = dict(release, assets=[item, meta_asset])


def response(body):
    result = io.BytesIO(body if isinstance(body, bytes) else json.dumps(body).encode())
    result.status = 200
    return result


def blocked(code, **headers):
    return HTTPError("https://example.com/?private", code, "blocked", headers, io.BytesIO())


class WindowsRelease(unittest.TestCase):
    def test_release_includes_agent_instructions(self):
        self.assertIn("AGENTS.md", ship["PUBLIC"])
        self.assertTrue((ship["ROOT"] / "AGENTS.md").is_file())

    def test_publish_exact_merge_and_refuse_stale_branches(self):
        # Exercise real merges and pushes against a disposable local remote.
        def git(*args):
            return subprocess.check_output(["git", *args], text=True, stderr=subprocess.PIPE).strip()

        with tempfile.TemporaryDirectory() as tmp, chdir(tmp):
            git("init", "--bare", "remote.git")
            git("init", "-b", "main")
            git("config", "user.name", "Release test")
            git("config", "user.email", "release@example.invalid")
            git("remote", "add", "origin", str(Path("remote.git").resolve()))
            Path("windows").mkdir()
            Path("docs").mkdir()
            for guide in ("README.md", "docs/STUDIO.md"):
                Path(guide).write_text("guide")
            cargo = Path("windows/Cargo.toml")
            cargo.write_text('[package]\nversion = "1.2.2"')
            git("add", "windows", "docs", "README.md")
            git("commit", "-m", "base")
            git("push", "origin", "main", "main:windows-stable")
            git("switch", "-c", "fix/source")
            cargo.write_text('[package]\nversion = "1.2.3"')
            git("commit", "-am", "topic")
            with self.assertRaisesRegex(SystemExit, "two-parent merge"):
                ship["push_merge"](git("rev-parse", "HEAD"), (1, 2, 3))
            git("switch", "main")
            git("merge", "--no-ff", "fix/source", "-m", "integrate")
            tested = git("rev-parse", "HEAD")
            with self.assertRaisesRegex(SystemExit, "pending Windows version"):
                ship["push_merge"](tested, (1, 2, 2))
            ship["push_merge"](tested, (1, 2, 3))
            for branch in ("main", "windows-stable"):
                self.assertEqual(git("ls-remote", "origin", f"refs/heads/{branch}").split()[0], tested)
            git("commit", "--allow-empty", "-m", "concurrent change")
            for branch in ("windows-stable", "main"):
                git("push", "origin", f"HEAD:refs/heads/{branch}")
                with self.assertRaisesRegex(SystemExit, f"Merge origin/{branch}"):
                    ship["push_merge"](tested, (1, 2, 4))
                self.assertEqual(git("ls-remote", "origin", f"refs/heads/{branch}").split()[0],
                                 git("rev-parse", "HEAD"))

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
                ship["package"](binary, directory, tag)
            data = bytearray(binary.read_bytes())
            data[:2] = b"MZ"
            data[60] = 128
            data[128:134] = b"PE\0\0\x64\x86"
            binary.write_bytes(data)
            first = ship["package"](binary, directory, tag)
            self.assertEqual(first, ship["package"](binary, directory, tag))
            self.assertEqual(set(first), {exe, "Capture-Studio-Windows-x64.zip", manifest})
            ship["verify"](json.loads((directory / manifest).read_bytes()), tag, {exe: first[exe]}, False)

    def run_public(self, *answers):
        opener = Mock()
        opener.open.side_effect = answers
        with tempfile.TemporaryDirectory() as tmp, patch.dict(
                ship["verify_public"].__globals__, build_opener=lambda policy: opener):
            work = Path(tmp)
            (work / exe).write_bytes(b"expected")
            (work / manifest).write_bytes(b"manifest")
            ship["verify_public"](tag, {**assets, manifest: (8, meta_asset["digest"])}, work)
        return [call.args[0] for call in opener.open.call_args_list]

    @patch("time.sleep")
    def test_stale_latest_and_rate_limited_download(self, sleep):
        with patch("builtins.print") as log:
            requests = self.run_public(response(dict(published, tag_name="v1.2.2")), response(published),
                                       blocked(429, **{"Retry-After": "22"}), response(b"expected"),
                                       response(b"manifest"))
        self.assertEqual([r.full_url for r in requests], [ship["LATEST"]] * 2 +
                         [item["browser_download_url"]] * 2 + [ship["STABLE"]])
        for request in requests:
            self.assertFalse(request.has_header("Authorization"))
            self.assertEqual(request.get_header("Cache-control"), "no-cache")
            self.assertEqual(request.get_header("User-agent"), "CaptureStudio/1.2.3")
        self.assertEqual([call.args[0] for call in sleep.call_args_list], [3, 22])
        self.assertIn("EXE download, attempt 1: HTTP 429", str(log.call_args_list))
        self.assertNotIn("private", str(log.call_args_list))

    @patch("time.time", return_value=1000)
    @patch("time.sleep")
    def test_metadata_403_honors_quota_reset_and_secondary_limits(self, sleep, now):
        with patch("builtins.print") as log:
            self.run_public(blocked(403, **{"X-RateLimit-Remaining": "0", "X-RateLimit-Reset": "1090"}),
                            blocked(403), response(published), response(b"expected"), response(b"manifest"))
        self.assertEqual([call.args[0] for call in sleep.call_args_list], [91, 60])
        self.assertIn("latest metadata, attempt 1: HTTP 403", str(log.call_args_list))
        self.assertIn("remaining=0", str(log.call_args_list))

    @patch("time.sleep")
    def test_no_bypass_when_anonymous_access_is_blocked(self, sleep):
        with patch("builtins.print"), self.assertRaisesRegex(SystemExit, "latest metadata unavailable"):
            self.run_public(blocked(403, **{"Retry-After": "3600"}))
        sleep.assert_not_called()
        with patch("builtins.print"), self.assertRaisesRegex(SystemExit, "EXE download unavailable"):
            self.run_public(response(published), *[blocked(403) for _ in range(6)])

    def test_rejects_bad_bytes_and_metadata_without_retries(self):
        for body in [b"different", b"expecteD", b"", bytes(123457)]:
            with self.assertRaises(SystemExit):
                self.run_public(response(published), response(body))
        with self.assertRaisesRegex(SystemExit, "mismatched asset"):
            self.run_public(response(dict(published, assets=[dict(item, digest="bad"), meta_asset])))
        with self.assertRaisesRegex(SystemExit, "manifest does not match"):
            self.run_public(response(published), response(b"expected"), response(b"changed"))

    def test_only_installed_client_redirect_hosts(self):
        policy = ship["UpdaterRedirects"](tag)
        stable = Request(ship["STABLE"])
        expected = item["browser_download_url"].replace(exe, manifest)
        self.assertEqual(policy.redirect_request(stable, None, 302, "", {}, expected).full_url, expected)
        with self.assertRaises(SystemExit):
            policy.redirect_request(stable, None, 302, "", {}, expected.replace(tag, "v1.2.2"))
        request = Request(item["browser_download_url"])
        safe = "https://release-assets.githubusercontent.com/file"
        self.assertEqual(policy.redirect_request(request, None, 302, "", {}, safe).full_url, safe)
        for url in ["http://objects.githubusercontent.com/file", safe + "#fragment",
                    "https://example.com", "https://user@objects.githubusercontent.com"]:
            with self.assertRaises(SystemExit):
                policy.redirect_request(request, None, 302, "", {}, url)
        with self.assertRaises(SystemExit):
            policy.redirect_request(Request(ship["LATEST"]), None, 302, "", {}, safe)

    def test_verify_runner_only_reads_and_requires_the_tested_tag(self):
        ref = f"refs/tags/{tag}"
        env = dict(GITHUB_REPOSITORY=ship["REPO"], GITHUB_SHA="abc",
                   GITHUB_REF="refs/heads/windows-stable")
        scope = ship["verify_runner"].__globals__
        for commit in ("abc", "different"):
            git = Mock(side_effect=["abc", f"{commit} {ref}"])
            verify_public = Mock()
            with patch.dict("os.environ", env), patch.dict(
                    scope, output=git, package=Mock(return_value=assets), verify_public=verify_public,
                    publish=Mock(side_effect=AssertionError("publish called"))):
                if commit == "abc":
                    ship["verify_runner"](tag)
                    verify_public.assert_called_once()
                else:
                    with self.assertRaisesRegex(SystemExit, "tag does not match"):
                        ship["verify_runner"](tag)
                    verify_public.assert_not_called()
            self.assertEqual([call.args[:2] for call in git.call_args_list],
                             [("git", "rev-parse"), ("git", "ls-remote")])


if __name__ == "__main__":
    unittest.main()
