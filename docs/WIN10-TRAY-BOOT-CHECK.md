# Windows 10 22H2 托盘自启动验收 / Tray boot checklist

这是维护者在**隔离、可重置的测试桌面**上执行的验收计划，不是 Win10 实测报告。本次尚无 Windows 10 Pro 22H2 x64
（19045）测试机；Windows Server x64、Win11 ARM64 上的结果不能等同于该系统上的真实开机结果。无需用公司电脑反复重启，
也不需要安装或登录真实的微信、企微等应用。

## 准备

- 用已获授权的 Win10 22H2 x64 虚拟机（至少满足[微软系统要求](https://support.microsoft.com/en-us/windows/experience/windows-10-system-requirements)）或闲置测试设备，
  使用独立测试账户、正常登录的 Explorer 桌面；先保存虚拟机快照。系统的 `winver` 须确实显示 19045。
  [官方 ISO](https://www.microsoft.com/en-us/software-download/windows10ISO) 并不包含使用许可；
  [GitHub 标准托管运行器](https://docs.github.com/en/actions/reference/runners/github-hosted-runners#standard-github-hosted-runners-for-public-repositories)
  不提供 Win10 客户端。
- 记录系统完整版本、x64 架构、主屏 DPI 缩放、Smooth 提交或工件 SHA-256（`Get-FileHash .\smooth.exe -Algorithm SHA256`）。
  以原版和候选版各跑一轮，分别复原快照，避免上轮进程、配置或自启动项影响结果。
- 只使用自制的 Win32 托盘小程序（标准 `Shell_NotifyIcon`、合成图案及 ID），记下实际注册成功的时间、有效图标数量和启动顺序。
  测试程序有明确的删除图标/退出路径，并可选择收到 `TaskbarCreated` 后重发、延迟重发或不重发。
  不从公司机器读取进程清单、聊天、通知、剪贴板、真实提示文字（tooltip）或其他账户数据。

## 操作与预期

1. 先退出所有测试中的 Smooth 进程，确认合成小程序能在原生托盘显示普通可见图标。
   在候选 EXE 目录运行 `.\smooth.exe --install`，使用正常安装入口，在 **设置 → 常规**
   开启 **随 Windows 启动** 和 **替换任务栏**；确认已接管桌面并能打开 Smooth 快捷设置的「后台运行」区。
   `--try` 只检查试用模式，保留系统任务栏，**不能验证托盘接管，也不能代替真实自启动验收**。
2. 在隔离桌面重启系统并登录。让合成图标分别在 Smooth 接管前、接管期间、接管后注册。
   Windows 不保证[登录自启动项的执行顺序](https://learn.microsoft.com/en-us/windows/win32/setupapi/run-and-runonce-registry-keys)，
   因此按实际发生的顺序归类；没有观察到某个顺序就不能标记通过。记录首次打开「后台运行」时及接管完成后 5、15、30 秒的图标数。
   无需重启合成应用或手动退出、重开 Smooth，已成功注册且会配合重发的全部普通可见图标应最终出现，且仅出现一次。
3. 同时运行多个合成小程序；包含一个应用的多图标、不同 UID、GUID、重复添加、延迟重发、修改、删除及退出。
   固定一个图标，取消固定，关闭再打开「后台运行」；应同步显示更新并清除确已删除/退出的图标，不出现重复或旧图标。
   固定偏好可以保留，但不应显示为仍运行的图标；重新启动应用时应按原有偏好恢复。
   区分 Windows 系统专用、应用明确隐藏或没有可用图案的图标，不计入普通可见图标数。
4. 仍在同一隔离桌面，重启 Explorer；等待恢复后再次观察数量和事件顺序。
   切换主屏缩放（例如 100%↔125%）并恢复，检查重复广播不会造成遗漏或重复。
   再退出、重新正常启动 Smooth（不要重启合成应用），比较两次结果；按 [原有桌面验收](../CONTRIBUTING.md#testing-on-windows-desktops)
   检查 Windows 任务栏、工作区及自动隐藏状态的正常退出、异常退出恢复。
   若 Windows 原生任务栏未恢复，仅在测试桌面运行 `.\smooth.exe --restore`，之后恢复快照。

## 记录与限制

只需提交匿名简表，例如：`19045.xxx / x64 / 100% / 工件哈希 / 自启动先后次序 / 期望数量 / 各时段实见数量 / 结论`。
可见合成图标的截图也可用作独立证据；不提交真实应用提示、账号、通知正文或工作桌面截图。
缺乏真实 Win10 环境、没有观察到实际启动顺序、交互被锁屏挡住，都应记为「未验证」，不是通过。

[微软托盘创建通知文档](https://learn.microsoft.com/en-us/windows/win32/shell/taskbar#taskbar-creation-notification)
要求应用收到 `TaskbarCreated` 后重新添加自己的图标；Win10 更改主屏 DPI 时也可能发送此消息。
收到广播不一定等于 Explorer 进程已重启。应用不重发、忽略广播、不成功提交注册或拒绝通信时，
不能承诺从 Windows 的文档化接口恢复其所有原始图标；应把此情形与 Smooth 丢掉已经成功收到的注册区分开来。
不要通过推测进程名、账号或读取真实应用数据来补造图标。

*English summary:* Test on a licensed, disposable interactive Windows 10 22H2 x64 desktop, not Windows Server, not a work device.
Install the candidate and enable normal taskbar replacement and start with Windows. Reboot and log in, then classify actual before/during/after
registration order using synthetic tray apps only. Check for missing, duplicate, modified and removed icons, Explorer restart,
primary DPI changes and recovery on exit. Trial mode is a separate smoke test, not a takeover test. Report only synthetic counts and event order;
unobserved cases remain unverified. Windows asks applications to re-add their icons; a non-cooperating application has no blanket
recovery guarantee.

## 2026-12-29: already reproduced on isolated Windows Server

This is native Windows evidence, not a Win10/WeChat report. In the [frozen reference](https://github.com/0401lucky/smooth/actions/runs/52425786617/job/162172802217),
the official fork v0.6.2 executable was hash-pinned (`6881fc622c8f4b20fe9d2c697cfa3446d861d44466f5a3561e527625cc8a784a`).
All four synthetic notifications were natively registered before startup. The first actual TaskbarCreated and accepted re-add happened while original Explorer was still first;
Smooth became first about 2.1 seconds later. A new icon was accepted and visible, but the two replay-dependent icons stayed absent over an 18.5-second actual UI observation.
The exact omission was reproduced; normal quit, original taskbar/work area/appbar state, watcher exit and native fixture cleanup passed.

The [candidate's native tray probe](https://github.com/0401lucky/smooth/actions/runs/52425786617/job/162172802810) passed both cold and warm startup on another Windows Server 2025 x64
(build 26100) runner. Both old icons appeared exactly once after real recovery; one independent message-only icon appeared after exactly one direct TaskbarCreated;
duplicates, hidden state, deletion, a silent partial modify and normal exit/recovery were checked. In the warm phase the first real replay again occurred while Explorer was first,
so this is also evidence for recovery from the observed original race (not just the pleasant launch order).
The ordinary CI run did **not** pass overall: a subsequent pre-existing attention-hover edge-pixel assertion failed with animations on, so later gates were not reached.
The real tray probe itself and the default Windows unit tests passed. The **same** animation-on assertion and edge bits (`expected=3, actual=1`) failed on the previous v0.6.2 release PR before this patch ([old job](https://github.com/0401lucky/smooth/actions/runs/52224890253/job/161499105839)) and passed on its second attempt. This establishes a prior intermittent test failure, not proof that the patch cannot affect it.
The one-time hash-pinned runner used the historical PR commit `bad06af98a27b92f2cdc95b1e77310ffd1864d71`; it is not a production release workflow.
The ongoing PR regression tests only the candidate executable with synthetic inputs and the ordinary CI assertions unchanged.
