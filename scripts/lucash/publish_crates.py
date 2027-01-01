"""Plan, publish or verify the crates from a verified Lucash checkout."""
import argparse
from email.utils import parsedate_to_datetime
import hashlib
import http.client
import io
import json
import os
from pathlib import Path
import re
import subprocess
import tarfile
import time
import tomllib
import urllib.error
import urllib.request

import distribute_release as release

ORDER = (
    'lucash-wasm', 'lucash-lv', 'lucash-brush-parser', 'lucash-syntax',
    'lucash-brush-core', 'lucash-brush-winnow-args-adapter', 'lucash-brush-interactive',
    'lucash-brush-builtins', 'lucash-runtime', 'lsc', 'lucash-brush-shell', 'lucash',
)
OPTIONAL = {'brush-coreutils-builtins', 'brush-experimental-builtins'}
API = 'https://crates.io/api/v1/crates/'
RATE_LIMIT = re.compile(r'try again after ([A-Za-z]{3}, \d{1,2} [A-Za-z]{3} \d{4} \d\d:\d\d:\d\d GMT)', re.I)


def packages(metadata, tag):
    release.require(release.TAG, tag, 'stable tag')
    selected = {p['name']: p for p in metadata['packages'] if p['publish'] != []}
    if set(selected) != set(ORDER):
        raise ValueError(f'Unexpected publishable crate set: {set(selected) ^ set(ORDER)}')
    result = {}
    for name in ORDER:
        package = selected[name]
        version = package['version']
        release.require(release.TAG, 'v' + version, name)
        if not name.startswith('lucash-brush-') and version != tag[1:]:
            raise ValueError(f'{name} {version} does not match {tag}')
        for dependency in package['dependencies']:
            if not dependency.get('path') or dependency['kind'] == 'dev':
                continue
            target = dependency['name']
            if target in OPTIONAL and dependency['optional']:
                continue
            if target not in result or dependency['req'] != '^' + result[target]['version']:
                raise ValueError(f'Check dependency order and version: {name} requires {target} {dependency["req"]}')
        result[name] = package
    return result


def read_workspace(tag):
    metadata = json.loads(subprocess.check_output(['cargo', 'metadata', '--locked', '--no-deps', '--format-version', '1']))
    plan = packages(metadata, tag)
    lock = tomllib.loads(Path('Cargo.lock').read_text())
    locked = {item['name']: item['version'] for item in lock['package'] if 'source' not in item}
    for name, package in plan.items():
        if locked.get(name) != package['version']:
            raise ValueError(f'Stale Cargo.lock for {name}')
    return plan


def check_versions():
    version = tomllib.loads(Path('lucash/lsc/Cargo.toml').read_text())['package']['version']
    tag = 'v' + version
    plan = read_workspace(tag)
    tags = subprocess.check_output(['git', 'tag', '--merged', 'HEAD', '--sort=-v:refname', '--list', 'v*'], text=True)
    previous = next(value for value in tags.splitlines() if release.TAG.fullmatch(value))
    if previous == tag:
        return
    if tuple(map(int, version.split('.'))) < tuple(map(int, previous[1:].split('.'))):
        raise ValueError(f'Release {tag} precedes {previous}')
    for package in plan.values():
        manifest = Path(package['manifest_path']).relative_to(Path.cwd())
        old = subprocess.check_output(['git', 'show', f'{previous}:{manifest}'], text=True)
        prior = tomllib.loads(old)['package']['version']
        if tuple(map(int, package['version'].split('.'))) < tuple(map(int, prior.split('.'))):
            raise ValueError(f'{package["name"]} version precedes {prior}')
        if package['version'] == prior:
            require_unchanged(previous, manifest.parent, package['name'])


def require_unchanged(original, directory, name):
    if subprocess.check_output(['git', 'diff', '--name-only', original, 'HEAD', '--', directory]):
        raise ValueError(f'{name} source changed since {original}. Bump the crate version.')


def check_optional_dependencies(plan):
    for package in plan.values():
        for dependency in package['dependencies']:
            name = dependency['name']
            if name not in OPTIONAL or not dependency.get('path'):
                continue
            version = dependency['req'].removeprefix('^')
            release.require(release.TAG, 'v' + version, name)
            if not indexed(name, version):
                raise ValueError(f'Unresolved optional dependency: {name} {version}')


def checkout_source(tag, commit):
    release.require(release.TAG, tag, 'stable tag')
    release.require(release.COMMIT, commit, 'source SHA')
    resolved = subprocess.check_output(['git', 'rev-parse', '--verify', f'refs/tags/{tag}^{{commit}}'], text=True).strip()
    if resolved != commit:
        raise ValueError('Release tag does not match source SHA')
    subprocess.run(['git', 'worktree', 'add', '--detach', 'source', resolved], check=True)


def package_workspace():
    args = [arg for name in ORDER for arg in ('-p', name)]
    subprocess.run(['cargo', 'package', '--locked', *args], check=True)


def check_source(tag, commit):
    release.require(release.COMMIT, commit, 'source SHA')
    release.require(release.TAG, tag, 'stable tag')
    if subprocess.check_output(['git', 'rev-parse', 'HEAD'], text=True).strip() != commit:
        raise ValueError('Wrong checkout SHA')
    if subprocess.check_output(['git', 'status', '--porcelain']):
        raise ValueError('Dirty release checkout')
    release.require_latest(tag, release.github_json(f'repos/{release.REPO}/releases/latest'))
    if release.tag_commit(tag) != commit:
        raise ValueError('Release tag moved')


def fetch(url):
    request = urllib.request.Request(url, headers={'User-Agent': 'lucash-cd (https://github.com/lucash-org/lucash)'})
    try:
        with urllib.request.build_opener(release.NoRedirect).open(request, timeout=30) as response:
            if response.status != 200:
                raise ValueError(f'Unexpected HTTP {response.status} for {url}')
            return response.read()
    except urllib.error.HTTPError as error:
        if error.code == 404:
            return None
        if error.code == 429 or 500 <= error.code <= 599:
            raise release.TransientAPIError(f'HTTP {error.code} for {url}') from None
        raise
    except (urllib.error.URLError, TimeoutError, http.client.HTTPException, ConnectionError):
        raise release.TransientAPIError(f'Temporary error fetching {url}') from None


def indexed(name, version):
    prefix = '3/' + name[0] if len(name) == 3 else f'{name[:2]}/{name[2:4]}'
    data = fetch(f'https://index.crates.io/{prefix}/{name}')
    if not data:
        raise ValueError(f'Missing index for {name}')
    for line in data.splitlines():
        row = json.loads(line)
        if row['vers'] == version:
            if row['name'] != name or row['yanked'] is not False:
                raise ValueError(f'Invalid or yanked index entry for {name} {version}')
            return release.require(release.DIGEST, row['cksum'], 'index checksum')
    return None


def check_contents(archive, package, original):
    root = Path(package['manifest_path']).parent
    stem = f'{package["name"]}-{package["version"]}'
    files = subprocess.check_output(['cargo', 'package', '--list', '--locked', '--offline',
                                     '-p', package['name']], text=True).splitlines()
    members = archive.getmembers()
    if (len(members) != len(files) or any(not member.isfile() for member in members)
            or {member.name for member in members} != {f'{stem}/{path}' for path in files}):
        raise ValueError(f'Unexpected package contents for {stem}')
    for path in files:
        if path in ('.cargo_vcs_info.json', 'Cargo.lock', 'Cargo.toml'):
            continue
        source = root / ('Cargo.toml' if path == 'Cargo.toml.orig' else path)
        if path == 'README.md' and package['readme'] == '../README.md':
            expected = subprocess.check_output(['git', 'show', f'{original}:README.md'])
        elif path == 'LICENSE' and source.is_symlink():
            expected = subprocess.check_output(['git', 'show', f'{original}:LICENSE'])
        else:
            expected = source.read_bytes()
        with archive.extractfile(f'{stem}/{path}') as stream:
            if stream.read(len(expected) + 1) != expected:
                raise ValueError(f'Published file differs from source: {stem}/{path}')


def check_archive(package, checksum):
    name, version = package['name'], package['version']
    stem = f'{name}-{version}'
    data = fetch(f'https://static.crates.io/crates/{name}/{stem}.crate')
    if not data or hashlib.sha256(data).hexdigest() != checksum:
        raise ValueError(f'Archive checksum mismatch for {stem}')
    root = Path(package['manifest_path']).parent
    with tarfile.open(fileobj=io.BytesIO(data), mode='r:gz') as archive:
        metadata = archive.getmember(f'{stem}/.cargo_vcs_info.json')
        if not metadata.isfile() or metadata.size > 4096:
            raise ValueError(f'Invalid archive metadata for {stem}')
        info = json.load(archive.extractfile(metadata))
        original = release.require(release.COMMIT, info['git']['sha1'], 'published source SHA')
        relative = root.relative_to(Path.cwd()).as_posix()
        if info['git'].get('dirty') or info['path_in_vcs'] != relative:
            raise ValueError(f'Unexpected package source for {stem}')
        subprocess.run(['git', 'merge-base', '--is-ancestor', original, 'HEAD'], check=True)
        require_unchanged(original, relative, stem)
        check_contents(archive, package, original)


def available(package):
    name, version = package['name'], package['version']
    time.sleep(1)
    data = fetch(API + name)
    if data is None:
        raise ValueError(f'{name} needs manual bootstrap and a trusted publisher')
    record = json.loads(data)
    if record['crate']['id'] != name or not record['versions']:
        raise ValueError(f'Unexpected registry response for {name}')
    checksum = indexed(name, version)
    for row in record['versions']:
        if row['num'] != version:
            continue
        if row['yanked'] is not False or row['crate'] != name:
            raise ValueError(f'Invalid or yanked version of {name}')
        if not checksum:
            return 'pending'
        if row['checksum'] != checksum:
            raise ValueError(f'Index checksum mismatch for {name}')
        check_archive(package, checksum)
        return 'ready'
    return 'pending' if checksum else 'missing'


def wait_for_index(package):
    for delay in (10, 20, 30, 60, 60):
        time.sleep(delay)
        try:
            if available(package) == 'ready':
                return
        except release.TransientAPIError as error:
            print(f'{error}; continuing index poll', flush=True)
    raise ValueError(f'{package["name"]} unconfirmed. Inspect the registry before resuming. Do not re-upload.')


def upload(name, authorization):
    environment = os.environ.copy()
    environment.pop('GH_TOKEN', None)
    environment['CARGO_REGISTRY_TOKEN'] = authorization
    return subprocess.run(['cargo', 'publish', '--locked', '--no-verify', '-p', name], env=environment,
                          stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)


def publish(package, tag, commit, deadline, authorization):
    name = package['name']
    for attempt in range(2):
        state = available(package)
        if state == 'ready':
            return
        if state == 'pending':
            wait_for_index(package)
            return
        check_source(tag, commit)
        check_watcher()
        if time.monotonic() >= deadline:
            raise ValueError('Publication window expired. Resume with fresh authentication.')
        print(f'Publishing {name} {package["version"]}', flush=True)
        result = upload(name, authorization)
        output = result.stdout
        print(output, flush=True)
        uploaded = f'Uploaded {name} v{package["version"]} to registry' in output
        if result.returncode == 0 or (uploaded and re.search(r'timed? out|timeout', output, re.I)):
            wait_for_index(package)
            return
        retry = RATE_LIMIT.search(output)
        rejected = f'failed to publish {name} v{package["version"]} to registry at https://crates.io' in output
        if uploaded or attempt or 'status 429' not in output or not retry or not rejected:
            raise ValueError(f'Publication stopped at {name}. Check registry state before resuming.')
        delay = max(0, parsedate_to_datetime(retry[1]).timestamp() - time.time()) + 5
        if delay > 620 or time.monotonic() + delay >= deadline:
            raise ValueError(f'Resume after {retry[1]} with fresh authentication')
        print(f'Rate limited until {retry[1]}. Rechecking before retry.', flush=True)
        time.sleep(delay)


def require_receipt(parent, child, *, checks=1):
    if not re.fullmatch(r'[1-9][0-9]*/[1-9][0-9]*', parent) or not re.fullmatch(r'[1-9][0-9]*', child):
        raise ValueError('Publication requires a distribution run ID and attempt')
    run_id, attempt = parent.split('/')
    endpoint = f'repos/{release.REPO}/actions/runs/{run_id}'
    name = f'crates-io-receipt-{attempt}-{child}'
    for check in range(checks):
        if check:
            time.sleep(5)
        run = release.github_json(endpoint)
        if (run['path'] != '.github/workflows/lucash-distribute.yml' or run['head_branch'] != 'main'
                or run['event'] != 'workflow_dispatch' or run['status'] != 'in_progress'
                or run['conclusion'] is not None or run['run_attempt'] != int(attempt)):
            raise ValueError('Expected an active distribution attempt on main')
        records = release.github_json(f'{endpoint}/artifacts?name={name}')['artifacts']
        if not any(item['name'] == name and item['expired'] is False for item in records):
            continue
        jobs = release.github_json(f'{endpoint}/attempts/{attempt}/jobs?per_page=100')['jobs']
        matches = [job for job in jobs if job['name'] == 'Distribute crates.io packages']
        if not matches:
            continue
        job, = matches
        if job['status'] != 'in_progress' or job['conclusion'] is not None:
            raise ValueError('Distribution job is no longer running')
        steps = [step for step in job['steps'] if step['name'] == 'Await publication and installation checks']
        if not steps:
            continue
        watch, = steps
        if watch['conclusion'] is not None or watch['status'] not in ('queued', 'pending', 'in_progress'):
            raise ValueError('Distribution watch step has ended')
        if watch['status'] == 'in_progress' and watch['started_at'] and watch['completed_at'] is None:
            return
    raise ValueError(f'No receipt and active watcher for run {child}. Publication blocked.')


def check_watcher(*, checks=1):
    if os.environ['GITHUB_RUN_ATTEMPT'] != '1':
        raise ValueError('Resume through the distribution workflow')
    require_receipt(os.environ['PARENT_RUN'], os.environ['GITHUB_RUN_ID'], checks=checks)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('mode', choices=('await-receipt', 'receipt', 'versions', 'checkout', 'package', 'plan', 'publish', 'verify'))
    args = parser.parse_args()
    if args.mode in ('await-receipt', 'receipt'):
        check_watcher(checks=13 if args.mode == 'await-receipt' else 1)
        return
    if args.mode == 'versions':
        check_versions()
        return
    if args.mode == 'checkout':
        checkout_source(os.environ['TAG'], os.environ['SOURCE_SHA'])
        return
    if args.mode == 'package':
        package_workspace()
        return
    for key in ('ACTIONS_ID_TOKEN_REQUEST_TOKEN', 'ACTIONS_ID_TOKEN_REQUEST_URL'):
        os.environ.pop(key, None)
    authorization = os.environ.pop('CARGO_REGISTRY_TOKEN', None)
    tag, commit = os.environ['TAG'], os.environ['SOURCE_SHA']
    deadline = time.monotonic() + 24 * 60
    check_source(tag, commit)
    plan = read_workspace(tag)
    check_optional_dependencies(plan)
    missing = pending_packages(plan)
    if args.mode == 'verify' and missing:
        raise ValueError('Missing versions in the registry')
    if args.mode == 'publish':
        if not authorization:
            raise ValueError('Missing trusted publishing authorization')
        for package in missing:
            publish(package, tag, commit, deadline, authorization)
    check_source(tag, commit)


def pending_packages(plan):
    missing = []
    for package in plan.values():
        state = available(package)
        print(package['name'], package['version'], state, flush=True)
        if state == 'pending':
            wait_for_index(package)
        if state == 'missing':
            missing.append(package)
    return missing


if __name__ == '__main__':
    main()
