"""Prove startup tray recovery in the public fork's disposable Windows PR job.

A real tray client registers with Explorer before Smooth arrives. A second
component's TaskbarCreated listener becomes ready after the first handover
broadcast, not at a guessed wall-clock boot time. Check the user's actual
Quick settings panel, then restart only this test's Smooth, not Explorer/the
machine. This widens a startup ordering, not proof of Win10 or WeChat behavior.
"""
import hashlib
import json
import os
from pathlib import Path
import queue
import subprocess
import sys
import tempfile
import threading
import urllib.request

from hosted_taskbar import flags, ps, until
from native_attention import fixture_settings, synthetic_environment
from native_trial import Desktop, host_platform


def compile_fixture(root):
    framework = Path(os.environ['WINDIR']) / 'Microsoft.NET' / 'Framework64' / 'v4.0.30319'
    out = root / 'SmoothNativeTrayBoot.exe'
    subprocess.run([str(framework / 'csc.exe'), '/nologo', '/warnaserror+', '/platform:x64',
                    '/target:exe', '/out:' + str(out), '/reference:System.Windows.Forms.dll',
                    '/reference:System.Drawing.dll',
                    *['/reference:' + str(framework / 'WPF' / (s + '.dll'))
                      for s in ('UIAutomationClient', 'UIAutomationTypes', 'WindowsBase')],
                    str(Path(__file__).with_name('native_tray_boot.cs'))],
                   check=True, timeout=30)
    return out


def verify_exe(exe):
    # This is the same locally built artifact; an untrusted path must never
    # replace the desktop. Product and host conditions are also checked below.
    work = Path(os.environ['GITHUB_WORKSPACE']).resolve(strict=True)
    return (work / 'target' / 'x86_64-pc-windows-msvc' / 'release' / 'smooth.exe').resolve(strict=True) == exe


FROZEN_URL = 'https://github.com/0401lucky/smooth/releases/download/v0.6.2/smooth.exe'
FROZEN_SHA256 = '6881fc622c8f4b20fe9d2c697cfa3446d861d44466f5a3561e527625cc8a784a'
FROZEN_SIZE = 4419584
FROZEN_RED = 'FAIL COLD LATE_MISSING'


def verified_frozen(path):
    return path.is_file() and path.stat().st_size == FROZEN_SIZE and hashlib.sha256(
        path.read_bytes()).hexdigest() == FROZEN_SHA256


def fetch_frozen(root):
    # No token, configurable URL, or private data. Read at most one known-size
    # artifact plus an extra byte; the whole step also has a hard lease.
    path = root / 'smooth.exe'
    req = urllib.request.Request(FROZEN_URL, headers={'User-Agent':'Smooth native regression'})
    with urllib.request.urlopen(req, timeout=20) as response:
        path.write_bytes(response.read(FROZEN_SIZE + 1))
    if not verified_frozen(path):
        raise RuntimeError('Pinned old-release size/hash mismatch; no code executed')
    print(f'Verified frozen public v0.6.2 executable SHA256={FROZEN_SHA256}', flush=True)
    return path


def run(exe, root, frozen_red=False):
    if frozen_red:
        if exe != root / 'smooth.exe' or not verified_frozen(exe):
            raise RuntimeError('Not the exact frozen release executable')
    elif not verify_exe(exe):
        raise RuntimeError('Not the specific release executable built by this job')
    desk = Desktop()
    profile = root / 'profile'
    profile.mkdir()
    env = synthetic_environment(profile)
    if list(desk.windows('SmoothShellHost')) or list(desk.windows('SmoothShell')) or ps(
        """@(Get-Process -Name smooth -ErrorAction SilentlyContinue).Count""", env) != '0':
        raise RuntimeError('Refusing an occupied Smooth desktop')
    before = desk.taskbar()
    if len(before[0]) != 1 or not before[0][0][2]:
        raise RuntimeError('Need one visible Explorer taskbar on the disposable desktop')
    bar, explorer, _ = before[0][0]
    if ps('(Get-Process -Id ' + str(explorer) + ').Path', env).lower() != str(Path(os.environ['WINDIR']) / 'explorer.exe').lower():
        raise RuntimeError('Need the actual Windows Explorer shell')
    original = flags()
    if original not in range(4):
        raise RuntimeError('Unexpected appbar state')
    (profile / 'config.toml').write_text(fixture_settings().replace(
        'replace_taskbar = false', 'replace_taskbar = true'), encoding='utf-8')
    journal = profile / 'taskbar.txt'
    fixture = compile_fixture(root)
    # The GUI remains responsive while a dedicated thread receives the parent's
    # commands. Keep the reader bounded and give each external operation a lease.
    app = subprocess.Popen([str(fixture)], env=env, stdin=subprocess.PIPE,
                           stdout=subprocess.PIPE, text=True, bufsize=1)
    answers = queue.Queue(maxsize=8)

    def read_lines():
        for line in app.stdout:
            answers.put_nowait(line.strip())
        answers.put_nowait(None)

    def receive(seconds):
        try:
            actual = answers.get(timeout=seconds)
        except queue.Empty:
            raise RuntimeError('Timed out waiting for tray fixture response') from None
        return actual

    def expect(reply, seconds):
        actual = receive(seconds)
        if actual != reply:
            raise RuntimeError(f'Tray fixture expected {reply}, received {actual!r}')

    def send(command):
        app.stdin.write(command + '\n')
        app.stdin.flush()

    threading.Thread(target=read_lines, daemon=True).start()
    try:
        expect('READY', 12)
        baseline_reproduced = False
        for phase in ('COLD', 'WARM'):
            proc = subprocess.Popen([str(exe)], env=env)
            try:
                def taken():
                    if proc.poll() is not None:
                        raise RuntimeError('Smooth exited before takeover')
                    return (journal.is_file() and desk.owner(bar) == explorer and not desk.visible(bar)
                            and any(desk.owner(h) == proc.pid for h in desk.windows('SmoothShellHost', str(profile)))
                            and any(desk.owner(h) == proc.pid for h in desk.windows('Shell_TrayWnd'))
                            and any(desk.owner(h) == proc.pid and desk.visible(h) for h in desk.windows('SmoothShell')))
                until(taken, 16, 'actual shell takeover for ' + phase)
                if int(journal.read_text(encoding='utf-8').strip()) != original:
                    raise RuntimeError('Appbar recovery journal does not match initial state')
                send(phase + ' ' + str(proc.pid))
                if frozen_red:
                    expect(FROZEN_RED, 55)
                    baseline_reproduced = True
                else:
                    expect('PASS ' + phase, 55)
            finally:
                # On an assertion failure, still take the ordinary quit path so
                # the hosted desktop is restored. Never terminate Explorer.
                if proc.poll() is None:
                    try:
                        subprocess.run([str(exe), '--quit'], env=env, check=True, timeout=12)
                        proc.wait(timeout=12)
                    finally:
                        if proc.poll() is None:
                            proc.kill()  # only our Popen-owned exact process
                            proc.wait(timeout=8)
                until(lambda: desk.taskbar() == before and not journal.exists(), 18, 'Explorer restoration')
                if proc.returncode != 0 or flags() != original or (profile / 'crash.txt').exists():
                    raise RuntimeError('Normal quit or Explorer recovery failed')
            if frozen_red:
                if not baseline_reproduced or phase != 'COLD':
                    raise RuntimeError('Pinned baseline did not reproduce the expected omission')
                # Native Explorer is back; the fixture can now remove every
                # owned icon through the real API and confirm its final code.
                send('STOP')
                if app.wait(timeout=8) != 42:
                    raise RuntimeError('Frozen fixture did not exit through its precise assertion and clean native tray teardown')
                print('FROZEN RED: only deferred tray button absent; ready/new controls, Explorer restoration and fixture cleanup verified', flush=True)
                return
            print(phase + ': synthetic tray buttons, exact-once/absent controls and desktop restoration passed', flush=True)
        send('STOP')
        if app.wait(timeout=8) != 0:
            raise RuntimeError('Synthetic shell notification client did not shut down cleanly')
    finally:
        if app.poll() is None:
            app.stdin.close()  # EOF closes its own synthetic icons and windows
            try:
                app.wait(timeout=4)
            except subprocess.TimeoutExpired:
                app.kill()
                app.wait(timeout=6)


if __name__ == '__main__':
    guard = {'CI':'true', 'GITHUB_ACTIONS':'true', 'GITHUB_SERVER_URL':'https://github.com',
             'GITHUB_REPOSITORY':'0401lucky/smooth',
             'RUNNER_ENVIRONMENT':'github-hosted', 'RUNNER_OS':'Windows', 'RUNNER_ARCH':'X64',
             'SMOOTH_PUBLIC_TRAY_BOOT':'true'}
    dispatch = (sys.argv[1:] == ['--compare-frozen-v0.6.2'] and
                os.environ.get('GITHUB_EVENT_NAME') == 'workflow_dispatch' and
                os.environ.get('GITHUB_WORKFLOW') == 'ci' and
                os.environ.get('GITHUB_REF') == 'refs/heads/fix/tray-registration-at-signin' and
                os.environ.get('SMOOTH_TRAY_COMPARE') == 'true')
    event_allowed = dispatch or (len(sys.argv) == 1 and os.environ.get('GITHUB_EVENT_NAME') == 'pull_request')
    if sys.platform != 'win32' or not event_allowed or any(os.environ.get(k) != v for k,v in guard.items()):
        raise SystemExit('Requires the dedicated public fork PR job or exact diagnostic dispatch on a disposable GitHub-hosted Windows Server')
    repo = json.loads(Path(os.environ['GITHUB_EVENT_PATH']).read_text(encoding='utf-8'))['repository']
    if repo['private'] or repo['full_name'] != guard['GITHUB_REPOSITORY'] or sys.getwindowsversion().product_type != 3:
        raise SystemExit('Expected public fork and Windows Server; this is not a work-PC diagnostic')
    host_platform()
    exe = (Path(os.environ['GITHUB_WORKSPACE']) / 'target/x86_64-pc-windows-msvc/release/smooth.exe').resolve(strict=True)
    if dispatch:
        with tempfile.TemporaryDirectory(prefix='Smooth-Tray-Frozen-') as tmp:
            root = Path(tmp).resolve()
            run(fetch_frozen(root), root, frozen_red=True)
    with tempfile.TemporaryDirectory(prefix='Smooth-Tray-Boot-') as tmp:
        run(exe, Path(tmp).resolve())
