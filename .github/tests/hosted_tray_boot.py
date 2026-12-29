"""Prove startup tray recovery in the public fork's disposable Windows PR job.

A real tray client registers with Explorer before Smooth arrives. A second
component's TaskbarCreated listener becomes ready after the first handover
broadcast, not at a guessed wall-clock boot time. Check the user's actual
Quick settings panel, then restart only this test's Smooth, not Explorer/the
machine. This widens a startup ordering, not proof of Win10 or WeChat behavior.
"""
import ctypes as C
import json
import os
from pathlib import Path
import queue
import subprocess
import sys
import tempfile
import threading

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


def run(exe, root):
    if not verify_exe(exe):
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

    def expect(reply, seconds):
        try:
            actual = answers.get(timeout=seconds)
        except queue.Empty:
            raise RuntimeError('Timed out waiting for tray fixture: ' + reply) from None
        if actual != reply:
            raise RuntimeError('Tray fixture ended unexpectedly before ' + reply)

    def send(command):
        app.stdin.write(command + '\n')
        app.stdin.flush()

    threading.Thread(target=read_lines, daemon=True).start()
    try:
        expect('READY', 12)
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
             'GITHUB_REPOSITORY':'0401lucky/smooth', 'GITHUB_EVENT_NAME':'pull_request',
             'RUNNER_ENVIRONMENT':'github-hosted', 'RUNNER_OS':'Windows', 'RUNNER_ARCH':'X64',
             'SMOOTH_PUBLIC_TRAY_BOOT':'true'}
    if sys.platform != 'win32' or len(sys.argv) != 1 or any(os.environ.get(k) != v for k,v in guard.items()):
        raise SystemExit('Requires the dedicated public fork PR job on a disposable GitHub-hosted Windows Server')
    repo = json.loads(Path(os.environ['GITHUB_EVENT_PATH']).read_text(encoding='utf-8'))['repository']
    if repo['private'] or repo['full_name'] != guard['GITHUB_REPOSITORY'] or sys.getwindowsversion().product_type != 3:
        raise SystemExit('Expected public fork and Windows Server; this is not a work-PC diagnostic')
    host_platform()
    exe = (Path(os.environ['GITHUB_WORKSPACE']) / 'target/x86_64-pc-windows-msvc/release/smooth.exe').resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix='Smooth-Tray-Boot-') as tmp:
        run(exe, Path(tmp).resolve())
