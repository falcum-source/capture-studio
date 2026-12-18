"""Finish a tested Windows milestone on the public stable channel. Python 3.11+."""
import argparse
import hashlib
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
CHANNEL = f"repos/{REPO}/releases"
PUBLIC = ["windows", "native", "fixtures", "reference", "docs/STUDIO.md",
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


def snapshot(head, tag, work):
    # Publish only the Windows source and its dependencies. Use a temporary
    # index to leave the full development branch and working files alone.
    ref = f"refs/heads/{BRANCH}"
    base = BRANCH if output("git", "ls-remote", "origin", ref) else "main"
    sp.run(["git", "fetch", "--no-tags", "origin", f"refs/heads/{base}"], check=True)
    parent = output("git", "rev-parse", "FETCH_HEAD")
    env = dict(os.environ, GIT_INDEX_FILE=str(work / "index"))
    entries = sp.check_output(["git", "ls-tree", "-r", "-z", head, "--", *PUBLIC])
    guide = output("git", "rev-parse", f"{head}:docs/STUDIO.md")
    entries += f"100644 blob {guide}\tREADME.md\0".encode()
    sp.run(["git", "update-index", "-z", "--index-info"], input=entries, env=env, check=True)
    tree = sp.check_output(["git", "write-tree"], env=env, text=True).strip()
    if tree == output("git", "rev-parse", parent + "^{tree}"):
        return parent
    commit = output("git", "commit-tree", tree, "-p", parent, "-m", f"Capture Studio Windows {tag}")
    sp.run(["git", "push", "origin", f"{commit}:{ref}"], check=True)
    return commit


def package(binary, work):
    data = binary.read_bytes()
    pe = int.from_bytes(data[60:64], "little")
    check(65536 <= len(data) <= 67108864 and data[:2] == b"MZ"
          and data[pe:pe+6] == b"PE\0\0\x64\x86", "Invalid Windows x64 binary")
    exe = work / EXE
    exe.write_bytes(data)
    archive = work / "Capture-Studio-Windows-x64.zip"
    with zipfile.ZipFile(archive, "w") as z:
        # Fixed metadata keeps a retried upload of the same artifact identical.
        for path, name in [(exe, "capture-studio.exe"), (Path("windows/assets/OFL.txt"), "OFL.txt"),
                           (Path("native/rnnoise2/COPYING"), "RNNoise2.txt"),
                           (Path("reference/destinova/audio/rnnoise/COPYING"), "RNNoise.txt"),
                           (Path("docs/STUDIO.md"), "STUDIO.md")]:
            z.writestr(zipfile.ZipInfo(name), path.read_bytes(), compress_type=zipfile.ZIP_DEFLATED)
    return {p.name: (p.stat().st_size, "sha256:" + hashlib.sha256(p.read_bytes()).hexdigest())
            for p in (exe, archive)}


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


def verify_public(tag, assets, work):
    # Use the same unauthenticated endpoint and download URL as installed
    # clients. Allow time for the public latest response to propagate.
    for delay in (0, 3, 8, 15, 30, 45):
        time.sleep(delay)
        try:
            latest = json.loads(output("curl", "-fsS", "--max-time", "20",
                                      "-H", "Accept: application/vnd.github+json",
                                      f"https://api.github.com/{CHANNEL}/latest"))
            if latest["tag_name"] != tag:
                continue
            verify(latest, tag, assets, False)
            url = next(a["browser_download_url"] for a in latest["assets"] if a["name"] == EXE)
            downloaded = work / "public.exe"
            sp.run(["curl", "-fsSL", "--proto", "=https", "--max-time", "35",
                    "--max-filesize", str(assets[EXE][0]), "-o", str(downloaded), url], check=True)
            check(downloaded.read_bytes() == (work / EXE).read_bytes(), "Public EXE does not match")
            print("Public latest endpoint and standalone updater download verified", tag, assets[EXE])
            return
        except (sp.CalledProcessError, json.JSONDecodeError):
            continue
    raise SystemExit("Unable to verify the latest public updater download")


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
        assets = package(Path("artifact/capture-studio.exe"), work)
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
        sp.run(["gh", "api", "-X", "PATCH", f"{CHANNEL}/{draft['id']}", "-F", "draft=false",
                "-f", "make_latest=true", "--silent"], check=True)
        verify_public(tag, assets, work)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--from-runner", action="store_true")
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
    with tempfile.TemporaryDirectory() as tmp:
        commit = snapshot(head, tag, Path(tmp))
        print(f"Windows release source {commit}. Check the Windows stable update run and verify {tag}.")


if __name__ == "__main__":
    main()
