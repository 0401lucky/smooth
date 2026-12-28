"""Additional, non-interactive Windows 11 QA on the *same* Windows x64 artifact.

Only for the explicitly named disposable public GitHub-hosted ARM64 QA branch.
Exercise the live OS ShellHook -> actual Smooth button's accessible state, not
pointer/foreground actions or visual appearance. Does not substitute for real
native input or the separately tested offline renderer. The calling workflow
must verify the immutable source run, artifact IDs and commit before download.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time

from native_attention import fixture_settings, synthetic_environment, compile_fixture, fixture_processes_gone
from native_trial import Desktop, host_platform


REF = 'refs/heads/aries/arm64-input-diagnosis-061'


def verify_scope():
    expected = {'GITHUB_ACTIONS': 'true', 'RUNNER_ENVIRONMENT': 'github-hosted',
                'GITHUB_SERVER_URL': 'https://github.com', 'GITHUB_REPOSITORY': '0401lucky/smooth',
                'RUNNER_OS': 'Windows', 'RUNNER_ARCH': 'ARM64', 'GITHUB_REF': REF,
                'SMOOTH_DISPOSABLE_BACKGROUND_ATTENTION': 'true'}
    if sys.platform != 'win32' or any(os.environ.get(k) != v for k, v in expected.items()):
        raise RuntimeError('Dedicated disposable Win11 ARM64 QA branch only; never a personal or work desktop')
    event = os.environ.get('GITHUB_EVENT_NAME')
    payload = json.loads(Path(os.environ['GITHUB_EVENT_PATH']).read_text(encoding='utf-8'))
    repo = payload.get('repository', {})
    if (event not in ('push', 'workflow_dispatch') or repo.get('full_name') != expected['GITHUB_REPOSITORY']
            or repo.get('private') is not False or repo.get('default_branch') != 'main'
            or event == 'push' and (payload.get('ref') != REF or payload.get('deleted') is not False)
            or host_platform() != 'win11-arm64'):
        raise RuntimeError('Expected this public fork\'s actual Windows 11 ARM64 hosted client')


def verify_artifact(exe, digest):
    if not re.fullmatch('[0-9a-fA-F]{64}', digest):
        raise ValueError('Expected SHA256 must be a full immutable candidate digest')
    sha = hashlib.sha256()
    with exe.open('rb') as source:
        for block in iter(lambda: source.read(1024 * 1024), b''):
            sha.update(block)
    actual = sha.hexdigest()
    if actual != digest.lower():
        raise RuntimeError('Downloaded candidate differs from the previously tested native Windows build')
    print(f'Exact candidate SHA256 verified: {actual}; {exe.stat().st_size} bytes', flush=True)


def run(exe, root):
    desktop = Desktop()
    initial = desktop.taskbar()
    if (any(desktop.windows('SmoothShellHost')) or any(desktop.windows('SmoothShell'))
            or not any(v for _, _, v in initial[0]) or not fixture_processes_gone()):
        raise RuntimeError('Expected a fresh desktop, visible Explorer, and no existing test processes')
    profile = root / 'profile'
    profile.mkdir()
    (profile / 'config.toml').write_text(fixture_settings(), encoding='utf-8')
    env = synthetic_environment(profile)
    fixture = compile_fixture(root, Path(__file__).with_suffix('.cs'))
    proc = subprocess.Popen([str(exe), '--try'], env=env)
    try:
        limit = time.monotonic() + 20
        while not (any(desktop.owner(h) == proc.pid for h in desktop.windows('SmoothShellHost', str(profile)))
                   and any(desktop.owner(h) == proc.pid and desktop.visible(h) for h in desktop.windows('SmoothShell'))):
            if proc.poll() is not None or time.monotonic() > limit:
                raise RuntimeError('Own Smooth trial did not produce its windows')
            time.sleep(.15)
        subprocess.run([str(fixture), str(proc.pid)], env=env, check=True, timeout=100)
        subprocess.run([str(exe), '--quit'], env=env, check=True, timeout=10)
        if proc.wait(timeout=10) != 0:
            raise RuntimeError('Trial did not exit normally')
    finally:
        if proc.poll() is None:
            proc.kill()  # Only this exact Popen, never arbitrary process names.
            proc.wait(timeout=10)
        if (desktop.taskbar() != initial or any(desktop.windows('SmoothShellHost')) or any(desktop.windows('SmoothShell'))
                or not fixture_processes_gone() or (profile / 'taskbar.txt').exists() or (profile / 'crash.txt').exists()):
            raise RuntimeError('Own probe failed to preserve Explorer and dispose all synthetic processes/windows')
        print('Explorer state unchanged, all test processes left, no crash or takeover record.', flush=True)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('exe', type=Path)
    parser.add_argument('--sha256', required=True)
    args = parser.parse_args()
    verify_scope()
    exe = args.exe.resolve(strict=True)
    verify_artifact(exe, args.sha256)
    with tempfile.TemporaryDirectory(prefix='Smooth-Background-QA-') as folder:
        run(exe, Path(folder).resolve())
