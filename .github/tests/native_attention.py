"""Black-box Windows taskbar test. Only executes on a fresh, interactive
GitHub-hosted VM in this public fork's PR, main, and release checks. No user profiles or messages.
The managed fixture finds only Smooth's own test button via UI Automation and
samples only that button. No desktop screenshot is saved, uploaded, or logged.
"""
import ctypes as C
import json
import os
import re
import struct
from pathlib import Path
import subprocess
import sys
import tempfile
import time

from native_trial import CONFIG, Desktop, host_platform


def fixture_settings():
    # No network sources or accounts. Keep the tested group onscreen at rest.
    base = (CONFIG.replace('zh-CN', 'en')
            .replace('[home]', '[home]\nmedia = false\nstash = false\ncalendar = false')
            .replace('[alerts]', '[alerts]\nagents = "off"')
            .replace('[feeds]', '[feeds]\ngithub = ""\ncalendars = []')
            .replace('[ai]', '[search]\nfiles = false\nrecent = false\n[ai]\nsources = []\naccounts = {}'))
    return base.replace('[bar]', '''[look]
theme = "dark"
glass = "solid"
[bar]
edge = "top"
hide = "never"
order = ["apps", "pill", "status"]
pins = []
magnify = true
icon_size = 32''')


def synthetic_environment(profile):
    # Exercise the real pointer/focus policy, not SMOOTH_TEST's synthetic
    # "hands off" mode (which deliberately ignores WM_MOUSELEAVE). Isolate
    # every local external data source in empty throwaway directories instead.
    env = dict(os.environ, SMOOTH_HOME=str(profile))
    env.pop('SMOOTH_TEST', None)
    for key in ('LOCALAPPDATA', 'APPDATA', 'T3CODE_HOME', 'CODEX_HOME', 'CLAUDE_CONFIG_DIR'):
        empty = profile / ('empty-' + key.lower())
        empty.mkdir()
        env[key] = str(empty)
    return env


def compile_fixture(root):
    framework = Path(os.environ['WINDIR']) / 'Microsoft.NET' / 'Framework64' / 'v4.0.30319'
    fixture = root / 'SmoothAttentionFixture.exe'
    # Fully opaque 32-DIP test artwork, both the EXE's own resource and its
    # windows' HICON. A small transparent glyph could mask hover overgrowth.
    ico = root / 'synthetic.ico'
    side = 32
    bgra = bytes((200, 165, 50, 255)) * (side * side)
    dib = struct.pack('<IiiHHIIiiII', 40, side, 2 * side, 1, 32, 0, len(bgra), 0, 0, 0, 0)
    image = dib + bgra + bytes(4 * side)
    ico.write_bytes(struct.pack('<HHHBBBBHHII', 0, 1, 1, side, side, 0, 0, 1, 32, len(image), 22) + image)
    subprocess.run([str(framework / 'csc.exe'), '/win32icon:' + str(ico), '/nologo', '/warnaserror+', '/platform:x64', '/target:exe', '/out:' + str(fixture),
                    '/reference:System.Windows.Forms.dll', '/reference:System.Drawing.dll',
                    *['/reference:' + str(framework / 'WPF' / (s + '.dll'))
                      for s in ('UIAutomationClient', 'UIAutomationTypes', 'WindowsBase')],
                    str(Path(__file__).with_suffix('.cs'))], check=True, timeout=30)
    return fixture


def check_pixels(fixture, pid, env, takeover=False):
    args = [str(fixture), str(pid)]
    if takeover:
        args += ['--require-progress']
    subprocess.run(args, env=dict(env, SMOOTH_DISPOSABLE_ATTENTION='true'), check=True, timeout=70)


class UncleanDesktop(RuntimeError):
    """Fail closed: no later probe may move the pointer on this desktop."""


def fixture_processes_gone():
    # Only our two compiled synthetic executables, never other applications,
    # command lines or user data. Focus children exit when their short lease ends.
    cmd = """$ErrorActionPreference='Stop'; $end=(Get-Date).AddSeconds(4); do {
        if (@(Get-Process -Name 'SmoothAttentionFixture','SmoothSyntheticFocus' -ErrorAction SilentlyContinue).Count -eq 0) {exit 0}
        Start-Sleep -Milliseconds 100
    } while ((Get-Date) -lt $end); exit 1"""
    ret = subprocess.run(['powershell.exe', '-NoProfile', '-NonInteractive', '-Command',cmd],
                         check=False, timeout=10)
    return ret.returncode == 0


def run(exe, root, phase):
    d = Desktop()
    before = d.taskbar()
    if (any(d.windows('SmoothShellHost')) or any(d.windows('SmoothShell'))
            or not any(visible for _, _, visible in before[0]) or not fixture_processes_gone()):
        raise UncleanDesktop('Expected a fresh interactive desktop with visible Explorer and no test windows')
    profile = root / 'profile'
    profile.mkdir()
    (profile / 'config.toml').write_text(fixture_settings(), encoding='utf-8')
    env = synthetic_environment(profile)
    if phase not in ('attention', 'launch'):
        raise ValueError('Unknown test phase')
    fixture = compile_fixture(root) if phase == 'attention' else None
    proc = subprocess.Popen([str(exe), '--try'], env=env)
    try:
        end = time.monotonic() + 18
        while not any(d.owner(h) == proc.pid for h in d.windows('SmoothShellHost', str(profile))):
            if proc.poll() is not None or time.monotonic() > end:
                raise RuntimeError('Own Smooth did not start')
            time.sleep(.1)
        if phase == 'attention':
            check_pixels(fixture, proc.pid, env)
        else:
            # A distinct fresh trial for actual Act::Launch / Act::NewWindow,
            # unconnected to the pointer, compositor or focus state of the first trial.
            if sys.getwindowsversion().product_type != 3 or os.environ.get('GITHUB_EVENT_NAME') != 'pull_request':
                raise RuntimeError('Launch fixture requires the isolated public Server PR job')
            framework = Path(os.environ['WINDIR']) / 'Microsoft.NET' / 'Framework64' / 'v4.0.30319'
            focus = root / 'SmoothSyntheticFocus.exe'
            subprocess.run([str(framework / 'csc.exe'), '/nologo', '/warnaserror+', '/platform:x64',
                            '/target:winexe', '/out:' + str(focus), '/reference:System.Windows.Forms.dll', '/reference:System.Drawing.dll',
                            *['/reference:' + str(framework / 'WPF' / (s + '.dll')) for s in ('UIAutomationClient','UIAutomationTypes','WindowsBase')],
                            str(Path(__file__).with_name('native_launch_focus.cs'))], check=True, timeout=30)
            result = subprocess.run([str(focus), 'run', str(proc.pid)], env=dict(env, SMOOTH_DISPOSABLE_ATTENTION='true'), timeout=45)
            if result.returncode:
                raise RuntimeError((root / 'focus-result.txt').read_text(encoding='utf-8-sig') if (root / 'focus-result.txt').exists() else 'Real task-button launch failed')
            print('Actual New window launched a second synthetic process: old same-app flash stayed marked, new target received focus.', flush=True)
        subprocess.run([str(exe), '--quit'], env=env, check=True, timeout=10)
        if proc.wait(timeout=10) != 0:
            raise RuntimeError('Trial exited unexpectedly')
    finally:
        if proc.poll() is None:
            proc.kill()
            proc.wait(timeout=10)
        if (d.taskbar() != before or any(d.windows('SmoothShellHost')) or any(d.windows('SmoothShell'))
                or not fixture_processes_gone() or (profile / 'crash.txt').exists() or (profile / 'taskbar.txt').exists()):
            raise UncleanDesktop('Trial failed to leave all fixture processes, Explorer and the desktop clean')


def scope(event, ref, payload, release):
    repo = payload.get('repository', {})
    if repo.get('full_name') != '0401lucky/smooth' or repo.get('private') is not False or repo.get('default_branch') != 'main':
        return False
    if event == 'pull_request':
        return not release and bool(re.fullmatch(r'refs/pull/[0-9]+/merge', ref))
    if event == 'push':
        if payload.get('deleted') is not False:
            return False
        if ref == 'refs/heads/main':
            return not release
        return release and payload.get('created') is True and bool(re.fullmatch(r'refs/tags/v[0-9]+\.[0-9]+\.[0-9]+', ref))
    return event == 'workflow_dispatch' and ref == 'refs/heads/main' and release


if __name__ == '__main__':
    if (len(sys.argv) != 2 or sys.platform != 'win32' or any(os.environ.get(k) != v for k, v in {
        'GITHUB_ACTIONS': 'true', 'RUNNER_ENVIRONMENT': 'github-hosted',
        'GITHUB_SERVER_URL': 'https://github.com', 'GITHUB_REPOSITORY': '0401lucky/smooth',
        'SMOOTH_DISPOSABLE_ATTENTION': 'true'}.items()) or not scope(
            os.environ.get('GITHUB_EVENT_NAME'), os.environ.get('GITHUB_REF', ''),
            json.loads(Path(os.environ['GITHUB_EVENT_PATH']).read_text(encoding='utf-8')),
            os.environ.get('SMOOTH_RELEASE_BUILD') == 'true')):
        raise SystemExit('Dedicated hosted fork PR/main/release VM only; never run against a work or personal desktop')
    host_platform()
    exe = Path(sys.argv[1]).resolve(strict=True)

    def one_trial(phase):
        # A new real Smooth instance reads the current system motion preference.
        with tempfile.TemporaryDirectory(prefix='Smooth-Attention-') as tmp:
            run(exe, Path(tmp).resolve(), phase)

    if (os.environ['GITHUB_EVENT_NAME'] == 'pull_request' and os.environ.get('RUNNER_ARCH') == 'X64'
            and sys.getwindowsversion().product_type == 3):
        # Only the guarded disposable PR Server uses both settings. Flags=0:
        # change the current desktop session only; never write a user profile.
        spi = Desktop().params

        def current():
            value = C.c_int()
            if not spi(0x1042, 0, C.byref(value), 0):  # SPI_GETCLIENTAREAANIMATION
                raise C.WinError(C.get_last_error())
            return bool(value.value)

        def select(value):
            if not spi(0x1043, 0, C.c_void_p(int(value)), 0) or current() != value:
                raise RuntimeError('Could not set the isolated session client-area animation flag')

        initial = current()
        failures = []
        try:
            for phase in ('attention', 'launch'):
                for enabled in (initial, not initial):
                    if current() != enabled:
                        select(enabled)
                    label = f'{phase} with system animation={int(enabled)}'
                    print('Starting independent trial: ' + label, flush=True)
                    try:
                        one_trial(phase)
                    except UncleanDesktop:
                        raise
                    except (RuntimeError, subprocess.SubprocessError) as problem:
                        # Still fail the job; independent probes may continue only
                        # after the previous process and its windows left safely.
                        failures.append(f'{label}: {problem}')
                        print('FAILED ' + failures[-1], flush=True)
        finally:
            if current() != initial:
                select(initial)
            if current() != initial:
                raise UncleanDesktop('Original session animation flag not restored')
            print('Original system animation flag restored and verified.', flush=True)
        if failures:
            raise RuntimeError('Failed native trials: ' + '; '.join(failures))
        print('Actual attention and launch/keyboard focus passed in both Windows motion modes.', flush=True)
    else:
        one_trial('attention')
