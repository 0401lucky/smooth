# Changing Smooth

Start with [docs/DESIGN.md](docs/DESIGN.md); it is short and says which rules must hold.
Upstream discusses development on [Discord](https://discord.gg/ypYdthMUR6). Changes specific to this fork belong in this repository.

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

## Testing on Windows desktops

| Environment | What the evidence covers |
|---|---|
| Windows 10 22H2 x64 (build 19045) | The 0.6.0 bar started and was installed on one build 19045 desktop, with a few incorrect icons. This does not verify the preview fix, shell recovery or other editions. |
| Windows 11 x64 | The supported desktop. The README records upstream measurements on build 26300; repeat desktop checks for changed behaviour. |
| GitHub Actions (`windows-2025`) | Native x64 build and test on **Windows Server**. Synthetic icons can exercise selection and rendering rules but cannot show how Explorer presents a particular installed app on Windows 10 or 11. |
| Windows 11 ARM64 client (if used for PR checks) | One check runs the x64 release candidate under emulation and records actual interactive coverage. A separate check compiles and launches native ARM64 on that client; it is not a distributed asset. Neither check proves Windows 11 x64 or Windows 10 desktop behaviour. |

Use a separate test account or VM with Explorer. Record the Windows build (`winver`), display scale and Smooth commit or artifact.
Use only software permitted on that machine; a compatibility check does not need your real chats, notifications or clipboard.

1. Quit any running copy of Smooth. From the preview EXE's folder, run `.\smooth.exe --try`. Confirm you can still use the Windows
   taskbar, Windows key and Alt+Tab. Click the Smooth bar's **Start** button to open its menu. On Windows 10, note whether live glass works or falls back to the wallpaper on each monitor; turning off system transparency should give a solid background.
2. Compare a desktop app and a packaged app on the bar with their native taskbar icons. Check pinned/closed, running and closed again;
   don't assume a square background is a fault if it is part of the original artwork. In a light theme, an exact app's light unplated
   icon takes priority. If it has no usable light variant, its regular unplated icon can be used unchanged when legible on light.
   Without suitable artwork, or in Windows high contrast, Smooth leaves the choice to Windows. It never removes a background by colour.
   Compare the **same packaged app** in both themes, including switching themes while it stays pinned or open. Record the theme and display scale.
   If reporting a difference, a cropped pair of icons is enough.
3. End the trial with `.\smooth.exe --quit`. The Windows taskbar should remain usable. Trial mode does **not** exercise taskbar takeover or
   its crash guard. Test normal launch, exit and forced termination separately, **only on a disposable desktop**; check that the original
   taskbar visibility, auto-hide setting and work area return. If needed, run `.\smooth.exe --restore` from the same folder.

On a clean interactive VM with Explorer and no real accounts, run
`python .github/tests/native_trial.py path/to/smooth.exe --disposable-desktop` (see [native trial probe](.github/tests/native_trial.py)).
The probe uses a temporary `SMOOTH_HOME` and synthetic settings; it checks trial launch, exit/termination and taskbar/work-area
preservation, not the painted pixels or the normal-mode watchdog.

For missing **In the background** icons after login, see the [Win10 tray boot checklist](docs/WIN10-TRAY-BOOT-CHECK.md).
It requires an installed, normal-mode autostart on a disposable desktop; a trial run does not exercise tray takeover.

## Before you send a change

```
cargo fmt --all
cargo clippy --workspace --all-targets
cargo test --workspace
```

- Logic belongs in `core`, with a test. A bug that can be tested gets a test that failed before the fix.
- A change to a view comes with a picture: `smooth --render home out.png`, dark and light, and once with `de` or `ru`, whose texts are
  longer. It also says which texts did not fit.
- Nothing may run while nothing happens. After a change to timers or animations, look at the processor time of an idle copy.
- Anything near the taskbar must survive `taskkill /F` at any moment.
- `unsafe` stays in `platform`, `compose` and the few window files of `shell`, close to the call that needs it.
- Texts of the interface go through `tr("…")`. English is the key; the other languages are files in `crates/core/src/lang/`, one line each.
  A sentence with a value in it is one text with `{}`, never pieces put together, because the order of words differs.
- New dependencies need a reason. There are few on purpose.

## Languages

A better translation is a change to one line in one file, and very welcome. Another language is a copy of `lang/pl.txt` and its name in
`languages!` in `i18n.rs`; the list in the settings, the detection of the language of Windows and `--render` pick it up, and a test checks that the file has
everything the others have. At the top of a file:

- `@tags`: what Windows calls the language, such as `zh-TW|zh-HK`. Only needed when it is not the name of the file.
- `@plural`: how many forms a number has: `one`, `one-other`, `french`, `latvian`, `czech`, `polish`, `east-slavic`, `lithuanian`,
  `romanian`, `slovenian` or `arabic`. What each of them means stands at `Rule` in `i18n.rs`. The texts with `one|many` as the key need as many forms.
  The number goes in front, or where a form has `{}`. In Arabic, which has six, a form without `{}` stands alone, as "two windows" is one word.
- `@direction`: `rtl` when it is read from right to left. The whole layout turns around then.
- `@digits`: the first of its ten digits, such as `۰`, if they are not `0` to `9`. In the texts themselves write `0` to `9`; they are changed when they are
  shown, and where the region of Windows wants others, it has them.
- `@half_days`: a time in the morning and one in the afternoon on a clock with 12 hours, such as `上午{}|下午{}`. Without it they are `{} AM` and `{} PM`.
- `@long_date`, `@month_year`, `@months` (as in a date), `@months_nominative` (on their own), `@days`, `@days_short`, `@units`.
- `@percent`, `@pair` and `@first_day`, only where they differ: `%{}` in Turkish, `{} : {}` with a no-break space for a name and what is said about it in
  French, which sets the colon apart, and `1er` for the first day of a month.
- `@add_…`: words that are understood when somebody adds an appointment or starts a timer, with commas between them. `@add_short` are those names of days
  that are also ordinary words, `@add_joiners` the words in front of a day or a time ("on", "at"), `@add_at` those of them that only stand before a time.
  `@add_plain` are words that make an hour of a mere number beside a day or at the end ("tomorrow at 5"), `@add_midday` those for 12:00, and
  `@add_tonight` those for the evening of today ("heute Abend"). `@add_half` adds half an hour behind an hour ("y media"), `@add_more` are words behind it that
  say there is more to come, which is not understood ("a las 9 menos cuarto"), and `@add_endings` what is put behind a number ("15 te").
  `@add_months` are short names of months, besides the ones above, `@add_ordinals` what stands behind the number of a day ("5th"), and `@add_of` what
  stands between the day and the month ("5 de enero"). `@add_date_joiners` go with a date, but not with other days and times ("no dia 5 de março"),
  and `@add_year` stands behind a year. After one of the `@add_articles` a short name of a day is an ordinary word ("the sun", "la mer"). Leave out what the language does not have.

Look at the result with `smooth --render settings-general out.png de`, and at narrow places such as `quick`, `home`, `settings-bar` and `settings-ai`.
The command names the texts that were cut. For Simplified Chinese, edit `crates/core/src/lang/zh-cn.txt` and check both themes, e.g.
`smooth --render quick quick-zh.png zh-CN`. Leave placeholders, application and device names, SSIDs and user content intact.
The fork's earlier Simplified Chinese catalogue drew on [niufox’s upstream contribution](https://github.com/fursonek/smooth/pull/484);
the 0.6 catalogues and their contributors are credited in the [changelog](CHANGELOG.md).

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
   check the version and notes. Starting with 0.6, expect `smooth.exe`, `smooth-x64.zip` and `SHA256SUMS.txt`.
   The ZIP must hold the same `smooth.exe` at its root. Older fork updaters need the standalone EXE under that exact name.
   Only publish as the latest stable release after checking the draft. This fork does not announce releases to the upstream Discord.

维护者：日常试用只需运行 **ci**。正式发布时，在 Actions 的 **Draft Windows release** 手动运行工作流，选择 `main` 并输入与项目版本号一致的
标签（格式为 `vX.Y.Z`），也可以按上文直接推送标签。工作流验证 Windows 构建、版本、校验和及更新日志后才会创建标签（手动模式）和草稿。
成功后在 **Releases** 检查草稿中的 `smooth.exe`，确认无误再发布为最新稳定版。草稿、预发布版及不高于当前版本的版本均不会作为程序内更新提供。

To check a published 0.6 or newer package, download its files from the same fork release. Compare the SHA-256 from
`Get-FileHash .\smooth.exe -Algorithm SHA256` (or the ZIP) with its entry in `SHA256SUMS.txt`; to verify the build provenance, use
`gh attestation verify smooth.exe --repo 0401lucky/smooth` (or substitute `smooth-x64.zip`). A matching hash checks the
download; provenance identifies the repository that built it. Neither is a Windows code-signing certificate.

After publishing, you can run **ci** manually on `main` with `upgrade_from` set to the previous stable tag and `upgrade_to` to the new Latest tag (both include the `v`). The optional, read-only Windows job checks the public files, then uses the **old, unmodified release** to click **Settings → About → Update now**. It checks portable and installed copies, original path, new process, preserved synthetic settings and the installed version in Windows. It cannot publish or change a release. Leave both inputs blank for ordinary CI.

An interrupted run may have created the tag or draft. Prefer **Re-run failed jobs** to reuse the tested artifact from the same run; the workflow never
moves a tag or replaces an asset. An existing draft must have identical notes and the exact tested executable; if its asset is incomplete, inspect the
draft rather than overwriting it.

Do not reuse a version tag or replace a published asset. To correct an already published build, ship a higher version: clients do not downgrade.

## Reporting a problem

Say which build of Windows you have (`winver`), how many screens and at what scaling, and whether it also happens with `--try`. If Smooth ended by itself,
add `%LOCALAPPDATA%\Smooth\crash.txt`.

## Licence

Contributions to `motion`, `shapes` and `compose` are under MIT or Apache-2.0, at the choice of whoever uses them; everything else is under GPL-3.0.
