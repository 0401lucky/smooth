"""Smoke-test the release binary on a disposable Windows desktop (no real accounts).

    python .github/tests/native_trial.py path/to/smooth.exe --disposable-desktop [--expect win10-22h2-x64]

The trial check uses --try only and never installs, hides Explorer, sends keys, or
calls a global restore. The same-repository PR job separately runs isolated,
normal-mode probes for local clipboard storage and notification access. Killing our own trial process tests recovery from a lost trial, *not*
the replacement-mode watchdog. SMOOTH_TEST suppresses focus/welcome; profile
settings turn off replacement and shortcuts as an extra guard. This probe checks
the primary work area and all taskbar windows, not their painted contents.
No desktop window titles, filenames or pixels are logged.
"""
import argparse
import ctypes as C
from ctypes import wintypes as W
import json
import os
from pathlib import Path
from typing import NamedTuple
import subprocess
import sys
import tempfile
import time


def winapi(dll, name, result, *args):
    fn = getattr(dll, name)
    fn.restype, fn.argtypes = result, args
    return fn


class BarLook(NamedTuple):
    layered: bool
    attrs: tuple | None  # effective (flags, alpha if active, colour key if active)
    mark: int
    keymark: int


class Desktop:
    def __init__(self):
        dll = C.WinDLL('user32', use_last_error=True)
        self.find = winapi(dll, 'FindWindowExW', W.HWND, W.HWND, W.HWND, W.LPCWSTR, W.LPCWSTR)
        self.visible = winapi(dll, 'IsWindowVisible', W.BOOL, W.HWND)
        self.thread = winapi(dll, 'GetWindowThreadProcessId', W.DWORD, W.HWND, C.POINTER(W.DWORD))
        self.params = winapi(dll, 'SystemParametersInfoW', W.BOOL, W.UINT, W.UINT, C.c_void_p, W.UINT)

        self.exstyle = winapi(dll, 'GetWindowLongW', W.LONG, W.HWND, C.c_int)
        self.prop = winapi(dll, 'GetPropW', W.HANDLE, W.HWND, W.LPCWSTR)
        self.layer = winapi(dll, 'GetLayeredWindowAttributes', W.BOOL, W.HWND, C.POINTER(W.DWORD),
                            C.POINTER(C.c_ubyte), C.POINTER(W.DWORD))

    def bar_look(self, hwnd):
        key, alpha, flags = W.DWORD(), C.c_ubyte(), W.DWORD()
        layered = bool(self.exstyle(hwnd, -20) & 0x80000)  # GWL_EXSTYLE, WS_EX_LAYERED
        attrs = None
        if layered and self.layer(hwnd, C.byref(key), C.byref(alpha), C.byref(flags)):
            attrs = (flags.value, alpha.value if flags.value & 2 else None, key.value if flags.value & 1 else None)
        return BarLook(layered, attrs, self.prop(hwnd, 'Smooth.Clear') or 0, self.prop(hwnd, 'Smooth.Clear.ColorKey') or 0)

    def taken_transparent(self, hwnd, before):
        # This fork's v0.6.4 contract on the hosted Server (not the frozen 0.6.2/0.6.3 SW_HIDE contract):
        # the original Explorer window remains visible but fully transparent, its *own* optical state saved for recovery.
        now = self.bar_look(hwnd)
        oldflags, oldalpha, oldkey = before.attrs or (0, None, None)
        return (not before.mark and not before.keymark and bool(self.visible(hwnd)) and now.layered
                and now.attrs == (2, 0, None) and (now.mark & 255) == (2 if before.layered else 1)
                and ((now.mark >> 8) & 3) == oldflags and (oldalpha is None or ((now.mark >> 16) & 255) == oldalpha)
                and now.keymark == (oldkey + 1 if oldkey is not None else 0))

    def windows(self, cls, title=None):
        after = None
        while (after := self.find(None, after, cls, title)):
            yield after

    def owner(self, hwnd):
        pid = W.DWORD()
        if not self.thread(hwnd, C.byref(pid)):
            raise C.WinError(C.get_last_error())
        return pid.value

    def taskbar(self):
        # No Explorer restarts/changes of monitor layout during this isolated test.
        bars = [(h, self.owner(h), bool(self.visible(h))) for cls in ('Shell_TrayWnd', 'Shell_SecondaryTrayWnd')
                for h in self.windows(cls)]
        rect = W.RECT()
        if not self.params(0x30, 0, C.byref(rect), 0):  # SPI_GETWORKAREA, read-only
            raise C.WinError(C.get_last_error())
        return sorted(bars), (rect.left, rect.top, rect.right, rect.bottom)


def host_platform():
    version = sys.getwindowsversion()
    # An x64 Python under emulation would otherwise report AMD64 for itself.
    kernel = C.WinDLL('kernel32', use_last_error=True)
    handle = winapi(kernel, 'GetCurrentProcess', W.HANDLE)()
    detect = winapi(kernel, 'IsWow64Process2', W.BOOL, W.HANDLE, C.POINTER(W.WORD), C.POINTER(W.WORD))
    process, machine = W.WORD(), W.WORD()
    if not detect(handle, C.byref(process), C.byref(machine)):
        raise C.WinError(C.get_last_error())
    arch = {0x8664: 'x64', 0xaa64: 'arm64'}.get(machine.value, hex(machine.value))
    desktop = version.product_type == 1
    print(f'Windows {version.major}.{version.minor}.{version.build}, '
          f'{"client" if desktop else "server"} on {arch}', flush=True)
    if desktop and version.build == 19045 and arch == 'x64':
        return 'win10-22h2-x64'
    if desktop and version.build >= 22000 and arch == 'arm64':
        return 'win11-arm64'
    return 'other'


CONFIG = """[general]
language = "zh-CN"
updates = false
welcomed = true
replace_taskbar = false
win_key = false
alt_tab = false
media_keys = false
clips_key = false
[bar]
reserve_space = false
[home]
notifications = false
[alerts]
in_pill = false
codes = false
shots = false
[feeds]
clipboard = false
[ai]
t3 = false
codex = false
claude = false
claude_code = false
"""


def check_trial(exe, home):
    desk = Desktop()
    if any(desk.windows('SmoothShellHost')):
        raise RuntimeError('Not an unused desktop: a Smooth instance is already present')
    initial = desk.taskbar()
    if not any(visible for _, _, visible in initial[0]):
        raise RuntimeError('A visible Explorer taskbar on a disposable interactive desktop is required')
    looks = {h: desk.bar_look(h) for h, _, _ in initial[0]}
    env = dict(os.environ, SMOOTH_HOME=str(home), SMOOTH_TEST='1', CLAUDE_CONFIG_DIR=str(home / 'empty'))
    (home / 'config.toml').write_text(CONFIG, encoding='utf-8')

    def unchanged():
        if (home / 'taskbar.txt').exists() or (home / 'crash.txt').exists() or desk.taskbar() != initial or any(desk.bar_look(h) != saved for h, saved in looks.items()):
            raise RuntimeError('Unexpected taskbar state, work area, takeover journal or crash record')

    # First lose a process, then relaunch from the same home and exit normally.
    for end in ('terminate', 'quit'):
        proc = subprocess.Popen([str(exe), '--try'], env=env)
        try:
            limit = time.monotonic() + 25
            visible_since = None
            while True:
                if (code := proc.poll()) is not None:
                    raise RuntimeError(f'Trial exited before showing its bar: {code}')
                unchanged()
                hosts = list(desk.windows('SmoothShellHost', str(home)))
                overlays = [h for h in desk.windows('SmoothShell') if desk.owner(h) == proc.pid and desk.visible(h)]
                if len(hosts) == 1 and desk.owner(hosts[0]) == proc.pid and overlays:
                    if visible_since is None:
                        visible_since = time.monotonic()
                    elif time.monotonic() - visible_since >= 1.5:
                        break  # Stay past the delayed 500 ms cover normally used in replacement mode.
                else:
                    visible_since = None
                if time.monotonic() > limit:
                    raise RuntimeError('Timed out waiting for our own visible bar and command window')
                time.sleep(.1)
            if end == 'terminate':
                proc.kill()  # This exact Popen process, never a name or arbitrary PID.
            else:
                subprocess.run([str(exe), '--quit'], env=env, check=True, timeout=15)
            code = proc.wait(timeout=10)
            if (end == 'quit') != (code == 0):
                raise RuntimeError(f'Unexpected exit code on {end}: {code}')
        finally:
            if proc.poll() is None:
                proc.kill()
                proc.wait(timeout=10)
        unchanged()
        if list(desk.windows('SmoothShellHost', str(home))) or any(desk.owner(h) == proc.pid for h in desk.windows('SmoothShell')):
            raise RuntimeError('Trial windows outlived the process')
        print(f'--try/{end}: own bar visible for 1.5s, Explorer visibility/primary work area unchanged, no leftover windows', flush=True)


def hosted_fork_pr():
    repo = '0401lucky/smooth'
    if not (os.getenv('GITHUB_ACTIONS') == 'true' and os.getenv('GITHUB_EVENT_NAME') == 'pull_request'
            and os.getenv('GITHUB_REPOSITORY') == repo and os.getenv('RUNNER_ENVIRONMENT') == 'github-hosted'
            and os.getenv('GITHUB_SERVER_URL') == 'https://github.com' and os.getenv('RUNNER_ARCH') == 'X64'
            and os.getenv('RUNNER_OS') == 'Windows'):
        return False
    event = json.loads(Path(os.environ['GITHUB_EVENT_PATH']).read_text(encoding='utf-8'))
    pr = event['pull_request']
    return all(pr[ref]['repo']['full_name'] == repo for ref in ('head', 'base'))


def check_owned_activation():
    # This is the platform test executable Cargo identified and copied earlier in
    # this very job; no separate download and no need to recompile.
    harness = (Path(os.environ['RUNNER_TEMP']) / 'smooth-package-probe' / 'registered-package-probe.exe').resolve(strict=True)
    case = 'notify::tests::owned_registered_electron_routes'
    names = subprocess.check_output([str(harness), '--list', '--ignored'], text=True, timeout=10)
    if case + ': test' not in names.splitlines():
        raise RuntimeError('Missing native owned-sender notification routing test')
    print('Native synthetic COM activation: two registered senders, distinct tags, no read permission', flush=True)
    env = dict(os.environ, SMOOTH_OWNED_COM_FIXTURE='1')
    subprocess.run([str(harness), case, '--ignored', '--exact', '--nocapture'], env=env, check=True, timeout=25)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('exe', type=Path)
    parser.add_argument('--disposable-desktop', action='store_true', required=True,
                        help='confirm this is an isolated interactive test VM, not a personal/work desktop')
    parser.add_argument('--expect', choices=('win10-22h2-x64', 'win11-arm64'))
    args = parser.parse_args()
    if sys.platform != 'win32':
        parser.error('requires a native Windows desktop')
    host = host_platform()
    if args.expect and args.expect != host:
        parser.error(f'expected {args.expect}, actual host is {host}')
    with tempfile.TemporaryDirectory(prefix='Smooth-Trial-') as folder:
        check_trial(args.exe.resolve(strict=True), Path(folder).resolve())
    # Exercise the real shell notification surface only on a fresh, disposable fork PR desktop.
    # This exercises the x64 Server build, not a user's desktop or a real messenger.
    if not args.expect and hosted_fork_pr():
        check_owned_activation()
        print("Native default clipboard history: synthetic text and bitmap across restart", flush=True)
        subprocess.run(["powershell.exe", "-NoProfile", "-Sta", "-File",
                        str(Path(__file__).resolve().with_name("native-stash.ps1")),
                        "-Exe", str(args.exe.resolve(strict=True))], check=True, timeout=110)
        print("Native notification pill: verify the candidate's actual Windows permission and the corresponding desktop behavior", flush=True)
        subprocess.run(["powershell.exe", "-NoProfile", "-Sta", "-File",
                        str(Path(__file__).resolve().with_name("native-pill.ps1")),
                        "-Exe", str(args.exe.resolve(strict=True))], check=True, timeout=115)
