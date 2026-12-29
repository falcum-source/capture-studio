"""Finish a tested Windows milestone on the public stable channel. Python 3.11+."""
import argparse
import hashlib
from http.client import HTTPException
from urllib.error import HTTPError, URLError
from urllib.parse import urlsplit
from urllib.request import build_opener, HTTPRedirectHandler, Request
import json
import os
from pathlib import Path
import re
import subprocess as sp
import tempfile
import time
import tomllib
import zipfile

ROOT = Path(__file__).resolve().parents[1]
REPO = "falcum-source/capture-studio"
BRANCH = "windows-stable"
EXE = "Capture-Studio-Windows-x64.exe"
MANIFEST = "Capture-Studio-Windows-x64.json"
STABLE = f"https://github.com/{REPO}/releases/latest/download/{MANIFEST}"
CHANNEL = f"repos/{REPO}/releases"
PUBLIC = ["AGENTS.md", "windows", "native", "fixtures", "reference", "docs/STUDIO.md",
          "docs/POTATO_MODE.md", ".gitignore", ".github/workflows/windows-stable.yml",
          "tools/ship-windows.py", "tools/test-windows-release.py", "docs/WINDOWS_RELEASE.md"]
VERSION = r"(?:0|[1-9][0-9]{0,5})"


def check(ok, message):
    if not ok:
        raise SystemExit(message)


def output(*args):
    return sp.check_output(args, text=True).strip()


def api(endpoint):
    return json.loads(output("gh", "api", endpoint))


def version(text):
    check(re.fullmatch(rf"{VERSION}\.{VERSION}\.{VERSION}", text), f"Invalid version {text}")
    return tuple(map(int, text.split(".")))


def push_merge(head, number):
    # Never attach a stale source tree to a freshly fetched parent. Publish the
    # very commit we tested, or let the caller merge the new work and retest.
    branches = ("main", BRANCH)
    sp.run(["git", "fetch", "--tags", "origin",
            *(f"refs/heads/{b}:refs/remotes/origin/{b}" for b in branches)], check=True)
    check(len(output("git", "rev-list", "--parents", "-1", head).split()) == 3,
          "Release from a reviewed two-parent merge (git merge --no-ff)")
    for branch in branches:
        tip = f"refs/remotes/origin/{branch}"
        check(sp.run(["git", "merge-base", "--is-ancestor", tip, head]).returncode == 0,
              f"Merge origin/{branch} and rerun the checks")
    stable = tomllib.loads(output("git", "show", f"origin/{BRANCH}:windows/Cargo.toml"))
    check(number > version(stable["package"]["version"]), "Bump the pending Windows version")
    check(output("git", "rev-parse", f"{head}:README.md") ==
          output("git", "rev-parse", f"{head}:docs/STUDIO.md"), "Sync README.md and docs/STUDIO.md")
    # Reject unexpected paths instead of silently dropping them from history.
    extra = output("git", "diff", "--name-only", "origin/main", head, "--", ".",
                   *(f":(exclude){path}" for path in [*PUBLIC, "README.md"]))
    check(not extra, f"Review non-release changes before merging into main: {extra}")
    sp.run(["git", "push", "--atomic", "origin",
            *(f"{head}:refs/heads/{b}" for b in branches)], check=True)


def package(binary, work, tag):
    data = binary.read_bytes()
    pe = int.from_bytes(data[60:64], "little")
    check(65536 <= len(data) <= 67108864 and data[:2] == b"MZ"
          and data[pe:pe+6] == b"PE\0\0\x64\x86", "Invalid Windows x64 binary")
    exe = work / EXE
    exe.write_bytes(data)
    # Keep the same schema and validation as the release API. The client can
    # fetch this tiny file through the stable download link without API quota.
    manifest = work / MANIFEST
    asset = dict(name=EXE, state="uploaded", size=len(data),
                 digest="sha256:" + hashlib.sha256(data).hexdigest(),
                 browser_download_url=f"https://github.com/{REPO}/releases/download/{tag}/{EXE}")
    manifest.write_bytes(json.dumps(dict(tag_name=tag, draft=False, prerelease=False,
                                        assets=[asset]), sort_keys=True).encode())
    archive = work / "Capture-Studio-Windows-x64.zip"
    with zipfile.ZipFile(archive, "w") as z:
        # Fixed metadata keeps a retried upload of the same artifact identical.
        for path, name in [(exe, "capture-studio.exe"), (Path("windows/assets/OFL.txt"), "OFL.txt"),
                           (Path("windows/assets/WebView2.txt"), "WebView2.txt"),
                           (Path("windows/assets/TikTokLiveConnectorRust-LICENSE.txt"), "TikTokLiveConnectorRust-LICENSE.txt"),
                           (Path("native/rnnoise2/COPYING"), "RNNoise2.txt"),
                           (Path("reference/destinova/audio/rnnoise/COPYING"), "RNNoise.txt"),
                           (Path("docs/STUDIO.md"), "STUDIO.md")]:
            z.writestr(zipfile.ZipInfo(name), path.read_bytes(), compress_type=zipfile.ZIP_DEFLATED)
    return {p.name: (p.stat().st_size, "sha256:" + hashlib.sha256(p.read_bytes()).hexdigest())
            for p in (exe, archive, manifest)}


def missing_assets(release, tag, assets):
    # A retry may resume our own draft after a transient upload failure.
    # Refuse to overwrite any existing asset or reuse a different build.
    check(release["tag_name"] == tag and release["draft"] and not release["prerelease"],
          "Unexpected draft")
    remaining = dict(assets)
    for asset in release["assets"]:
        check(asset["state"] == "uploaded"
              and remaining.pop(asset["name"], None) == (asset["size"], asset.get("digest")),
              "Existing draft has a different or incomplete asset")
    return remaining


def verify(release, tag, assets, draft):
    check(release["tag_name"] == tag and release["draft"] == draft
          and not release["prerelease"], "Unexpected release status")
    files = release["assets"]
    check(len(files) == len(assets), "Incorrect asset count")
    for name, signature in assets.items():
        a = next((f for f in files if f["name"] == name), None)
        check(a and a["state"] == "uploaded" and (a["size"], a["digest"]) == signature,
              f"Missing or mismatched asset {name}")
        if not draft:
            check(a["browser_download_url"] == f"https://github.com/{REPO}/releases/download/{tag}/{name}",
                  "Unexpected download address")


class UpdaterRedirects(HTTPRedirectHandler):
    # Same limits as the Windows client. Never log signed redirect URLs.
    max_redirections = 3

    def __init__(self, tag):
        super().__init__()
        self.tag = tag

    def redirect_request(self, req, fp, code, msg, headers, newurl):
        if req.full_url == STABLE:
            check(newurl == f"https://github.com/{REPO}/releases/download/{self.tag}/{MANIFEST}",
                  "Stable download points to a different release")
            return super().redirect_request(req, fp, code, msg, headers, newurl)
        dest = urlsplit(newurl)
        check(req.full_url != LATEST and dest.scheme == "https" and not dest.fragment
              and dest.netloc in ("release-assets.githubusercontent.com", "objects.githubusercontent.com"),
              "Unexpected updater redirect")
        return super().redirect_request(req, fp, code, msg, headers, newurl)


LATEST = f"https://api.github.com/{CHANNEL}/latest"


def retry_hint(headers):
    # Only expose numeric headers. Never include request URLs or response bodies.
    def seconds(name):
        value = headers.get(name, "")
        return int(value) if re.fullmatch(r"[0-9]{1,12}", value) else None

    delay = seconds("Retry-After") or 0
    remaining = seconds("X-RateLimit-Remaining")
    reset = seconds("X-RateLimit-Reset")
    if remaining == 0 and reset:
        delay = max(delay, reset - int(time.time()) + 1)
    return delay, f"remaining={remaining}, reset={reset}, retry-after={delay}s"


def public_get(stage, url, tag, limit):
    # This job has no GH_TOKEN. Keep the public availability check independent
    # of the publisher's authenticated asset validation.
    metadata = url == LATEST
    headers = {"User-Agent": f"CaptureStudio/{tag[1:]}", "Cache-Control": "no-cache"}
    if metadata:
        headers["Accept"] = "application/vnd.github+json"
    opener = build_opener(UpdaterRedirects(tag))
    deadline = time.monotonic() + 210
    delay = 0
    for attempt, backoff in enumerate((0, 3, 8, 15, 30, 45), 1):
        wait = max(delay, backoff)
        if time.monotonic() + wait >= deadline:
            break
        if wait:
            time.sleep(wait)
        delay = 0
        try:
            # urllib stores redirect counts on the request. Retry from a clean URL.
            request = Request(url, headers=headers)
            with opener.open(request, timeout=20 if metadata else 35) as response:
                check(response.status == 200, f"{stage}: unexpected HTTP {response.status}")
                body = response.read(limit + 1)
                check(len(body) <= limit, f"{stage}: response too large")
            if not metadata:
                return body
            latest = json.loads(body)
            if latest["tag_name"] == tag:
                return latest
            reason = "latest tag has not propagated"
        except HTTPError as error:
            with error:
                delay, detail = retry_hint(error.headers)
                reason = f"HTTP {error.code} ({detail})"
                if error.code in (403, 429) and not delay:
                    # GitHub recommends at least a minute for secondary limits.
                    delay = 60
                    reason += " using 60s backoff"
        except (URLError, OSError, HTTPException, ValueError, KeyError, TypeError) as error:
            reason = type(error).__name__
        print(f"Public {stage}, attempt {attempt}: {reason}", flush=True)
    raise SystemExit(f"Public {stage} unavailable. Retry only the verify job after the limit resets.")


def verify_public(tag, assets, work):
    latest = public_get("latest metadata", LATEST, tag, 512 * 1024)
    verify(latest, tag, assets, False)
    url = next(a["browser_download_url"] for a in latest["assets"] if a["name"] == EXE)
    downloaded = public_get("EXE download", url, tag, assets[EXE][0])
    check(downloaded == (work / EXE).read_bytes(), "Public EXE does not match")
    manifest = public_get("stable manifest", STABLE, tag, assets[MANIFEST][0])
    check(manifest == (work / MANIFEST).read_bytes(), "Public update manifest does not match")
    print("Public latest endpoint, manifest and standalone updater download verified", tag, assets[EXE])


def verify_runner(tag):
    # Read the original artifact, even on a retry. Never create or edit a release.
    commit = os.environ["GITHUB_SHA"]
    check(os.environ["GITHUB_REF"] == f"refs/heads/{BRANCH}"
          and os.environ["GITHUB_REPOSITORY"] == REPO
          and output("git", "rev-parse", "HEAD") == commit, "Unexpected verification checkout")
    ref = f"refs/tags/{tag}"
    check(output("git", "ls-remote", "origin", ref).split() == [commit, ref],
          "Release tag does not match the tested commit")
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        assets = package(Path("artifact/capture-studio.exe"), work, tag)
        verify_public(tag, assets, work)


def publish(tag, number):
    commit = os.environ["GITHUB_SHA"]
    check(os.environ["GITHUB_REF"] == f"refs/heads/{BRANCH}"
          and os.environ["GITHUB_REPOSITORY"] == REPO
          and output("git", "rev-parse", "HEAD") == commit, "Unexpected release checkout")
    check(output("git", "ls-remote", "origin", f"refs/heads/{BRANCH}").split()[0] == commit,
          "The Windows branch has advanced")
    releases = api(CHANNEL + "?per_page=100")
    if any(not (r["draft"] or r["prerelease"]) for r in releases):
        check(number > version(api(CHANNEL + "/latest")["tag_name"].removeprefix("v")),
              "The current stable version is newer or equal")
    draft = next((r for r in releases if r["tag_name"] == tag), None)
    if draft:
        check(draft["draft"] and not draft["prerelease"] and draft["target_commitish"] == commit,
              "Existing release needs review")
    check(not output("git", "ls-remote", "origin", "refs/tags/" + tag), "Tag already exists")
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        assets = package(Path("artifact/capture-studio.exe"), work, tag)
        if not draft:
            sp.run(["gh", "release", "create", tag, "--repo", REPO, "--draft", "--target", commit,
                    "--title", f"Capture Studio Windows {tag}", "--notes-file", "docs/WINDOWS_RELEASE.md"],
                   check=True)
        pending = missing_assets(draft, tag, assets) if draft else assets
        if pending:
            sp.run(["gh", "release", "upload", tag, "--repo", REPO,
                    *(str(work / f) for f in pending)], check=True)
        draft = next(r for r in api(CHANNEL) if r["tag_name"] == tag)
        check(draft["target_commitish"] == commit, "Wrong release target")
        verify(draft, tag, assets, True)
        published = json.loads(output("gh", "api", "-X", "PATCH", f"{CHANNEL}/{draft['id']}",
                                      "-F", "draft=false", "-f", "make_latest=true"))
        verify(published, tag, assets, False)
        print(f"Published {tag} and verified all asset digests. Public checks run separately.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--from-runner", action="store_true")
    mode.add_argument("--verify-only", action="store_true")
    parser.add_argument("--target", default="x86_64-pc-windows-gnu",
                        choices=["x86_64-pc-windows-gnu", "x86_64-pc-windows-msvc"])
    args = parser.parse_args()
    os.chdir(ROOT)
    check(output("git", "remote", "get-url", "origin").removesuffix(".git") in
          {f"https://github.com/{REPO}", f"git@github.com:{REPO}"}, "Unexpected origin")
    head = output("git", "rev-parse", "HEAD")
    current = tomllib.loads(Path("windows/Cargo.toml").read_text())["package"]["version"]
    tag = "v" + current
    number = version(current)
    if args.verify_only:
        return verify_runner(tag)
    if args.from_runner:
        return publish(tag, number)
    check(not output("git", "status", "--porcelain"), "Commit changes first")
    releases = api(CHANNEL + "?per_page=100")
    check(all(r["tag_name"] != tag for r in releases)
          and not output("git", "ls-remote", "origin", "refs/tags/" + tag),
          "Version already exists. Inspect the release or bump the Windows version.")
    if any(not (r["draft"] or r["prerelease"]) for r in releases):
        check(number > version(api(CHANNEL + "/latest")["tag_name"].removeprefix("v")),
              "The current stable version is newer or equal")
    sp.run(["python3", "tools/test-windows-release.py"], check=True)
    for command in [["fmt", "--all", "--", "--check"], ["test", "--locked"],
                    ["clippy", "--locked", "--target", args.target, "--all-targets", "--", "-D", "warnings"],
                    ["build", "--locked", "--release", "--target", args.target]]:
        sp.run(["cargo", *command], cwd="windows", check=True)
    check(head == output("git", "rev-parse", "HEAD") and not output("git", "status", "--porcelain"),
          "Source changed while testing")
    push_merge(head, number)
    print(f"Windows release source {head}. Check the Windows stable update run and verify {tag}.")


if __name__ == "__main__":
    main()
