"""Prove startup tray recovery in the public fork's disposable Windows PR job.

A real tray client registers with Explorer before Smooth arrives. A second
component's TaskbarCreated listener becomes ready after the first handover
broadcast, not at a guessed wall-clock boot time. Check the user's actual
Quick settings panel, then restart only this test's Smooth, not Explorer/the
machine. This widens a startup ordering, not proof of Win10 or WeChat behavior.
"""
from contextlib import contextmanager
import ctypes as C
from ctypes import wintypes as W
import hashlib
import json
import os
from pathlib import Path
import queue
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import urllib.request

from hosted_taskbar import flags, ps, until
from native_attention import fixture_settings, synthetic_environment
from native_trial import Desktop, host_platform, winapi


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
FROZEN_REDS = {
    'FAIL COLD LATE_MISSING': 'deferred only (ready/new visible)',
    'FAIL COLD EARLY_REPLAY_BEFORE_RECEIVER': 'first native replay while Explorer still primary; both pre-registered icons absent/new visible',
    'FAIL COLD STARTUP_ANNOUNCEMENT_MISSING': 'armed live listener received no startup announcement; both pre-registered icons absent/new visible',
}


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


@contextmanager
def temporary_probe_dir(prefix):
    # A released EXE can remain locked momentarily by Windows after its
    # process exits. Retry only our exclusively-created path and never
    # suppress a persistent cleanup failure.
    root = Path(tempfile.mkdtemp(prefix=prefix)).resolve()
    try:
        yield root
    finally:
        deadline = time.monotonic() + 8
        while True:
            try:
                shutil.rmtree(root)
                break
            except PermissionError as exc:
                if time.monotonic() >= deadline:
                    raise RuntimeError('Isolated probe directory could not be released') from exc
            time.sleep(.2)


def watch_handle(exe, pid, env, open_process):
    # Use the same wait-only identity check as the pre-existing normal/crash
    # taskbar regression. Never stop a process found with WMI.
    observer = ps(r"""
$cut = (Get-Date).AddSeconds(5)
do {
    $w = @(Get-CimInstance Win32_Process -Filter "Name='smooth.exe'" | Where-Object {
        $_.ExecutablePath -eq $env:QA_EXE -and $_.CommandLine -match ('\s--watch\s+' + $env:QA_PID + '\s*$')
    })
    if ($w.Count -eq 1) { $w[0].ProcessId; exit 0 }
    Start-Sleep -Milliseconds 200
} while ((Get-Date) -lt $cut)
throw 'Missing unique watch process for this test'
""", dict(env, QA_EXE=str(exe), QA_PID=str(pid)))
    handle = open_process(0x00100000, False, int(observer))  # SYNCHRONIZE only
    if not handle:
        raise C.WinError(C.get_last_error())
    return handle


def wait_exe_quiet(exe, env):
    # Includes the guard or any process for this exact binary even if setup
    # failed before its handle could be pinned. No process-name-wide kill.
    ps(r"""
$cut = (Get-Date).AddSeconds(8)
do {
    $w = @(Get-CimInstance Win32_Process -Filter "Name='smooth.exe'" | Where-Object {
        $_.ExecutablePath -eq $env:QA_EXE
    })
    if ($w.Count -eq 0) { exit 0 }
    Start-Sleep -Milliseconds 200
} while ((Get-Date) -lt $cut)
throw 'Probe executable still has a live exact-path process'
""", dict(env, QA_EXE=str(exe)))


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

    reader = threading.Thread(target=read_lines, daemon=True)
    reader.start()
    kernel = C.WinDLL('kernel32', use_last_error=True)
    open_process = winapi(kernel, 'OpenProcess', W.HANDLE, W.DWORD, W.BOOL, W.DWORD)
    wait = winapi(kernel, 'WaitForSingleObject', W.DWORD, W.HANDLE, W.DWORD)
    close = winapi(kernel, 'CloseHandle', W.BOOL, W.HANDLE)
    try:
        expect('READY', 12)
        baseline_red = None
        for phase in ('COLD', 'WARM'):
            send('ARM ' + phase)
            expect('ARMED ' + phase, 10)
            proc = subprocess.Popen([str(exe)], env=env)
            watcher = None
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
                watcher = watch_handle(exe, proc.pid, env, open_process)
                send(phase + ' ' + str(proc.pid))
                if frozen_red:
                    baseline_red = receive(60)
                    if baseline_red not in FROZEN_REDS:
                        raise RuntimeError(f'Pinned baseline precise UI assertion missing; observed {baseline_red!r}')
                else:
                    expect('PASS ' + phase, 60)
            finally:
                # On an assertion failure, still take the ordinary quit path so
                # the hosted desktop is restored. Never terminate Explorer.
                try:
                    if proc.poll() is None:
                        try:
                            subprocess.run([str(exe), '--quit'], env=env, check=True, timeout=12)
                            proc.wait(timeout=12)
                        finally:
                            if proc.poll() is None:
                                proc.kill()  # only our Popen-owned exact process
                                proc.wait(timeout=8)
                    if watcher and wait(watcher, 16000) != 0:
                        raise RuntimeError('Own watch process did not exit after Smooth')
                    wait_exe_quiet(exe, env)
                    until(lambda: desk.taskbar() == before and not journal.exists(), 18, 'Explorer restoration')
                    if proc.returncode != 0 or flags() != original or (profile / 'crash.txt').exists():
                        raise RuntimeError('Normal quit or Explorer recovery failed')
                    print(phase + ': own watcher exited; original Explorer taskbar and work area restored', flush=True)
                finally:
                    if watcher:
                        close(watcher)
            if frozen_red:
                if baseline_red not in FROZEN_REDS or phase != 'COLD':
                    raise RuntimeError('Pinned baseline did not reproduce the expected omission')
                # Native Explorer is back; the fixture can now remove every
                # owned icon through the real API and confirm its final code.
                send('STOP')
                if app.wait(timeout=8) != 42:
                    raise RuntimeError('Frozen fixture did not exit through its precise assertion and clean native tray teardown')
                print('FROZEN RED: ' + FROZEN_REDS[baseline_red] + '; 18.5s actual UI, original Explorer restoration and native fixture cleanup verified', flush=True)
                return
            print(phase + ': synthetic tray buttons, exact-once/absent controls and desktop restoration passed', flush=True)
        send('STOP')
        if app.wait(timeout=8) != 0:
            raise RuntimeError('Synthetic shell notification client did not shut down cleanly')
    finally:
        if app.poll() is None:
            # The phase finally above has restored Explorer first. Ask even
            # a failed fixture to dispose its own icons through the real API.
            try:
                send('STOP')
            except (BrokenPipeError,OSError):
                pass
            app.stdin.close()
            try:
                app.wait(timeout=4)
            except subprocess.TimeoutExpired:
                app.kill()
                app.wait(timeout=6)
        reader.join(timeout=2)
        if reader.is_alive():
            raise RuntimeError('Own fixture stdout did not close after process exit')
        app.stdin.close()
        app.stdout.close()


if __name__ == '__main__':
    guard = {'CI':'true', 'GITHUB_ACTIONS':'true', 'GITHUB_SERVER_URL':'https://github.com',
             'GITHUB_REPOSITORY':'0401lucky/smooth',
             'RUNNER_ENVIRONMENT':'github-hosted', 'RUNNER_OS':'Windows', 'RUNNER_ARCH':'X64',
             'SMOOTH_PUBLIC_TRAY_BOOT':'true'}
    event = os.environ.get('GITHUB_EVENT_NAME')
    wanted_branch = 'fix/tray-registration-at-signin'
    document = json.loads(Path(os.environ['GITHUB_EVENT_PATH']).read_text(encoding='utf-8'))
    own_pr = (event == 'pull_request' and os.environ.get('GITHUB_HEAD_REF') == wanted_branch and
              document['pull_request']['head']['repo']['full_name'] == guard['GITHUB_REPOSITORY'] and
              document['pull_request']['base']['repo']['full_name'] == guard['GITHUB_REPOSITORY'])
    frozen = (sys.argv[1:] == ['--frozen-v0.6.2-only'] and own_pr and
              os.environ.get('GITHUB_WORKFLOW') == 'ci' and
              os.environ.get('SMOOTH_TRAY_COMPARE') == 'true')
    event_allowed = frozen or (len(sys.argv) == 1 and event == 'pull_request')
    if sys.platform != 'win32' or not event_allowed or any(os.environ.get(k) != v for k,v in guard.items()):
        raise SystemExit('Requires the dedicated public fork PR job or exact frozen diagnostic branch on a disposable GitHub-hosted Windows Server')
    repo = document['repository']
    if repo['private'] or repo['full_name'] != guard['GITHUB_REPOSITORY'] or sys.getwindowsversion().product_type != 3:
        raise SystemExit('Expected public fork and Windows Server; this is not a work-PC diagnostic')
    host_platform()
    if frozen:
        with temporary_probe_dir('Smooth-Tray-Frozen-') as root:
            run(fetch_frozen(root), root, frozen_red=True)
    else:
        exe = (Path(os.environ['GITHUB_WORKSPACE']) / 'target/x86_64-pc-windows-msvc/release/smooth.exe').resolve(strict=True)
        with temporary_probe_dir('Smooth-Tray-Boot-') as root:
            run(exe, root)
