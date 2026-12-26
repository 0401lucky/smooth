"""Exercise the actual publish shell against a local fake GitHub, never real releases.

Run on Linux: python3 .github/tests/test_release.py (requires bash and jq).
"""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile
import textwrap
import unittest

WORKFLOW = Path(__file__).resolve().parents[1] / 'workflows' / 'release.yml'
SHELL = textwrap.dedent(WORKFLOW.read_text().split('        run: |\n', 1)[1])
REPO = '0401lucky/smooth'
COMMIT, OTHER = 'a' * 40, 'b' * 40
TAG, VERSION = 'v0.5.0', '0.5.0'
EXE = b'synthetic release bytes (not an executable)'
SHA = hashlib.sha256(EXE).hexdigest()
NOTES = '\n中文发布说明。\n\n'

# Fake gh uses persistent state so a second actual Bash invocation retries the
# same tag/draft. No credentials, network, checkout, or real GitHub are involved.
GH = r'''#!/usr/bin/env python3
import json, os, sys
from pathlib import Path
p = Path('github.json')
s = json.loads(p.read_text())
a = sys.argv[1:]
repo, tag = os.environ['GITHUB_REPOSITORY'], os.environ['TAG']
commit, version, sha = [os.environ[x] for x in ('COMMIT','VERSION','SHA256')]
def save(): p.write_text(json.dumps(s))
def emit(v): print(json.dumps(v))
def reject(): sys.exit(1)
def field(n): return next(x.split('=',1)[1] for x in a if x.startswith(n+'='))
if a[0] == 'api':
    if a[1] == 'graphql':
        if s.get('lookup_failure'): emit({'errors':[{'message':'lookup failed'}]})
        else: emit({'data':{'repository':{'release':{'databaseId':42} if s.get('draft') else None}}})
    elif a[1:3] == ['--method','POST']:
        assert a[3] == f'repos/{repo}/git/refs'
        assert field('ref') == f'refs/tags/{tag}' and field('sha') == commit
        s['calls'].append('post-tag')
        if 'collision' in s:
            s['tag_commit'] = s['collision']; save(); reject()
        assert s.get('tag_commit') is None and not s.get('draft')
        s['tag_commit'] = commit; save(); emit({})
    elif '/commits/heads/' in a[1]:
        s['branch_reads'] = s.get('branch_reads',0)+1; save()
        print(s.get('later_branch',s['branch']) if s['branch_reads'] > 1 else s['branch'])
    elif '/compare/' in a[1]: print(s['ancestor'])
    elif '/git/matching-refs/' in a[1]:
        if s.get('refs_failure'): reject()
        refs = [{'ref':f'refs/tags/{tag}1'}] if s.get('prefix') else []
        if s.get('tag_commit'): refs.append({'ref':f'refs/tags/{tag}'})
        emit(refs)
    elif '/commits/tags/' in a[1]:
        if not s.get('tag_commit'): reject()
        print(s['tag_commit'])
    elif a[1] == '-H':
        assert a[3] == f'repos/{repo}/contents/CHANGELOG.md?ref={commit}'
        print(s['changelog'],end='')
    else: raise AssertionError(a)
elif a[:2] == ['release','create']:
    assert a[2:4] == [tag,'package/smooth.exe'] and '--draft' in a and '--verify-tag' in a
    assert '--target' in a and a[a.index('--target')+1] == commit
    assert '--repo' in a and a[a.index('--repo')+1] == repo
    assert s['tag_commit'] == commit and not s.get('draft')
    s['calls'].append('create-draft')
    s['draft'] = dict(isDraft=True,isPrerelease=False,tagName=tag,name='Smooth '+version,
                      body=Path('notes.md').read_text(),assets=[dict(name='smooth.exe',state='uploaded',
                      size=Path('package/smooth.exe').stat().st_size,digest='sha256:'+sha)])
    if s.get('retarget_after_create'): s['tag_commit'] = s['retarget_after_create']
    save()
    if s.get('lost_create_response'): reject()
elif a[:2] == ['release','view']:
    if s.get('draft'): emit(s['draft'])
    else: reject()
else: raise AssertionError(a)
'''


class ReleaseTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.path = Path(self.tmp.name)
        (self.path / 'bin').mkdir()
        (self.path / 'package').mkdir()
        (self.path / 'package/smooth.exe').write_bytes(EXE)
        for name, script in [('gh', GH), ('sleep', '#!/bin/sh\nexit 0\n')]:
            file = self.path / 'bin' / name
            file.write_text(script)
            file.chmod(0o755)
        self.env = dict(os.environ, PATH=str(self.path / 'bin') + ':' + os.environ['PATH'],
                        GH_TOKEN='offline-test', GITHUB_REPOSITORY=REPO, GITHUB_SHA=COMMIT,
                        GITHUB_EVENT_NAME='workflow_dispatch', GITHUB_REF='refs/heads/main',
                        BRANCH='main', TAG=TAG, VERSION=VERSION, COMMIT=COMMIT, SHA256=SHA)
        self.initial = dict(branch=COMMIT, ancestor=COMMIT, tag_commit=None, calls=[],
                            changelog='# Changes\n\n## ' + VERSION + '\n' + NOTES + '## 0.4.0\nOld.\n')

    def state(self):
        return json.loads((self.path / 'github.json').read_text())

    def draft(self, **change):
        draft = dict(isDraft=True, isPrerelease=False, tagName=TAG, name='Smooth '+VERSION, body=NOTES,
                     assets=[dict(name='smooth.exe', state='uploaded', size=len(EXE), digest='sha256:'+SHA)])
        return dict(draft, **change)

    def run_script(self, *, success, calls, state=None, env=None, retry=False):
        if not retry:
            (self.path / 'github.json').write_text(json.dumps(dict(self.initial, **(state or {}))))
        result = subprocess.run(['bash', '-c', SHELL], cwd=self.path,
                                env=dict(self.env, **(env or {})), capture_output=True, text=True, timeout=20)
        self.assertEqual(result.returncode == 0, success, result.stdout + result.stderr)
        self.assertEqual(self.state()['calls'], calls, result.stdout + result.stderr)

    def test_dispatch_and_idempotent_retry(self):
        self.run_script(success=True, calls=['post-tag','create-draft'], state={'prefix': True})
        self.run_script(success=True, calls=['post-tag','create-draft'], retry=True)
        self.assertEqual(self.state()['tag_commit'], COMMIT)

    def test_native_tag_push_on_default_branch_ancestor(self):
        env = dict(GITHUB_EVENT_NAME='push', GITHUB_REF='refs/tags/'+TAG)
        self.run_script(success=True, calls=['create-draft'], state={'tag_commit':COMMIT,'branch':OTHER}, env=env)
        self.run_script(success=False, calls=[], env=env)

    def test_rejections_before_mutation(self):
        for env, state in [({'GITHUB_REPOSITORY':'another/smooth'},{}), ({'GITHUB_REF':'refs/heads/dev'},{}),
                           ({'BRANCH':'other'},{}), ({'GITHUB_EVENT_NAME':'pull_request'},{}),
                           ({'GITHUB_SHA':OTHER},{}), ({'SHA256':'0'*64},{}),
                           ({'TAG':'v0.5.1'},{}), ({'TAG':'v0.05.0'},{}),
                           ({'TAG':'v4294967296.0.0','VERSION':'4294967296.0.0'},{}),
                           ({'TAG':'v999999999999999999999.0.0','VERSION':'999999999999999999999.0.0'},{}),
                           ({},{'branch':OTHER}), ({},{'later_branch':OTHER}), ({},{'ancestor':OTHER}),
                           ({},{'refs_failure':True}), ({},{'lookup_failure':True}),
                           ({},{'tag_commit':OTHER}), ({},{'draft':self.draft()}),
                           ({},{'changelog':'# Changes\n## 0.4.0\nWrong version\n'}),
                           ({},{'changelog':'# Changes\n## 0.5.0\n\n## 0.4.0\nOld\n'})]:
            with self.subTest(env=env, state=state):
                self.run_script(success=False, calls=[], state=state, env=env)

    def test_collision_and_existing_tag(self):
        self.run_script(success=True, calls=['post-tag','create-draft'], state={'collision':COMMIT})
        self.run_script(success=False, calls=['post-tag'], state={'collision':OTHER})
        self.run_script(success=False, calls=['post-tag'], state={'collision':None})
        self.run_script(success=True, calls=['create-draft'], state={'tag_commit':COMMIT})

    def test_existing_draft_must_match(self):
        self.run_script(success=True, calls=[], state={'tag_commit':COMMIT,'draft':self.draft()})
        for d in [self.draft(isDraft=False),self.draft(isPrerelease=True),self.draft(name='other'),
                  self.draft(body='other'),self.draft(assets=[]),
                  self.draft(assets=[dict(name='smooth.exe',state='uploaded',size=len(EXE),digest='sha256:'+'0'*64)])]:
            with self.subTest(draft=d):
                self.run_script(success=False, calls=[], state={'tag_commit':COMMIT,'draft':d})

    def test_interrupted_creation_and_retarget(self):
        self.run_script(success=False, calls=['post-tag','create-draft'], state={'lost_create_response':True})
        self.run_script(success=True, calls=['post-tag','create-draft'], retry=True)
        self.run_script(success=False, calls=['post-tag','create-draft'], state={'retarget_after_create':OTHER})


if __name__ == '__main__':
    unittest.main(verbosity=2)
