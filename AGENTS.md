# Capture Studio

## Git workflow for every change

Use real Git branches and merges in `falcum-source/capture-studio`. The complete project lives on `main`. `windows-stable` points to the exact tested release commit. Both branches share history.

1. Check `git status -sb`, the origin URL and `git worktree list`. Preserve existing edits. Even on a single-branch checkout, fetch both tips and the tags with `git fetch origin --tags refs/heads/main:refs/remotes/origin/main refs/heads/windows-stable:refs/remotes/origin/windows-stable`. Inspect the graph, open work and differences between the tips.
2. Start a unique `fix/...` or `feature/...` branch from `origin/main` in a separate worktree. If stable is ahead or divergent, merge `origin/windows-stable` before editing. Keep the fixes from both sides. Never copy a checkout over a branch, manufacture a snapshot commit, force-push, reset shared history or move a release tag.
3. Make focused commits. Review the diff, test, and push the topic branch. Fetch both tips again. Merge newer work into the topic, resolve conflicts by checking the intent and tests on both sides, then rerun the checks. Never discard concurrent edits to make a merge pass.
4. On a clean integration branch from the latest `origin/main`, use `git merge --no-ff <topic>`. Review and test that merge. Verify both fetched tips are ancestors of HEAD with `git merge-base --is-ancestor`. For documentation-only changes push the merge to `main` only. For a Windows release use the command below. If a push is rejected, fetch, merge, review, and test again.

## Windows app and automatic updates

Always publish a tested stable GitHub Release for every completed Windows app change so installed copies receive it through the built-in updater. The repository owner has explicitly authorized this recurring action. Once the required checks pass, publish and verify the update without asking for confirmation again. Skip publishing for documentation-only work or when the user asks to keep the change local.

1. Check the current Windows version, GitHub releases, tags and any pending stable runs. Choose an unused version newer than all published and pending builds. Normally increment the patch number. Update `windows/Cargo.toml`, the Capture Studio entry in `windows/Cargo.lock` and `docs/WINDOWS_RELEASE.md`. Keep `README.md` in sync with `docs/STUDIO.md`.
2. Run `python3 tools/test-windows-release.py`. In `windows/`, run `cargo fmt --all -- --check`, `cargo test --locked`, `cargo clippy --locked --target <target> --all-targets -- -D warnings` and `cargo build --locked --release --target <target>`. Use `x86_64-pc-windows-msvc` on Windows or `x86_64-pc-windows-gnu` with a configured cross-toolchain. Fix failures before shipping.
3. Run `python3 tools/ship-windows.py` on the clean, reviewed integration merge (add `--target x86_64-pc-windows-msvc` on Windows). It runs the checks, fetches both tips again, rejects stale history and atomically advances `main` and `windows-stable` to the same tested merge. Recheck the version if another build arrived. Keep the nine Add source choices, editor transforms, mixer, preview, recording and update tests passing.
4. Follow the **Windows stable update** GitHub Actions run for the pushed commit through build, publish and verify. The workflow publishes a public, stable Latest release. Verify that GitHub's latest release points to the new tag and the standalone `Capture-Studio-Windows-x64.exe` matches the tested build. The updater needs that executable and its digest. A ZIP or Actions artifact alone is insufficient.
5. Report the verified version and release link. Users can update in **Settings → Updates → Get latest update** and choose **Install and restart** while idle. If a step is blocked, report the exact failure and release status. Never claim an update is available without verifying it.
