<p align="center"><img src="docs/images/banner.webp" width="100%" alt="The bar over three wallpapers: its glass takes their colours while the pill shows music, a message and the volume"></p>
<h1 align="center">Smooth</h1>
<p align="center">A shell for Windows 11: a floating bar of glass islands, and one pill that grows into whatever you need.</p>
<p align="center"><a href="https://github.com/0401lucky/smooth/releases/latest">Download this fork</a> · <a href="https://discord.gg/ypYdthMUR6">Upstream Discord</a> · <a href="CHANGELOG.md">What is new</a></p>

![Dark theme: quick settings, home panel and Start above the bar](docs/images/dark.jpg)

Smooth takes the place of the taskbar, the Start menu, Alt+Tab and the quick settings. It is one native program
written in Rust, drawn by the compositor that Windows itself uses. No browser engine, no background service, no account.

> **State: based on upstream 0.7, early.** It runs, and it is careful with your taskbar, but it is young, so expect
> rough edges. `smooth --try` starts it beside the Windows taskbar without taking over its shortcuts.

<p align="center"><a href="https://discord.gg/ypYdthMUR6"><img src="docs/images/discord.webp" width="100%" alt="Join us on Discord: get help, show your desktop, talk to the people who build it"></a></p>

## 简体中文

Smooth 内置简体中文和繁體中文，不需要另外安装语言包。在 **Settings → General → Language**（设置 → 常规 → 语言）选择 **简体中文**，
也可以保留 **Automatic**，让 Smooth 跟随 Windows 的简体中文显示语言。应用名、无线网络名、设备名以及通知、剪贴板、日历等外部内容保持原样。

Claude 桌面客户端的本地额度来源与 WSL 中的 T3 Code 额度来源分别默认关闭，旧版升级后不会自动开启；需要时可在 **设置 → AI 额度** 分别开启。

**下载：** 在[本 fork 的 Releases](https://github.com/0401lucky/smooth/releases) 中，展开最新稳定版的 **Assets**，下载 `smooth.exe`。
要试用尚未发布的改动，可以登录 GitHub，从[本 fork 的 CI](https://github.com/0401lucky/smooth/actions/workflows/ci.yml) 中选中所需分支上成功的构建，
在 **Artifacts** 下载并解压 `smooth-x64`。这是有保留期限的预览构建，不是正式版。

本分支保留窗口黄点和红色高亮、Chrome 启动入口与托盘找回；也可把悬浮栏放在屏幕两侧。详见[本分支更新日志](CHANGELOG.md)。

正式支持的系统是 **Windows 11 x64**。Windows 10 22H2 x64 的兼容性仍在验证中：0.6.0 已在一台 22H2 设备上启动并安装，但个别应用图标显示异常。
想试用时，先退出已运行的 Smooth，再在 EXE 所在目录运行 `.\smooth.exe --try`。这会保留 Windows 任务栏和系统快捷键；用 `.\smooth.exe --quit` 退出，无需安装。
对于打包应用，Smooth 会优先使用该应用自带、适合当前浅色或深色主题的无底板任务栏素材；高对比度模式或找不到合适素材时沿用 Windows 图标，不随壁纸色彩重染图标。

如果后台窗口请求 Windows 闪动任务栏，悬浮栏会高亮对应应用。原来的黄点和红色高亮不依赖托盘图标。也可在设置中主动开启托盘闪烁提示：它只表示应用请求注意，不是未读计数，不读取聊天记录。

这个版本只从 `0401lucky/smooth` 检查更新；
已经使用本 fork 的正式版时，可在 **设置 → 关于** 检查更新；CI 预览包不会在这里出现。上游原版需要先手动换成本 fork 的程序。维护者可[在云端构建和发布](CONTRIBUTING.md#making-a-release)。

Chrome 已在运行时，右键悬浮栏里的浏览器图标，选择 **Google Chrome**，不用先按 Win 再找浏览器。
这会像点开始菜单里的同名入口一样启动；是否显示“谁在使用 Chrome？”由 Chrome 决定。原来的 **新窗口** 仍然保留。

## What it does

**The bar** has one island per thing: apps, date and weather, memory, processor, graphics card, disks, network, AI plan
limits, GitHub activity, screen time, wallpaper. Drag islands and apps to reorder them, within the middle of the bar or to one of its
ends, or put them all on one strip of glass from side to side. Icons grow under the pointer, windows show live previews
that can be dragged to where the window should go, a window asking for attention keeps its yellow dot and lights its app button in red. It appears on every screen, at
the bottom, at the top or upright at one of the sides. It can hide by itself, always or only while a window reaches it:
touch the edge of the screen and it comes out from under the pointer, spreading to both sides. If you like, it also comes out
when a program wants you.

To launch a running app from Start without opening Start, right-click its icon on the bar and choose its name.
For example, **Google Chrome** launches the matching Start entry; Chrome decides whether to show its profile picker.
**New window** still uses the bar item's original target. If there is no clear Start entry, only the usual actions appear.

Hover over a player on the bar to play, pause or skip tracks from its window preview. Smooth shows the controls the
player offers to Windows when it can match the app to a single media session. Turn off *Settings → Home panel → Music*
to hide these controls.

**It answers to the touch.** Icons give way when pressed and hop when they open something, until its window is there. Buttons
light up from the point of the click, islands rise to meet the pointer. There is a calm style without the bounces, and
three speeds.

**The pill** in the middle shows what matters now: the music with a live sound wave, a running timer, the next event, a
notification, a volume change, a microphone or camera in use, a login code to copy. Click it and it becomes the home panel:

- player with seeking, a volume of its own and, if you switch them on, the words of the song; timer, stopwatch and focus mode;
- stash: the last things you copied, and files you dropped on the pill, ready to be dragged out again into any program;
- to-do list, notifications, calendar. “Dentist at 3 pm tomorrow” is enough to add an event. The pill can remind you a few
  minutes before one, and when it is a video call, a click joins it. The days of a second calendar can stand below those of the
  month: the Persian, Islamic or Hebrew one, or the lunar one of China, Vietnam or Korea. The first three can also count the months.

**What you copied** opens with <kbd>Win</kbd>+<kbd>V</kbd>: texts, links, colours, files, and pictures you can actually see.
Type to search, arrows to choose, and <kbd>Enter</kbd> puts it right where you were typing. What you use often can be kept for good.
The text in a picture can be copied, and a link becomes a QR code for your phone. How many things stay, and for how long, is up to you.

**A screenshot** flies into the pill and waits there for a few seconds. Drag it straight into a chat or a folder, or point at it for a
closer look and draw on it. If you do nothing, it goes away by itself, and is in the list if you need it later.
A finished download can wait there in the same way, if you switch that on under *Settings → Notifications*.

![The clipboard list and a screenshot in the pill](docs/images/clipboard.jpg)

**Start and search** open with the Windows key: apps, Steam games, programs on your desktop, settings, the tools of Windows such as
the Device Manager, files, sums (`today + 90` too), a few words with a meaning of their own (`timer 10`, `yt lo-fi`, `gh rust`), and the web. A right click on an app pins it, runs it as administrator, shows where
its file is, or uninstalls it. One slip of the fingers does no harm, nor does Russian typed on the English layout or the other way round.
Start can rank previously chosen apps and Windows tools without saving what you typed. Drag pinned apps to reorder them, or drop one onto another to make a folder.
All apps can be shown as tiles or as an alphabetical list. Choose where Start opens and which search engine it uses.

**Alt+Tab** shows live windows. Type to filter, press a number to jump, Delete or Ctrl+W to close.

**On a touch screen** a tap is a click, a finger that rests opens the menu, and lists scroll with it and go on when they are pushed.
Tapping a text field calls the keyboard of Windows, and the bar and its panels move above it.

**AI plan limits** of all your accounts are one small mark on the bar, a ring for each that empties as the plan is used,
quiet until little is left. A click shows how much of every limit is left, when it starts over, and whether it will last at
this pace. Use rings, numbers or names, show the session and the week together, or group accounts by service.
Local sources include [T3 Code](https://github.com/pingdotgg/t3code), Claude Code, Codex and, if you enable them, Claude Desktop or Orca.
Reading T3 Code quotas from a running WSL distribution is a separate opt-in. You can also supply [a file or URL of your own](#limits-from-anywhere).

**Agents.** If you let several of them work in T3 Code, the pill can tell you when one is done, has a question or needs your
permission, and a click opens that thread. Sessions of GitHub Copilot, in its app or in a terminal, and those of OpenCode or OpenChamber can do the same. Off until you switch it on
under *Notifications*.

**Quick settings** hold Wi-Fi, Bluetooth with the batteries of your devices, sound output, a volume for every app, brightness
(external monitors too), power mode, colour picker, night light, and the icons other programs keep in the notification area.
The tiles can be chosen and put in order under *Settings → Quick settings*, where more of them wait: dark mode, airplane mode,
hotspot, VPN, battery saver, muting the microphones, and what a second screen shows, as with <kbd>Win</kbd>+<kbd>P</kbd>.
While a USB stick, a card or an external disk is plugged in, it has a line there to open or eject it.

**The language of the keyboard** stands next to them as soon as you have more than one: a click opens the list, the wheel
goes to the next. The clock can have seconds and other dates, the batteries of your Bluetooth devices can be small rings, and what
you do not need can be hidden, all under *Settings → Islands*.

![Light theme: weather, home panel and Start](docs/images/light.jpg)

Colours follow the wallpaper. There is a dark and a light theme, keyboard control everywhere, names and values for screen readers,
and no movement when Windows is told to show no animations, or when you switch them off in Smooth alone.
While Windows saves energy, Smooth does too: calmer, with glass made from the wallpaper and nothing that keeps moving.
If you use a contrast theme in Windows, Smooth takes on its colours, with plain backgrounds instead of glass and outlines around cards,
buttons and fields.

**Languages:** English, Bahasa Indonesia, Català, Čeština, Dansk, Deutsch, Eesti, Español, Français, Hrvatski, Italiano, Latviešu, Lietuvių,
Magyar, Nederlands, Norsk bokmål, Polski, Português, Română, Slovenčina, Slovenščina, Srpski, Suomi, Svenska, Tiếng Việt, Türkçe, Ελληνικά,
Български, Қазақша, Русский, Українська, العربية, فارسی, हिन्दी, বাংলা, ไทย, 日本語, 简体中文, 繁體中文 and 한국어. Arabic and Persian turn the layout around,
from right to left. Smooth follows the display language of Windows, or the one you choose under *Settings → General*. A better word or another
language is [a small change](CONTRIBUTING.md#languages).

| Keys | |
|---|---|
| <kbd>Win</kbd> or <kbd>Ctrl</kbd>+<kbd>Esc</kbd> | Start and search; <kbd>→</kbd> at the end of what you typed reaches the buttons of the chosen result |
| <kbd>Win</kbd>+<kbd>1</kbd>…<kbd>9</kbd> | that app on the bar; with <kbd>Shift</kbd> a new window |
| <kbd>Win</kbd>+<kbd>A</kbd> | quick settings |
| <kbd>Win</kbd>+<kbd>X</kbd>, or a right click on Start | the tools of Windows, a terminal, and shutting down |
| <kbd>Win</kbd>+<kbd>N</kbd> | notifications in the home panel |
| <kbd>Win</kbd>+<kbd>Ctrl</kbd>+<kbd>V</kbd> | volume of each app, and where the sound goes |
| <kbd>Win</kbd>+<kbd>B</kbd> | focus the first notification-area icon in quick settings, or behind the arrow of the tray icons. Use the arrows to choose one and <kbd>Shift</kbd>+<kbd>F10</kbd> or the Menu key to open its menu |
| <kbd>Win</kbd>+<kbd>V</kbd> | what you copied; <kbd>Ctrl</kbd>+<kbd>Enter</kbd> copies it without pasting, <kbd>Ctrl</kbd>+<kbd>P</kbd> keeps it, <kbd>Ctrl</kbd>+<kbd>Tab</kbd> shows only pictures, texts or files |
| <kbd>Alt</kbd>+<kbd>Tab</kbd> | windows |
| wheel over the pill or the status | volume. *Settings → Bar → Mouse wheel over the bar* makes it switch virtual desktops instead, over every island |
| middle click on an app | new window by default. Turn on *Settings → Apps and windows → Middle-click to close an app* to close all its windows instead |
| drag a pinned app in Start | put it where you like; dropped on another app it makes a folder. <kbd>Ctrl</kbd> with an arrow does the same without a mouse |
| <kbd>Shift</kbd>+click on an app | new window |
| wheel over an app | goes through its windows or changes its volume, once *Settings → Apps and windows → Scrolling over an app* says so |
| click on an app with several windows | the next one. *Settings → Apps and windows → Several windows of an app* can show all of them instead, or give each an icon |
| drag a window's preview | move the window there, also to another screen; <kbd>Esc</kbd> puts it back |
| drop a file on an app | the app opens it. Wait instead, and its window comes forward, or its windows to choose from; over *Show desktop* the desktop does |
| drop a program or a shortcut between the apps | it is pinned there |
| right click | menu; <kbd>Shift</kbd>+right click on a notification-area icon to pin it, unpin it or end its program |
| <kbd>Shift</kbd>+*Restart* | restart into the recovery options of Windows |

Each of these can be handed back to Windows in the settings.

Turn on *Settings → Bar → Floating panels* to open Start, search, quick settings and other panels above the bar without moving its icons.
If the bar is at the top, panels open below it. Turn the switch off to let the islands expand again.

To show the bar on the main monitor alone, turn off *Settings → Bar → On every screen*. With a bar on every screen, *Open apps* below it chooses
whether each shows all open apps or only those with a window on that screen. With several monitors, *Settings for* at the top of the pages *Bar*
and *Islands* chooses one of them: whether it has a bar, when that hides, and which islands are left out there.

Turn on *Settings → Islands → Show desktop* for a button in the corner that works like <kbd>Win</kbd>+<kbd>D</kbd>.
Click it to show the desktop and click again to bring your windows back. Drag it along the bar to move it.

*Settings → Islands → Virtual desktops* shows them as dots or numbers. Click one to go there, or the one you are on for Task View. The wheel
goes to the next, and a right click opens a menu to add or close one.

If an open window is missing from the bar and Alt+Tab, look under *Settings → Apps and windows → Always show*. Apps that ask to be left out are listed
there, and so are overlays that let clicks through. Switch one on to see its windows.

To keep a notification-area icon on the bar, open quick settings and drag it there, or choose *Pin icons* beside *In the background*.
You can also use *Settings → Islands → Tray icons*, where icons you never need can be hidden. Pinned icons appear together while their
apps are running. Drag them to change their order or to take one off the bar, and the rim of the group to move it. When space runs out,
select the count to see the rest in quick settings. If a click on an app that only runs in the notification area starts a second one, choose
*Open by its tray icon* in its menu on the bar. Switch on *An arrow for the other tray icons* there to open all that are not pinned
in a small panel at the bar instead.

If a message shows twice, as a banner of Windows and in the pill, choose one of them under *Settings → Notifications*. To keep the pill,
switch on *Hide the banners of Windows*. To keep the banners, set *Show new ones* to *Off*. If you turn off the banners of an app in Windows itself,
leave its notifications in the notification center on: Smooth reads them there.

A right click on a message, in the pill or in the home panel, keeps its app quiet from then on. If it only said that a window or an icon flashes, that
alone can be ignored. *Settings → Notifications* lists both.

## Your taskbar always comes back

Replacing a part of the system is only acceptable if it can never leave you without one.

- What the taskbar was like is written down **before** it is hidden.
- A second, tiny process waits for the first. When Smooth quits, crashes or is killed, even together with its process tree, that one
  puts the taskbar back. After a crash it also starts Smooth again, unless it had been running for less than a minute.
- No system file is touched, nothing is injected into other programs, no administrator rights are needed.
- If all else fails: `smooth --restore`.

## Getting it

Download `smooth.exe` from **Assets** on [this fork's latest stable release](https://github.com/0401lucky/smooth/releases/latest).
For an unreleased change, use a [CI build](CONTRIBUTING.md#building-on-github). The program is one file:

```
smooth.exe --try        beside the Windows taskbar, no keys taken
smooth.exe              the real thing
smooth.exe --install    copies it to your programs, with a shortcut
```

The last one is also a button under *Settings → General* while Smooth is not installed.

The file has no Authenticode signature, so Windows may warn about it the first time. To build it yourself, get [Rust](https://rustup.rs) and the
Visual Studio C++ build tools, and run `cargo build --release`; the program is then in `target\release`.

**If Microsoft Defender calls it a trojan**, first check that your file is the published one. In PowerShell, this should print the sum
listed for `smooth.exe` in `SHA256SUMS.txt` on [the same fork release](https://github.com/0401lucky/smooth/releases):

```
(Get-FileHash .\smooth.exe -Algorithm SHA256).Hash
```

If it differs, do not run the file. A matching hash shows that you have the published bytes; it does not establish that a detection is a false positive.
Leave Defender enabled. If it blocks this file, keep it quarantined while you or Microsoft investigate.

For fork releases from 0.6.0 onward, you can verify that GitHub built the download from this repository:
`gh attestation verify smooth.exe -R 0401lucky/smooth`. This is build provenance, not a Windows code-signing certificate.

`--quit` ends it, and `--uninstall` (or *Installed apps* in Windows) removes it, with everything it added elsewhere. Settings, to-dos and the rest live in
`%LOCALAPPDATA%\Smooth`; `config.toml` can be edited by hand, and a change counts as soon as the file is saved. They are only deleted if you say so.
*Settings → Privacy* writes the settings into a file for another PC, and reads them from one.

Windows 11 x64 is the supported desktop (tested upstream on build 26300). Windows 10 22H2 x64 compatibility is experimental:
0.6.0 started and was installed on one build 19045 desktop, with some icons drawn incorrectly. To try a preview, quit any running copy first
and use `--try`. For checks beyond startup, see [Testing on Windows desktops](CONTRIBUTING.md#testing-on-windows-desktops).

**Updates** come from inside. When there is a new version, the pill says so; a click shows what is new, and *Update now* brings
it. Smooth is back within a second or two, with the timer still running. If the new version does not start, the old one takes its place
again. Nothing is installed without that click, and *Settings → About* has a switch to stop looking.

## What it costs

Upstream measured its own release build on a Ryzen 7 9800X3D, Radeon RX 7900 XTX and Windows 11 build 26300 in December 2026. These are not measurements of the fork. Its EXE size is listed on [each fork release](https://github.com/0401lucky/smooth/releases).

| | |
|---|---|
| Program file | 4 MB, nothing beside it |
| From starting it to seeing the bar | 120–150 ms |
| Private memory, one 1080p screen | 20 MB; 44 MB after Start has shown its apps |
| Private memory, three screens | 26 MB |
| Processor while nothing is touched | 0.2–0.4 % of one core (of sixteen), with the memory, processor and disk islands on |
| The guard process | under 1 MB |

The interface sleeps between events, and the compositor moves things at the refresh rate of each screen without it. Processor
time at rest comes from reading the load for the islands every two seconds, and from the sound wave while music plays.

## Privacy

There is no telemetry and no account. One thing is on from the start, and can be switched off under *Settings → About*: a few times a
day Smooth asks GitHub whether there is a new version. GitHub sees what it sees of every visitor, an address and the name of the program. Everything
else talks to the network only once you switch it on:

| | |
|---|---|
| New versions | a request to [this fork on GitHub](https://github.com/0401lucky/smooth/releases) |
| Weather, and the air if you ask for it | what you type to find your town, then its coordinates (or those of where you are, to about a kilometre, if you choose that), to [Open-Meteo](https://open-meteo.com) |
| GitHub activity | your public contributions page, once you enter a user name |
| Calendars | the `.ics` addresses you add |
| Lyrics | title and artist of each song you play, once, to [LRCLIB](https://lrclib.net) |
| AI plan limits | the `https://` addresses you add, if any; Claude Code and Codex ask their own makers when you let Smooth start them |

Login codes are found by looking at notifications on your computer, stay there, and are never written to the disk unless you
pin one. The clipboard list, pictures included, is a folder on your computer and nothing else. In the default storage location, new images and the history index are protected for your Windows account. A picture you export or drag out is an ordinary file. A custom SMOOTH_HOME is portable and not encrypted by this feature. It can be switched off, and
leaves out what password managers mark as private. By default it also skips text that looks like an access key.
AI quota data can come from local files and an optional Claude Code status line. Claude Desktop, T3 Code inside WSL and Orca have separate opt-ins.
Smooth only runs Claude Code or Codex to ask for a fresh reading if you turn on the corresponding option. The CLI uses its own sign-in.
The pictures of people in notifications come from the list Windows keeps, which
is only read while the home panel, the pill or login codes need it.

A program in the place of the taskbar sees more than most. None of this leaves your computer:

- **Keys.** To answer <kbd>Win</kbd>, <kbd>Alt</kbd>+<kbd>Tab</kbd>, <kbd>Win</kbd>+<kbd>V</kbd> and the volume keys before Windows does, every key passes through
  [a hook](crates/platform/src/keys.rs), which some virus scanners warn about. It knows which keys are down, picks out its shortcuts and lets the rest through;
  only while the window switcher is open it takes what you type there. It is gone once the Windows key, Alt+Tab, the volume keys, Win+V and *Small changes*
  are switched off. The colour picker has one of its own while you choose.
- **Sound.** While the wave of the music is on the screen, Smooth measures what the speakers play. Nothing is kept but the height of five bars. It never
  records a microphone or a camera, and only asks Windows which programs do.
- **Screen.** Windows draws the previews of windows itself, without giving Smooth the pictures. Only the colour picker looks at the screen, at the one point
  under the pointer.
- **Files of others.** The list of notifications of Windows, the recent files, the names of new downloads if you want to be told, the lists of games of Steam, and
  what T3 Code, the Claude app, Codex, Copilot, OpenCode and Orca keep about limits and sessions. Changed are only the status line of Claude Code when you connect it, with a copy of the old
  file beside it, and the shortcut to a recent file that you take off the list.

## Several accounts of Claude Code

If you keep them apart with `CLAUDE_CONFIG_DIR`, each account shows up on its own, named after its folder: `.claude-work` is *Claude work*.
Smooth connects one folder by itself. For the others, copy the `statusLine` part of that `settings.json` into theirs. Claude Code inside
WSL can use the same command, with the path of Linux and `WSLENV=CLAUDE_CONFIG_DIR` in front of it.

## Limits from anywhere

*Settings → AI limits → Something else* takes the path of a JSON file or an `https://` address. Whatever can write this
can put a limit on the bar:

```json
{
  "name": "Budget",
  "windows": [{ "label": "Tokens", "used": 40, "of": 200, "resets_at": "2027-02-01", "minutes": 43200 }]
}
```

`used` is a percentage unless there is an `of`. `resets_at` is a date or Unix seconds, `minutes` is how long the limit runs; both
may be left out. For several accounts, give a list of these, or `{"accounts": [...]}`. The file is read again as soon as it changes, an address every five minutes.

Where you pay by use there is no share, only what is left. Give that instead, or next to the windows:

```json
[
  { "name": "API", "balance": 12.40, "currency": "USD" },
  { "name": "Work", "maker": "Claude", "windows": [{ "label": "Spending", "used": 250, "of": 1000, "currency": "USD" }] }
]
```

`currency` is a code of three letters, or a word such as `credits`. `maker` names the service an account belongs to, so that accounts of one
service stand together. What [DeepSeek](https://api-docs.deepseek.com/api/get-user-balance/) and
[OpenRouter](https://openrouter.ai/docs/api/api-reference/credits/get-remaining-credits) answer to a question for the balance is understood as
it is: a script that asks them every now and then and saves the answer is enough. The key stays with that script; Smooth has no place for one,
and it does not belong into an address either. What `agy usage --json` of Antigravity prints is understood in the same way. Smooth does not start
that one, because Google does not want other programs to.

## Known limits

- A background app that never re-registers its notification-area icon when Windows asks may not reappear after startup. Smooth cannot reconstruct the icon safely from updates alone.
- Virtual desktops and Win+Tab stay with Windows. The optional desktop island uses Windows shortcuts, which do not work while an elevated program is in front.
- Night light has no public interface. Its tile switches it as long as Windows writes it down the way it does today, and
  otherwise opens the page Windows has for it. Casting has none either, so that tile always opens the page.
- While a program that runs as administrator is in front, Windows keeps its keys from normal programs, and some games do the same. The Start
  menu of Windows may be seen there for a moment before the one of Smooth takes its place, and Alt+Tab is the one of Windows.
- Some parts have only been tested with made-up data, because the computer they were written on does not have the hardware:
  battery, laptop brightness, joining a Wi-Fi network.
- Touch screens have been tried on one computer only. Not tried at all: input method editors, games in exclusive full screen.

## The code

| | |
|---|---|
| [`crates/motion`](crates/motion) | springs that can be interrupted at any moment |
| [`crates/shapes`](crates/shapes) | colours, palettes from a wallpaper, rectangles |
| [`crates/compose`](crates/compose) | glass, shadows, text and springs on the Windows compositor |
| [`crates/core`](crates/core) | everything decided without asking Windows; fully unit-tested |
| [`crates/platform`](crates/platform) | windows, sound, media, notifications, network, taskbar |
| [`crates/shell`](crates/shell) | the program |

[docs/DESIGN.md](docs/DESIGN.md) explains how it works and why. [CONTRIBUTING.md](CONTRIBUTING.md) says how to change it.
The film and the banner above are code too: see [`film`](film).

## Licence

The program is free software under the [GNU GPL, version 3](LICENSE). `motion`, `shapes` and `compose` can be used in anything, under
MIT or Apache 2.0. Weather data by [Open-Meteo](https://open-meteo.com), CC BY 4.0.

Smooth is an independent project, not affiliated with or endorsed by Microsoft. Windows is a trademark of Microsoft.
