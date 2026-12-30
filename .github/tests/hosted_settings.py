"""Isolated native Windows settings search, file-dialog round trip and live reload."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import tomllib

from hosted_taskbar import until
from native_attention import fixture_settings, synthetic_environment
from native_trial import Desktop, host_platform


def run():
    if sys.platform != 'win32' or any(os.environ.get(k) != v for k, v in {
        'GITHUB_ACTIONS': 'true', 'GITHUB_SERVER_URL': 'https://github.com', 'GITHUB_EVENT_NAME': 'pull_request',
        'GITHUB_REPOSITORY': '0401lucky/smooth', 'RUNNER_ENVIRONMENT': 'github-hosted', 'RUNNER_ARCH': 'X64',
    }.items()) or os.environ.get('GH_TOKEN') or os.environ.get('GITHUB_TOKEN'):
        raise SystemExit('Public fork disposable Windows x64 PR runner only')
    event = json.loads(Path(os.environ['GITHUB_EVENT_PATH']).read_text(encoding='utf-8'))
    if event['repository']['private'] or event['pull_request']['base']['repo']['full_name'] != '0401lucky/smooth':
        raise SystemExit('Unexpected repository')
    host_platform()
    d = Desktop()
    if list(d.windows('SmoothShellHost')) or not any(v for _, _, v in d.taskbar()[0]):
        raise SystemExit('Expected a clean desktop with a visible Explorer taskbar')
    exe = (Path(os.environ['GITHUB_WORKSPACE'])/'target/x86_64-pc-windows-msvc/release/smooth.exe').resolve(strict=True)
    fw = Path(os.environ['WINDIR'])/'Microsoft.NET/Framework64/v4.0.30319'
    with tempfile.TemporaryDirectory(dir=os.environ['RUNNER_TEMP'], prefix='Smooth-Settings-') as temp:
        root = Path(temp).resolve()
        home = root/'state'
        home.mkdir()
        env = synthetic_environment(home)
        # Trial mode never takes over Explorer or physical input; the accessibility
        # tests still use the real running program, OS file dialogs and directory watcher.
        env['SMOOTH_TEST'] = '1'
        (home/'config.toml').write_text(fixture_settings() + '\n[quick]\npercent = true\n', encoding='utf-8')
        harness = root/'SettingsProbe.exe'
        subprocess.run([str(fw/'csc.exe'), '/nologo', '/warnaserror+', '/platform:x64', '/out:'+str(harness),
                        *['/reference:'+str(fw/'WPF'/(s+'.dll')) for s in ('UIAutomationClient','UIAutomationTypes','WindowsBase')],
                        str(Path(__file__).with_name('native_settings.cs'))], check=True, timeout=30)
        proc = subprocess.Popen([exe,'--try'], env=env, cwd=root)
        try:
            until(lambda: any(d.owner(h) == proc.pid for h in d.windows('SmoothShellHost',str(home))), 18, 'own trial host')
            subprocess.run([exe], env=env, check=True, timeout=12)  # Normal second launch opens Settings.
            subprocess.run([harness,str(proc.pid),str(exe)], env=env, check=True, timeout=100)
            # Compare parsed settings, not whitespace, comments or TOML quote style.
            def settings(path):
                return tomllib.loads(path.read_text(encoding='utf-8-sig'))
            exported, imported, persisted = (settings(p) for p in (root/'export.toml', root/'import.toml', home/'config.toml'))
            if exported['quick']['percent'] or not imported['quick']['percent'] or imported != persisted:
                raise ValueError('Imported settings did not persist exactly')
            for conf in (exported, imported):
                if conf['general']['language'] != 'en' or conf['ai']['t3'] or conf['feeds']['clipboard']:
                    raise ValueError('Synthetic language or privacy settings changed')
                if conf['look']['shadows'] != 35:
                    raise ValueError('Appearance slider value did not survive export or import')
                if (any(conf['ai'][k] for k in ('wsl','claude','claude_code','codex','ask_claude','ask_codex','orca'))
                        or conf['pill']['lyrics'] or conf['search']['everything']
                        or any(conf['alerts'][k] != 'off' for k in ('copilot','opencode'))):
                    raise ValueError('A source not enabled in the fixture was activated')
        finally:
            try:
                if proc.poll() is None:
                    subprocess.run([exe,'--quit'], env=env, check=True, timeout=14)
                    proc.wait(timeout=14)
            finally:
                if proc.poll() is None:
                    proc.kill()
                    proc.wait(timeout=10)
        if proc.returncode != 0 or list(d.windows('SmoothShellHost',str(home))) or not any(v for _, _, v in d.taskbar()[0]):
            raise RuntimeError('The test trial failed to exit cleanly')


if __name__ == '__main__':
    run()
    # Run supplementary privacy gates only after the original shell/desktop
    # checks so even a real notification-fixture failure cannot mask tray or
    # takeover results. Both suites still have to pass in the native job.
    import hosted_notification
    hosted_notification.run(Path(os.environ['GITHUB_WORKSPACE'])/'target/x86_64-pc-windows-msvc/release/smooth.exe')
