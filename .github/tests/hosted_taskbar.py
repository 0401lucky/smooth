"""Replacement-mode recovery proof for this public fork's disposable Actions VM only.

Never run on a personal/work desktop or a self-hosted runner. Does not install,
kill Explorer, edit the registry directly, or open user data. Only the synthetic
attention fixture's verified windows receive test clicks; never the real desktop.
"""
import ctypes as C
from ctypes import wintypes as W
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

from native_trial import Desktop, winapi
from native_attention import check_pixels, compile_fixture, fixture_processes_gone, fixture_settings, synthetic_environment


def state_query():
    class AppBar(C.Structure):
        _fields_ = [('size', W.DWORD), ('window', W.HWND), ('msg', W.UINT), ('edge', W.UINT),
                    ('rect', W.RECT), ('param', W.LPARAM)]
    data = AppBar(size=C.sizeof(AppBar))
    call = winapi(C.WinDLL('shell32'), 'SHAppBarMessage', C.c_size_t, W.DWORD, C.POINTER(AppBar))
    return call(4, C.byref(data))  # ABM_GETSTATE; read-only, may wait on Explorer.


def flags():
    return int(subprocess.check_output([sys.executable, __file__, '--read-appbar-state'], text=True, timeout=6))


def ps(script, env):
    return subprocess.check_output(['powershell.exe', '-NoProfile', '-NonInteractive', '-Command',
                                    "$ErrorActionPreference='Stop'; " + script], env=env, text=True, timeout=12).strip()


def until(check, seconds, what):
    end = time.monotonic() + seconds
    while not check():
        if time.monotonic() >= end:
            raise RuntimeError('Timeout: ' + what)
        time.sleep(.1)


def run(exe, home):
    desk = Desktop()
    env = synthetic_environment(home)
    if list(desk.windows('SmoothShellHost')) or ps("@(Get-CimInstance Win32_Process -Filter \"Name = 'smooth.exe'\").Count", env) != '0':
        raise RuntimeError('A Smooth process already exists; left the desktop alone')
    before = desk.taskbar()
    if len(before[0]) != 1 or not before[0][0][2]:
        raise RuntimeError('Need a single visible Explorer taskbar in the isolated session')
    bar, explorer, _ = before[0][0]
    look = desk.bar_look(bar)
    if look.mark or look.keymark or (look.attrs and look.attrs[1] == 0):
        raise RuntimeError('Explorer already marked or transparent; refusing to take it over')

    def restored():
        return desk.taskbar() == before and desk.bar_look(bar) == look
    if ps('(Get-Process -Id ' + str(explorer) + ').Path', env).lower() != str(Path(os.environ['WINDIR']) / 'explorer.exe').lower():
        raise RuntimeError('Initial taskbar does not belong to Windows Explorer')
    original = flags()
    if original not in range(4):
        raise RuntimeError('Unrecognised original appbar flags')
    journal = home / 'taskbar.txt'
    harness = home / 'fixture'
    harness.mkdir()
    fixture = compile_fixture(harness)
    (home / 'config.toml').write_text(fixture_settings().replace('replace_taskbar = false', 'replace_taskbar = true'), encoding='utf-8')
    kernel = C.WinDLL('kernel32', use_last_error=True)
    open_process = winapi(kernel, 'OpenProcess', W.HANDLE, W.DWORD, W.BOOL, W.DWORD)
    wait = winapi(kernel, 'WaitForSingleObject', W.DWORD, W.HANDLE, W.DWORD)
    close = winapi(kernel, 'CloseHandle', W.BOOL, W.HANDLE)

    probe_failure = None
    for ending in ('quit', 'lost-process'):
        proc = subprocess.Popen([str(exe)], env=env)
        started = time.monotonic()
        watcher = None
        try:
            def taken():
                if proc.poll() is not None:
                    raise RuntimeError('Replacement exited before takeover')
                return (journal.is_file() and desk.owner(bar) == explorer and desk.taken_transparent(bar, look)
                        and any(desk.owner(h) == proc.pid for h in desk.windows('SmoothShellHost', str(home)))
                        and any(desk.owner(h) == proc.pid and desk.visible(h) for h in desk.windows('SmoothShell')))
            until(taken, 15, 'own bar visible; original Explorer shown, marked and alpha zero')
            if int(journal.read_text(encoding='utf-8').strip()) != original or flags() & 1 == 0:
                raise RuntimeError('Saved or active ABM_GETSTATE did not match actual takeover')
            # Pin a *wait-only* handle to the watch process for this exact EXE and
            # child. Never kill an observer, a process name, or a PID found by C/WMI.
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
""", dict(env, QA_EXE=str(exe), QA_PID=str(proc.pid)))
            watcher = open_process(0x00100000, False, int(observer))  # SYNCHRONIZE, not PROCESS_TERMINATE
            if not watcher:
                raise C.WinError(C.get_last_error())
            if ending == 'quit':
                # Exercise the *same* shipped EXE during actual takeover, not just
                # a separate trial or an offscreen renderer; then verify restoration.
                try:
                    check_pixels(fixture, proc.pid, env, takeover=True)
                except subprocess.CalledProcessError as error:
                    # Still fail the job, but distinguish the original UI failure from
                    # an independent recovery failure if the fixture is fully gone.
                    if not fixture_processes_gone():
                        raise RuntimeError('Failed attention probe left live fixture processes') from error
                    probe_failure = error
                    print('Attention probe FAILED; still verifying actual normal and abnormal restoration', flush=True)
                if not taken() or flags() & 1 == 0:
                    raise RuntimeError('Desktop takeover was lost during the attention test')
                if probe_failure is None:
                    print('Live attention/foreground probe passed before ordinary-mode quit', flush=True)
                subprocess.run([str(exe), '--quit'], env=env, check=True, timeout=12)
            else:
                if time.monotonic() - started > 45:
                    raise RuntimeError('Will not simulate loss after the relaunch threshold')
                proc.kill()  # Popen owns this one process, never an arbitrary PID.
            code = proc.wait(timeout=10)
            if (ending == 'quit') != (code == 0):
                raise RuntimeError(f'Unexpected {ending} exit status {code}')
            if wait(watcher, 16000) != 0:
                raise RuntimeError('Watch did not leave after restoring the desktop')
            until(lambda: not journal.exists() and restored(), 3, 'unchanged desktop, no recovery journal')
            if flags() != original or (home / 'crash.txt').exists() or list(desk.windows('SmoothShellHost', str(home))):
                raise RuntimeError('Appbar flags or Smooth state not restored')
            print(f'{ending}: original flags={original}, prior Explorer HWND/owner/visibility/layered attributes and work area restored; '
                  'own watcher exited, journal removed', flush=True)
        finally:
            if proc.poll() is None:
                proc.kill()
                proc.wait(timeout=6)
            if watcher:
                # Give the guardian its existing recovery deadline on failures too.
                # Do not replace its work with an explicit restore while it is alive.
                wait(watcher, 16000)
                close(watcher)
            # Only the failed path may use the explicit recovery command; never
            # count this as a successful automatic restore. No direct writes to Explorer.
            if (journal.exists() or not restored() or flags() != original) and desk.owner(bar) == explorer:
                journal.write_text(str(original), encoding='ascii')
                subprocess.run([str(exe), '--restore'], env=env, check=True, timeout=10)
                until(lambda: not journal.exists() and restored(), 3, 'fallback restore')
                if flags() != original:
                    raise RuntimeError('Explicit restore did not recover original flags')
                raise RuntimeError('Test needed manual fallback restoration')
    if probe_failure is not None:
        raise RuntimeError('Attention probe failed despite successful automatic desktop recovery') from probe_failure


if __name__ == '__main__':
    if sys.argv[1:] == ['--read-appbar-state'] and sys.platform == 'win32':
        print(state_query())
    else:
        required = {'CI': 'true', 'GITHUB_ACTIONS': 'true', 'GITHUB_SERVER_URL': 'https://github.com',
                    'GITHUB_REPOSITORY': '0401lucky/smooth', 'GITHUB_EVENT_NAME': 'pull_request',
                    'RUNNER_ENVIRONMENT': 'github-hosted', 'RUNNER_OS': 'Windows', 'RUNNER_ARCH': 'X64',
                    'SMOOTH_PUBLIC_DISPOSABLE_JOB': 'true'}
        if sys.platform != 'win32' or any(os.environ.get(k) != v for k, v in required.items()):
            raise SystemExit('Refusing replacement test outside the public fork\'s dedicated GitHub-hosted PR job')
        if sys.getwindowsversion().product_type != 3 or len(sys.argv) != 1:
            raise SystemExit('Requires the dedicated Windows Server VM with no arguments')
        exe = (Path(os.environ['GITHUB_WORKSPACE']) / 'target/x86_64-pc-windows-msvc/release/smooth.exe').resolve(strict=True)
        with tempfile.TemporaryDirectory(prefix='Smooth-Guard-') as tmp:
            run(exe, Path(tmp).resolve())
