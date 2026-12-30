"""Additional native release gates on a disposable public, same-repository Windows x64 PR.
No permission grant; clipboard uses --try, notification UI uses normal startup without takeover.
"""
import json
import os
from pathlib import Path
import subprocess

from hosted_fixture_registry import fixture_roots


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


def run(exe):
    if not hosted_fork_pr():
        return  # Private fixture, never run it for external PRs or on personal machines.
    exe = str(exe.resolve(strict=True))
    print('Native default clipboard history: synthetic text and bitmap across restart', flush=True)
    subprocess.run(['powershell.exe', '-NoProfile', '-Sta', '-File',
                    str(Path(__file__).resolve().with_name('native-stash.ps1')), '-Exe', exe],
                   check=True, timeout=110)
    # Distinct temporary registrations for each test. If normal COM routing
    # failed, still exercise the separately owned candidate UI after its
    # registry cleanup was verified; never turn its failure into a pass.
    com_error = None
    with fixture_roots():
        try:
            check_owned_activation()
        except subprocess.CalledProcessError as error:
            com_error = error
            print('Synthetic COM gate failed; keeping its failure and testing the separate UI gate.', flush=True)
    with fixture_roots():
        print("Native notification pill: verify the candidate's actual Windows permission and desktop behavior", flush=True)
        subprocess.run(['powershell.exe', '-NoProfile', '-Sta', '-File',
                        str(Path(__file__).resolve().with_name('native-pill.ps1')), '-Exe', exe],
                       check=True, timeout=115)
    if com_error is not None:
        raise RuntimeError('The independent synthetic COM gate failed') from com_error
