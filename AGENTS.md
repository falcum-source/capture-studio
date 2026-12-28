# Capture Studio

## Windows app and automatic updates

The Windows app lives on `origin/windows-stable` in `falcum-source/capture-studio`. Fetch the latest branch before editing. If the checkout starts on `main`, use a separate worktree based on `origin/windows-stable`. Preserve existing changes.

Always publish a tested stable GitHub Release for every completed Windows app change so installed copies receive it through the built-in updater. The repository owner has explicitly authorized this recurring action. Once the required checks pass, publish and verify the update without asking for confirmation again. Skip publishing for documentation-only work or when the user asks to keep the change local.

1. Check the current Windows version, GitHub releases, tags and any pending stable runs. Choose an unused version newer than all published and pending builds. Normally increment the patch number. Update `windows/Cargo.toml`, the Capture Studio entry in `windows/Cargo.lock` and `docs/WINDOWS_RELEASE.md`. Keep `README.md` in sync with `docs/STUDIO.md`.
2. Run `python3 tools/test-windows-release.py`. In `windows/`, run `cargo fmt --all -- --check`, `cargo test --locked`, `cargo clippy --locked --target <target> --all-targets -- -D warnings` and `cargo build --locked --release --target <target>`. Use `x86_64-pc-windows-msvc` on Windows or `x86_64-pc-windows-gnu` with a configured cross-toolchain. Fix failures before shipping.
3. Commit only intended release files. Fetch again and integrate any newer stable changes before publishing. Recheck the version and rerun checks if the code changed. From a clean Windows stable checkout, push with `git push origin HEAD:refs/heads/windows-stable`. Never force-push. For a full development checkout, use `python3 tools/ship-windows.py` to publish the allowlisted snapshot instead. Keep this file in its `PUBLIC` list.
4. Follow the **Windows stable update** GitHub Actions run for the pushed commit through build, publish and verify. The workflow publishes a public, stable Latest release. Verify that GitHub's latest release points to the new tag and the standalone `Capture-Studio-Windows-x64.exe` matches the tested build. The updater needs that executable and its digest. A ZIP or Actions artifact alone is insufficient.
5. Report the verified version and release link. Users can update in **Settings → Updates → Get latest update** and choose **Install and restart** while idle. If a step is blocked, report the exact failure and release status. Never claim an update is available without verifying it.
