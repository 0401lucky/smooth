# v0.6.4: upstream integration

This is a release of **0401lucky/smooth**, not an upstream release. The parents of the integration are fork v0.6.3 `6060d62e` and upstream main [`bbcdaf1a`](https://github.com/fursonek/smooth/commit/bbcdaf1a2dc7febc5678e9939f3511c590cc67dc). At the cutoff, 51 commits were fork-only and 256 upstream-only. The upstream changelog called its next release “0.7.0 / Not released yet”; we have not assigned that version to this build.

| Area | Compatibility decision |
| --- | --- |
| Floating bar | Use upstream zones, per-monitor configuration, clock/keyboard/device indicators and scrollable app overflow. Keep the original attention dot **and** the fork’s whole-button red highlight, including overflow. Normal activation clears the corresponding window; the alert does not focus it. |
| Start and window grouping | Use the new app and window matcher. A normal-launch action uses a positively identified Start entry, while New window keeps its own arguments. Search can rank previously selected apps and system tools without storing what was typed. |
| Notification area | Accept new hover/balloon handling. Ask already running clients to re-register only after our receiver is ready. Use bounded passes, keep GUID and numeric IDs distinct and wait for real registration rather than guessing click semantics from partial changes. An unresponsive application may still be missing. |
| Windows 10 and icons | Keep trial mode and recovery of Explorer on exit, per-monitor wallpaper fallbacks, bounded icon work and suitable transparent manufacturer artwork in light and dark themes. A hosted Windows Server or Windows 11 ARM64 test is **not** a Win10 22H2 test. |
| Settings and data | Keep Chinese locale aliases, full-width input and old layout/timer choices. Opening or upgrading a config must not enable the new WSL quota source or the fork's opt-in Claude Desktop source. Installation, portable use, and subsequent updates continue to use the fork. |
| Publishing | Only the fork’s repo-scoped workflow creates tags and stages release assets. The public downloads are the x64 EXE, a portable ZIP containing it, and SHA256SUMS.txt. The ARM64 check tests a separate source build; there is no native ARM64 release asset. |

CI verifies the Windows executable, tests the shell with synthetic data on disposable hosted desktops, and exercises the release contract without contacting upstream. The published-upgrade check takes both the previous and new stable tags and downloads the public binaries. Physical Windows 10, user profiles, real WeChat traffic and hardware-only Wi-Fi/Bluetooth operations are outside that CI environment.
