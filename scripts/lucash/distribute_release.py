"""Verify a complete Lucash release and dispatch it to fixed distribution projects."""
import argparse
import hashlib
import http.client
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile
import time
import urllib.error
import urllib.request

REPO = 'lucash-org/lucash'
NATIVE_TARGETS = ('aarch64-apple-darwin', 'x86_64-apple-darwin', 'aarch64-unknown-linux-gnu', 'x86_64-unknown-linux-gnu')
ALL_TARGETS = (*NATIVE_TARGETS, 'wasm32-wasip2')
TARGETS = {'homebrew': 'cardmagic/homebrew-tap', 'github-action': 'lucash-org/lucash-audit-action'}
WORKFLOWS = {'homebrew': 'lucash-release.yml', 'github-action': 'lucash-distribute.yml'}
TAG = re.compile(r'v(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\Z')
COMMIT = re.compile(r'[0-9a-f]{40}\Z')
DIGEST = re.compile(r'[0-9a-f]{64}\Z')


def require(pattern, value, description):
    if not isinstance(value, str) or not pattern.fullmatch(value):
        raise ValueError(f'Invalid {description}')
    return value


def validate_manifest(data):
    if not isinstance(data, dict) or set(data) != {'tag', 'source_sha', 'sha256'}:
        raise ValueError('Unexpected release manifest schema')
    require(TAG, data['tag'], 'stable version tag')
    require(COMMIT, data['source_sha'], 'source commit')
    hashes = data['sha256']
    if not isinstance(hashes, dict) or set(hashes) != set(NATIVE_TARGETS):
        raise ValueError('Missing or unexpected native release targets')
    for value in hashes.values():
        require(DIGEST, value, 'asset SHA-256')
    return data


def github_json(endpoint):
    return json.loads(subprocess.check_output(['gh', 'api', endpoint], text=True, timeout=60))


def tag_commit(tag, api=github_json):
    require(TAG, tag, 'stable version tag')
    obj = api(f'repos/{REPO}/git/ref/tags/{tag}')['object']
    for _ in range(8):
        sha = require(COMMIT, obj['sha'], 'Git object SHA')
        if obj['type'] == 'commit':
            return sha
        if obj['type'] != 'tag':
            break
        obj = api(f'repos/{REPO}/git/tags/{sha}')['object']
    raise ValueError('Release tag does not resolve to a commit')


def require_latest(tag, record):
    if record.get('tag_name') != tag or record.get('draft') is not False or record.get('prerelease') is not False:
        raise ValueError('Requested release is not the current published stable release')


def check_hashes(filename, computed, sidecar, metadata):
    require(DIGEST, computed, 'archive SHA-256')
    fields = sidecar.strip().split()
    if len(fields) != 2 or fields[0] != computed or fields[1].lstrip('*') != filename:
        raise ValueError(f'Archive checksum sidecar mismatch: {filename}')
    if metadata != f'sha256:{computed}':
        raise ValueError(f'GitHub asset digest mismatch: {filename}')
    return computed


def verify_archive(tag, commit, target, assets, directory):
    stem = f'lucash-{target}'
    names = [f'{stem}.{suffix}' for suffix in ('tar.gz', 'sha256', 'sigstore.json')]
    if not all(name in assets for name in names):
        raise ValueError(f'Missing release asset for {target}')
    subprocess.run(['gh', 'release', 'download', tag, '-R', REPO, '-D', str(directory),
                    *[argument for name in names for argument in ('-p', name)]], check=True, timeout=180)
    archive, sidecar, bundle = [directory / name for name in names]
    with archive.open('rb') as stream:
        computed = hashlib.file_digest(stream, 'sha256').hexdigest()
    digest = check_hashes(archive.name, computed, sidecar.read_text(encoding='ascii'), assets[archive.name]['digest'])
    subprocess.run(['gh', 'attestation', 'verify', str(archive), '--bundle', str(bundle), '--repo', REPO,
                    '--signer-workflow', f'{REPO}/.github/workflows/lucash-release.yml',
                    '--source-ref', f'refs/tags/{tag}', '--source-digest', commit,
                    '--deny-self-hosted-runners'], check=True, timeout=120)
    return digest


def verify_release(tag):
    require(TAG, tag, 'stable version tag')
    endpoint = f'repos/{REPO}/releases/latest'
    record = github_json(endpoint)
    require_latest(tag, record)
    commit = tag_commit(tag, github_json)
    assets = {asset['name']: asset for asset in record['assets']}
    with tempfile.TemporaryDirectory(prefix='lucash-distribution-') as tmp:
        hashes = {target: verify_archive(tag, commit, target, assets, Path(tmp)) for target in ALL_TARGETS}
    require_latest(tag, github_json(endpoint))
    if tag_commit(tag, github_json) != commit:
        raise ValueError('Release tag moved during validation')
    return validate_manifest({'tag': tag, 'source_sha': commit, 'sha256': {target: hashes[target] for target in NATIVE_TARGETS}})


def dispatch_request(channel, manifest, token):
    validate_manifest(manifest)
    token = token.strip()
    if not token or any(char.isspace() for char in token):
        raise ValueError(f'Missing or invalid scoped dispatch credential for {channel}')
    headers = {'Content-Type': 'application/json', 'Accept': 'application/json', 'User-Agent': 'lucash-release-distribution'}
    if channel in TARGETS:
        url = f'https://api.github.com/repos/{TARGETS[channel]}/actions/workflows/{WORKFLOWS[channel]}/dispatches'
        headers['Authorization'] = f'Bearer {token}'
        headers['X-GitHub-Api-Version'] = '2026-03-10'
        body = {'ref': 'main', 'inputs': {'manifest': json.dumps(manifest, separators=(',', ':'))}}
    elif channel == 'gitlab':
        url = 'https://gitlab.com/api/v4/projects/90938171/trigger/pipeline'
        body = {'token': token, 'ref': 'main', 'inputs': {
            'LUCASH_RELEASE_TAG': manifest['tag'], 'LUCASH_SOURCE_SHA': manifest['source_sha'],
            'LUCASH_LINUX_AMD64_SHA256': manifest['sha256']['x86_64-unknown-linux-gnu'],
            'LUCASH_LINUX_ARM64_SHA256': manifest['sha256']['aarch64-unknown-linux-gnu'],
        }}
    else:
        raise ValueError('Unknown distribution channel')
    return url, headers, json.dumps(body, separators=(',', ':')).encode()


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


class TransientAPIError(ValueError):
    pass


def read_api(request, channel, timeout=30):
    try:
        with urllib.request.build_opener(NoRedirect).open(request, timeout=timeout) as response:
            if response.status not in (200, 201):
                raise ValueError(f'{channel} returned no verifiable run ID or status ({response.status})')
            return json.loads(response.read())
    except urllib.error.HTTPError as error:
        cls = TransientAPIError if error.code == 429 or 500 <= error.code <= 599 else ValueError
        raise cls(f'{channel} API failed with HTTP {error.code}') from None
    except (urllib.error.URLError, TimeoutError, http.client.HTTPException, ConnectionError, json.JSONDecodeError):
        raise TransientAPIError(f'{channel} API temporarily unavailable') from None


def dispatch(channel, manifest, token):
    url, headers, body = dispatch_request(channel, manifest, token)
    response = read_api(urllib.request.Request(url, data=body, headers=headers, method='POST'), channel)
    run_id = response.get('id' if channel == 'gitlab' else 'workflow_run_id')
    if type(run_id) is not int or run_id <= 0:
        raise ValueError(f'{channel} did not return a valid run ID')
    if channel == 'gitlab':
        endpoint = f'https://gitlab.com/api/v4/projects/90938171/pipelines/{run_id}'
        receipt = f'https://gitlab.com/lucash-org/lucash-ci/-/pipelines/{run_id}'
        headers = {'User-Agent': 'lucash-release-distribution'}
    else:
        endpoint = f'https://api.github.com/repos/{TARGETS[channel]}/actions/runs/{run_id}'
        receipt = f'https://github.com/{TARGETS[channel]}/actions/runs/{run_id}'
    print(f'{channel} accepted release dispatch: {receipt}', flush=True)
    return endpoint, headers, receipt


def wait_seconds(channel):
    return {'github-action': 9900, 'homebrew': 5400}.get(channel, 2100)


def wait_for_run(channel, endpoint, headers, seconds=2100, receipt=None):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        try:
            record = read_api(urllib.request.Request(endpoint, headers=headers), channel)
        except TransientAPIError as error:
            print(f"{error}; retrying status GET", flush=True)
            time.sleep(30)
            continue
        status = record.get('status')
        if channel == 'gitlab':
            if status == 'success':
                return
            if status in ('failed', 'canceled', 'skipped', 'manual'):
                raise ValueError(f'{channel} downstream pipeline ended with {status}')
        elif status == 'completed':
            if record.get('conclusion') == 'success':
                return
            raise ValueError(f'{channel} downstream workflow ended with {record.get("conclusion")}')
        time.sleep(30)
    raise ValueError(f'{channel} downstream run not confirmed after waiting {seconds}s: {receipt or endpoint}')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest='command', required=True)
    verifier = sub.add_parser('verify')
    verifier.add_argument('--tag', required=True)
    verifier.add_argument('--output', type=Path, required=True)
    sender = sub.add_parser('dispatch')
    sender.add_argument('--channel', choices=(*TARGETS, 'gitlab'), required=True)
    args = parser.parse_args()
    try:
        if args.command == 'verify':
            manifest = verify_release(args.tag)
            args.output.write_text(json.dumps(manifest, separators=(',', ':')) + '\n', encoding='utf-8')
            print(f'Verified all five release archives and attestations for {args.tag}')
        else:
            manifest = validate_manifest(json.loads(os.environ['RELEASE_MANIFEST']))
            require_latest(manifest['tag'], github_json(f'repos/{REPO}/releases/latest'))
            if tag_commit(manifest['tag'], github_json) != manifest['source_sha']:
                raise ValueError('Release tag changed before dispatch')
            endpoint, headers, receipt = dispatch(args.channel, manifest, os.environ.get('DISPATCH_TOKEN', ''))
            wait_for_run(args.channel, endpoint, headers, seconds=wait_seconds(args.channel), receipt=receipt)
            print(f'{args.channel} downstream workflow completed successfully: {receipt}')
    except (ValueError, KeyError, OSError, subprocess.SubprocessError) as error:
        parser.exit(1, f'Distribution failed: {error}\n')


if __name__ == '__main__':
    main()
