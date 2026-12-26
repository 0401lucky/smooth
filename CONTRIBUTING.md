# Changing Smooth

Start with [docs/DESIGN.md](docs/DESIGN.md); it is short and says which rules must hold.

## Building

[Rust](https://rustup.rs) and the Visual Studio C++ build tools are all that is needed.

```
cargo build -p smooth-shell --profile fast     builds in seconds, runs like the release
target\fast\smooth.exe --try                   beside your taskbar, no keys taken
```

Please use `--try` while working. If you do hide the taskbar and something goes wrong, `smooth --restore` brings it back.

## Building on GitHub

For a Windows x64 build without a local toolchain, open [Actions → ci](https://github.com/0401lucky/smooth/actions/workflows/ci.yml).
Pull requests and pushes to `main` run it automatically when Actions is enabled. A maintainer can also choose **Run workflow** and select a branch.
Sign in, open the successful run for the commit you want and download **Artifacts → smooth-x64**. Unzip it to get `smooth.exe`.
This builds a preview; it does not create a tag or a Release. CI builds the distributed EXE with a static MSVC runtime and checks that
it has no Visual C++ redistributable DLL imports. It also executes the Chinese and English command help with isolated settings.

首次在 fork 使用时，如果 **Actions** 页提示尚未启用工作流，需由维护者先启用。手动的 **Run workflow** 按钮要等包含
`workflow_dispatch` 的 `ci.yml` 合入默认分支后才会出现。仅下载预览包无需发布版本。

## Before you send a change

```
cargo fmt --all
cargo clippy --workspace --all-targets
cargo test --workspace
```

- Logic belongs in `core`, with a test. A bug that can be tested gets a test that failed before the fix.
- A change to a view comes with a picture: `smooth --render home out.png`, dark and light, and once with `pl`, since Polish texts are longer.
- Nothing may run while nothing happens. After a change to timers or animations, look at the processor time of an idle copy.
- Anything near the taskbar must survive `taskkill /F` at any moment.
- `unsafe` stays in `platform`, `compose` and the few window files of `shell`, close to the call that needs it.
- Texts of the interface go through `tr("…")`. English is the key; Polish is in `crates/core/src/pl.txt`, one line each. Another language is
  one more such file. Simplified Chinese is in `crates/core/src/zh-CN.txt`. Keep English keys and placeholders intact;
  never translate app names, device names, SSIDs or user content. To inspect the quick settings in Chinese, run
  `smooth --render quick quick-zh.png zh-CN` (add `light` for the light theme).
  The Chinese catalogue builds on [niufox’s translation for upstream Smooth](https://github.com/fursonek/smooth/pull/484).
- New dependencies need a reason. There are few on purpose.

## Making a release

Releases belong to [0401lucky/smooth](https://github.com/0401lucky/smooth/releases). Unlike CI artifacts, a published Release keeps the program available
to everyone and makes it eligible for in-app updates. The release workflow prepares a **draft**; a maintainer decides when to publish it.

1. Choose a new, higher `X.Y.Z` version. Write its notes under `## X.Y.Z` at the top of [CHANGELOG.md](CHANGELOG.md), set the same workspace
   version in `Cargo.toml`, and run `cargo check` to update `Cargo.lock`. Have these changes reviewed and included on the fork's default branch before tagging.
2. Test the CI build from that exact commit. On [Actions → Draft Windows release](https://github.com/0401lucky/smooth/actions/workflows/release.yml),
   choose **Run workflow**, select `main` and enter the exact stable tag `vX.Y.Z`. This builds and tests the selected commit, verifies the version,
   checksum and notes, then creates the tag and stages its draft. If `main` moves during the run, it stops instead of tagging a different commit.
   Alternatively, create and push **only that tag** to `0401lucky/smooth` (`git tag vX.Y.Z <tested-commit>` then `git push origin vX.Y.Z`;
   check that `origin` is your fork). Both paths prepare a draft, never publish it automatically.
3. Wait for the release workflow to succeed. Open the draft under **Releases**,
   check the version, notes and **Assets → smooth.exe**, and keep the asset name unchanged. Publish it as the latest stable release when ready.

维护者：日常试用只需运行 **ci**。正式发布时，在 Actions 的 **Draft Windows release** 手动运行工作流，选择 `main` 并输入与项目版本号一致的
标签（格式为 `vX.Y.Z`），也可以按上文直接推送标签。工作流验证 Windows 构建、版本、校验和及更新日志后才会创建标签（手动模式）和草稿。
成功后在 **Releases** 检查草稿中的 `smooth.exe`，确认无误再发布为最新稳定版。草稿、预发布版及不高于当前版本的版本均不会作为程序内更新提供。

An interrupted run may have created the tag or draft. Prefer **Re-run failed jobs** to reuse the tested artifact from the same run; the workflow never
moves a tag or replaces an asset. An existing draft must have identical notes and the exact tested executable; if its asset is incomplete, inspect the
draft rather than overwriting it.

Do not reuse a version tag or replace a published asset. To correct an already published build, ship a higher version: clients do not downgrade.

## Reporting a problem

Say which build of Windows you have (`winver`), how many screens and at what scaling, and whether it also happens with `--try`. If Smooth ended by itself,
add `%LOCALAPPDATA%\Smooth\crash.txt`.

## Licence

Contributions to `motion`, `shapes` and `compose` are under MIT or Apache-2.0, at the choice of whoever uses them; everything else is under GPL-3.0.
