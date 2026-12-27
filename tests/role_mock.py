"""S638: two awaited role turns survive a simultaneous release on the served mock.

Run after the mock component build so mock/logic.wasm matches mock/logic/src.
"""
import json
import os
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import shutil
import subprocess
import tempfile
import time
import urllib.error
import urllib.request
from urllib.parse import urlparse

ROOT = Path(__file__).resolve().parents[1]


def dev(*args):
    p = subprocess.run([os.environ.get('WATANE_DEV_BIN', 'watane-dev'), *args], text=True, capture_output=True, timeout=180, check=False)
    if p.returncode:
        raise AssertionError(f'watane-dev {args}: {p.stdout}\n{p.stderr}')
    return json.loads(p.stdout.splitlines()[-1])['result']


def call(preview, package, fn, args):
    page = next(p['url'] for p in preview['pages'] if urlparse(p['url']).hostname.split('.')[0] == package)
    port = urlparse(preview['mcp']['url']).port
    request = urllib.request.Request(f'http://localhost:{port}/call',
        json.dumps({'fn': fn, 'args': args}).encode(),
        headers={'Host': urlparse(page).netloc, 'Origin': page.rstrip('/'), 'Content-Type': 'application/json'})
    try:
        with urllib.request.urlopen(request, timeout=30) as response:
            return json.load(response)['value']
    except urllib.error.HTTPError as error:
        return {'http': error.code, 'body': error.read().decode()}


def ok(value):
    assert 'ok' in value, value
    return value['ok']


def test(preview, rounds):
    profile, subject, answer = 'rater', 'same-moment', '[{"type":"text","text":"rated"}]'
    ok(call(preview, 'agent', 'script.install', dict(profile=profile, subject=subject, answer=answer, failed=False)))
    ok(call(preview, 'agent', 'script.allow', dict(client='local/c5client', profile=profile)))
    failures = []
    for i in range(rounds):
        ok(call(preview, 'agent', 'script.hold', dict(profile=profile, subject=subject)))
        before = ok(call(preview, 'c5client', 'api.list', {}))
        keys = [f's638-{i}-a', f's638-{i}-b']
        with ThreadPoolExecutor(max_workers=2) as pool:
            turns = [pool.submit(call, preview, 'c5client', 'api.role-turn',
                dict(key=key, profile=profile, text=subject)) for key in keys]
            for _ in range(100):
                if len(ok(call(preview, 'c5client', 'api.list', {}))) >= len(before) + 2:
                    break
                time.sleep(.05)
            else:
                raise AssertionError('two held role sessions did not appear')
            # All three fixture controls race the two awaited finishes on one state key.
            with ThreadPoolExecutor(max_workers=3) as controls:
                changes = [
                    controls.submit(call, preview, 'agent', 'script.install',
                        dict(profile=profile, subject=subject, answer=answer, failed=False)),
                    controls.submit(call, preview, 'agent', 'script.hold',
                        dict(profile=profile, subject='other-subject')),
                    controls.submit(call, preview, 'agent', 'script.release',
                        dict(profile=profile, subject=subject)),
                ]
                for change in changes:
                    ok(change.result(timeout=30))
            results = [turn.result(timeout=30) for turn in turns]
        try:
            ids = ok(call(preview, 'c5client', 'api.list', {}))
            assert len(ids) == len(before) + 2, (i, ids)
            for key, result in zip(keys, results):
                value = ok(result)
                assert value['answer'] == 'rated', (i, result)
                assert call(preview, 'c5client', 'api.role-turn', dict(key=key, profile=profile, text=subject)) == result
                entries = [json.loads(entry) for entry in ok(call(preview, 'c5client', 'api.read', dict(session=value['session'], after=0, before=None, max=256)))['entries']]
                assert sum(entry['kind'] == 'message' and entry['body'].get('role') == 'agent' for entry in entries) == 1, (i, entries)
            print(f'PASS S638 simultaneous role turns {i+1}/{rounds}', flush=True)
        except AssertionError as error:
            failures.append((i+1, results, str(error)))
            print(f'FAIL S638 simultaneous role turns {i+1}/{rounds}: {results!r}: {error}', flush=True)
    assert not failures, f'{len(failures)}/{rounds} failed: {failures!r}'



def main():
    import sys
    rounds = int(sys.argv[1]) if len(sys.argv) > 1 else 1
    # Each round keeps two sessions; the served mock caps one owner at 64.
    if not 1 <= rounds <= 31:
        raise ValueError('rounds must be between 1 and 31 (64 stored-session cap)')
    with tempfile.TemporaryDirectory(prefix='s638-role-mock-', dir=ROOT.parent) as folder:
        root = Path(folder)
        shutil.copytree(ROOT / 'mock', root / 'agent', ignore=shutil.ignore_patterns('target', 'logic.wasm'))
        built = ROOT / 'mock/logic.wasm'
        if built.is_file():
            shutil.copy2(built, root / 'agent/logic.wasm')
        shutil.copytree(ROOT / 'console/test/host/c5client', root / 'c5client', ignore=shutil.ignore_patterns('target', 'logic.wasm'))
        shutil.copytree(root / 'agent/wit/deps', root / 'c5client/wit/deps', dirs_exist_ok=True)
        (root / 'c5client/.watane-dev.json').write_text(json.dumps({'local_providers': {'agent': str(root / 'agent')}}))
        preview = None
        try:
            dev('add', str(root / 'agent'), '--json', '--dir', str(root / 'c5client'))
            preview = dev('serve', '--json', '--dir', str(root / 'c5client'))
            test(preview, rounds)
        finally:
            if preview:
                dev('serve', '--stop', '--json', '--dir', str(root / 'c5client'))


if __name__ == '__main__':
    main()
