"""Local registry simulations for release planning and recovery."""
import hashlib
import io
import json
from pathlib import Path
import subprocess
import sys
import tarfile
import unittest
from unittest.mock import call, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import publish_crates as crates

TAG = 'v0.11.0'
SHA = 'a' * 40
PACKAGE = {'name': 'lsc', 'version': '0.11.0', 'manifest_path': str(Path.cwd() / 'lucash/lsc/Cargo.toml')}
CHECKSUM = 'b' * 64
LIMIT = 'error: failed to publish lsc v0.11.0 to registry at https://crates.io (status 429 Too Many Requests): Please try again after Thu, 01 Jan 1970 00:01:00 GMT'
UPLOADED = 'Uploaded lsc v0.11.0 to registry `crates-io`'


def result(output, status=101):
    return subprocess.CompletedProcess([], status, stdout=output)


class Planning(unittest.TestCase):
    def test_workspace_order_and_lock(self):
        import tomllib
        tag = 'v' + tomllib.loads(Path('lucash/lsc/Cargo.toml').read_text())['package']['version']
        self.assertEqual(tuple(crates.read_workspace(tag)), crates.ORDER)

    def test_wrong_release_or_dependency_fails(self):
        packages = [{'name': name, 'version': '0.11.0', 'dependencies': [], 'publish': None} for name in crates.ORDER]
        data = {'packages': packages}
        with self.assertRaisesRegex(ValueError, 'does not match'):
            crates.packages(data, 'v0.12.0')
        for name, target, requirement in [('lucash-wasm', 'lsc', '^0.11.0'), ('lucash', 'lsc', '^0.10.0')]:
            item = next(p for p in packages if p['name'] == name)
            item['dependencies'] = [{'name': target, 'path': '/dep', 'kind': None, 'req': requirement}]
            with self.assertRaisesRegex(ValueError, 'dependency order'):
                crates.packages(data, TAG)
            item['dependencies'] = []
        packages.pop()
        with self.assertRaisesRegex(ValueError, 'crate set'):
            crates.packages(data, TAG)

    @patch.object(crates.release, 'github_json', return_value={'tag_name': TAG, 'draft': False, 'prerelease': False})
    @patch.object(crates.release, 'tag_commit', return_value='f' * 40)
    @patch.object(subprocess, 'check_output')
    def test_checkout_and_remote_gates(self, output, resolve, api):
        for values, message in [(['b' * 40], 'Wrong checkout'), ([SHA, b'M x'], 'Dirty'), ([SHA, b''], 'moved')]:
            output.side_effect = values
            with self.assertRaisesRegex(ValueError, message):
                crates.check_source(TAG, SHA)
        resolve.assert_called_once_with(TAG)
        with self.assertRaises(ValueError):
            crates.check_source('v0.11.0-beta', SHA)

    @patch.object(subprocess, 'run')
    @patch.object(subprocess, 'check_output')
    def test_checkout_requires_matching_local_tag(self, output, run):
        for tag, commit in [('v0.11.0-beta', SHA), (TAG, 'not-a-sha')]:
            with self.assertRaises(ValueError):
                crates.checkout_source(tag, commit)
        output.assert_not_called()
        output.return_value = 'f' * 40 + '\n'
        with self.assertRaisesRegex(ValueError, 'does not match'):
            crates.checkout_source(TAG, SHA)
        run.assert_not_called()
        output.return_value = SHA + '\n'
        crates.checkout_source(TAG, SHA)
        output.assert_called_with(['git', 'rev-parse', '--verify', f'refs/tags/{TAG}^{{commit}}'], text=True)
        run.assert_called_once_with(['git', 'worktree', 'add', '--detach', 'source', SHA], check=True)

    @patch.object(subprocess, 'run')
    def test_package_workspace_packages_all_ordered_crates(self, run):
        crates.package_workspace()
        expected = ['cargo', 'package', '--locked', *(arg for name in crates.ORDER for arg in ('-p', name))]
        run.assert_called_once_with(expected, check=True)

    @patch.object(crates, 'require_unchanged')
    @patch.object(subprocess, 'check_output')
    @patch.object(crates, 'read_workspace')
    @patch.object(Path, 'read_text', return_value='[package]\nversion = "0.12.0"\n')
    def test_check_versions_guards_bumps_and_regressions(self, read_text, workspace, output, unchanged):
        pkg = {'name': 'lucash-brush-parser', 'version': '0.5.0',
               'manifest_path': str(Path.cwd() / 'brush-parser/Cargo.toml')}
        workspace.return_value = {'lucash-brush-parser': pkg}
        output.side_effect = ['v0.12.0\n']
        crates.check_versions()
        unchanged.assert_not_called()

        output.side_effect = ['v0.13.0\n']
        with self.assertRaisesRegex(ValueError, 'precedes'):
            crates.check_versions()

        output.side_effect = ['v0.11.0\n', '[package]\nversion = "0.6.0"\n']
        with self.assertRaisesRegex(ValueError, 'precedes'):
            crates.check_versions()

        output.side_effect = ['v0.11.0\n', '[package]\nversion = "0.5.0"\n']
        crates.check_versions()
        unchanged.assert_called_once_with('v0.11.0', Path('brush-parser'), 'lucash-brush-parser')

    def test_workflow_permissions_and_source(self):
        workflow = Path('.github/workflows/crates-io-publish.yml').read_text()
        self.assertEqual(workflow.count('id-token: write'), 1)
        self.assertNotIn('ref: ${{ inputs.source_sha }}', workflow)
        self.assertEqual(workflow.count('scripts/lucash/publish_crates.py checkout'), 3)
        self.assertEqual(workflow.count('scripts/lucash/publish_crates.py package'), 1)
        self.assertEqual(workflow.count('fetch-depth: 0'), 3)
        self.assertIn('environment: crates-io', workflow)
        self.assertIn('if: ${{ !inputs.verify_only }}', workflow)
        self.assertIn('refs/heads/main', workflow)
        self.assertIn('test "$PROTECTED" = true', workflow)
        self.assertNotIn('secrets.', workflow)

        parent = Path('.github/workflows/lucash-distribute.yml').read_text()
        self.assertIn('branches: [main]', parent)
        self.assertIn("github.event_name == 'pull_request' || github.event_name == 'push'", parent)
        self.assertNotIn("github.event_name != 'pull_request'", parent)
        self.assertIn('if [ "$status" = waiting ]; then', parent)


class Receipt(unittest.TestCase):
    def setUp(self):
        self.api = self.enterContext(patch.object(crates.release, 'github_json'))
        self.sleep = self.enterContext(patch.object(crates.time, 'sleep'))
        self.run = {'path': '.github/workflows/lucash-distribute.yml', 'head_branch': 'main',
                    'event': 'workflow_dispatch', 'status': 'in_progress', 'conclusion': None, 'run_attempt': 2}
        self.receipt = {'artifacts': [{'name': 'crates-io-receipt-2-42', 'expired': False}]}
        self.watch = {'name': 'Await publication and installation checks', 'status': 'in_progress',
                      'conclusion': None, 'started_at': '2026-01-01T00:00:00Z', 'completed_at': None}
        self.job = {'name': 'Distribute crates.io packages', 'status': 'in_progress', 'conclusion': None}

    def jobs(self, *steps):
        return {'jobs': [self.job | {'steps': steps}]}

    def test_child_rerun_cannot_reuse_receipt(self):
        with patch.object(crates.os, 'environ', {'GITHUB_RUN_ATTEMPT': '2'}):
            with self.assertRaisesRegex(ValueError, 'Resume'):
                crates.check_watcher()
        self.api.assert_not_called()

    def test_watcher_labels_are_in_sync(self):
        parent = Path('.github/workflows/lucash-distribute.yml').read_text()
        self.assertIn('name: ' + self.job['name'], parent)
        self.assertIn('name: ' + self.watch['name'], parent)
        self.assertIn('crates-io-receipt-${{ github.run_attempt }}-${{ steps.dispatch.outputs.run_id }}', parent)
        self.assertIn('$GITHUB_RUN_ID/$GITHUB_RUN_ATTEMPT', parent)

    def test_receipt_can_precede_watch_start(self):
        queued = self.watch | {'status': 'queued', 'started_at': None}
        self.api.side_effect = [self.run, {'artifacts': []}, self.run, self.receipt, self.jobs(),
                                self.run, self.receipt, self.jobs(queued),
                                self.run, self.receipt, self.jobs(self.watch)]
        crates.require_receipt('123/2', '42', checks=4)
        self.assertEqual(self.sleep.call_count, 3)
        self.assertTrue(self.api.call_args.args[0].endswith('/runs/123/attempts/2/jobs?per_page=100'))

    def test_missing_wrong_attempt_or_expired_receipt(self):
        for artifacts in [[], [{'name': 'crates-io-receipt-2-43', 'expired': False}],
                          [{'name': 'crates-io-receipt-1-42', 'expired': False}],
                          [{'name': 'crates-io-receipt-2-42', 'expired': True}]]:
            self.api.side_effect = [self.run, {'artifacts': artifacts}]
            with self.assertRaisesRegex(ValueError, 'blocked'):
                crates.require_receipt('123/2', '42')

    def test_cleanup_after_watch_failure_is_not_a_live_watch(self):
        cleanup = self.watch | {'name': 'Post upload'}
        for change in [{'status': 'completed', 'conclusion': 'failure'}, {'conclusion': 'cancelled'},
                       {'completed_at': '2026-01-01T00:01:00Z'}, {'started_at': None}, {'status': 'queued'}]:
            self.api.side_effect = [self.run, self.receipt, self.jobs(self.watch | change, cleanup)]
            with self.assertRaises(ValueError):
                crates.require_receipt('123/2', '42')
        self.sleep.assert_not_called()

    def test_watch_never_starts(self):
        self.api.side_effect = [self.run, self.receipt, self.jobs()] * 3
        with self.assertRaisesRegex(ValueError, 'blocked'):
            crates.require_receipt('123/2', '42', checks=3)
        self.assertEqual(self.sleep.call_count, 2)

    def test_api_errors_stop_even_during_startup(self):
        for prefix in [[], [self.run], [self.run, self.receipt]]:
            self.api.side_effect = [*prefix, subprocess.CalledProcessError(1, 'gh')]
            with self.assertRaises(subprocess.CalledProcessError):
                crates.require_receipt('123/2', '42', checks=13)
        self.sleep.assert_not_called()

    def test_missing_id_wrong_attempt_workflow_or_completed_parent(self):
        for parent in ('', '123', '123/0'):
            with self.assertRaises(ValueError):
                crates.require_receipt(parent, '42')
        self.api.assert_not_called()
        for change in [{'path': 'other.yml'}, {'status': 'completed'}, {'head_branch': 'feature'}, {'run_attempt': 3}]:
            self.api.return_value = self.run | change
            with self.assertRaisesRegex(ValueError, 'active distribution'):
                crates.require_receipt('123/2', '42')


class Registry(unittest.TestCase):
    def setUp(self):
        self.enterContext(patch.object(crates.time, 'sleep'))
        self.fetch = self.enterContext(patch.object(crates, 'fetch'))
        self.row = {'crate': 'lsc', 'num': '0.11.0', 'checksum': CHECKSUM, 'yanked': False}
        self.index = {'name': 'lsc', 'vers': '0.11.0', 'cksum': CHECKSUM, 'yanked': False}

    def state(self):
        self.fetch.side_effect = [json.dumps({'crate': {'id': 'lsc'}, 'versions': [self.row]}), json.dumps(self.index)]
        return crates.available(PACKAGE)

    @patch.object(subprocess, 'check_output', return_value='Cargo.toml.orig')
    def test_archive_bytes_must_match_checkout(self, files):
        def check(data):
            stream = io.BytesIO()
            with tarfile.open(fileobj=stream, mode='w') as archive:
                info = tarfile.TarInfo('lsc-0.11.0/Cargo.toml.orig')
                info.size = len(data)
                archive.addfile(info, io.BytesIO(data))
            stream.seek(0)
            with tarfile.open(fileobj=stream) as archive:
                crates.check_contents(archive, PACKAGE, SHA)

        check(Path(PACKAGE['manifest_path']).read_bytes())
        with self.assertRaisesRegex(ValueError, 'differs'):
            check(b'unexpected content')
        files.return_value += '\nsrc/lib.rs'
        with self.assertRaisesRegex(ValueError, 'Unexpected package'):
            check(b'')

    def test_bootstrap_required(self):
        self.fetch.return_value = None
        with self.assertRaisesRegex(ValueError, 'bootstrap'):
            crates.available(PACKAGE)

    @patch.object(crates, 'check_archive')
    def test_partial_visibility_is_never_missing(self, archive):
        self.assertEqual(self.state(), 'ready')
        archive.assert_called_once_with(PACKAGE, CHECKSUM)
        self.assertEqual(self.fetch.call_args.args[0], 'https://index.crates.io/3/l/lsc')
        self.index['vers'] = '0.10.0'
        self.assertEqual(self.state(), 'pending')
        self.row['num'] = '0.10.0'
        self.assertEqual(self.state(), 'missing')
        self.index['vers'] = '0.11.0'
        self.assertEqual(self.state(), 'pending')

    def test_yanked_or_conflicting_versions_fail(self):
        self.row['yanked'] = True
        with self.assertRaisesRegex(ValueError, 'yanked'):
            self.state()
        self.row.update(yanked=False, checksum='c' * 64)
        with self.assertRaisesRegex(ValueError, 'checksum'):
            self.state()
        self.index['yanked'] = True
        with self.assertRaisesRegex(ValueError, 'yanked'):
            self.state()

    @patch.object(subprocess, 'run')
    @patch.object(subprocess, 'check_output')
    def test_check_archive_success_and_symlinked_license(self, output, run):
        cargo_toml = Path(PACKAGE['manifest_path']).read_bytes()
        vcs = json.dumps({'git': {'sha1': SHA}, 'path_in_vcs': 'lucash/lsc'}).encode()
        license_bytes = b'original license text\n'
        stream = io.BytesIO()
        with tarfile.open(fileobj=stream, mode='w:gz') as archive:
            for name, data in [('lsc-0.11.0/.cargo_vcs_info.json', vcs),
                               ('lsc-0.11.0/Cargo.toml.orig', cargo_toml),
                               ('lsc-0.11.0/LICENSE', license_bytes)]:
                info = tarfile.TarInfo(name)
                info.size = len(data)
                archive.addfile(info, io.BytesIO(data))
        payload = stream.getvalue()
        self.fetch.return_value = payload
        output.side_effect = [b'', '.cargo_vcs_info.json\nCargo.toml.orig\nLICENSE\n', license_bytes]
        crates.check_archive(PACKAGE, hashlib.sha256(payload).hexdigest())
        self.assertEqual(output.call_args_list[-1], call(['git', 'show', f'{SHA}:LICENSE']))

    @patch.object(subprocess, 'run')
    @patch.object(subprocess, 'check_output', return_value=b'lucash/lsc/src/lib.rs')
    def test_existing_version_changed(self, output, run):
        stream = io.BytesIO()
        with tarfile.open(fileobj=stream, mode='w:gz') as archive:
            data = json.dumps({'git': {'sha1': SHA}, 'path_in_vcs': 'lucash/lsc'}).encode()
            info = tarfile.TarInfo('lsc-0.11.0/.cargo_vcs_info.json')
            info.size = len(data)
            archive.addfile(info, io.BytesIO(data))
        self.fetch.return_value = stream.getvalue()
        with self.assertRaisesRegex(ValueError, 'Bump'):
            crates.check_archive(PACKAGE, hashlib.sha256(stream.getvalue()).hexdigest())


class Recovery(unittest.TestCase):
    def setUp(self):
        self.sleep = self.enterContext(patch.object(crates.time, 'sleep'))
        self.enterContext(patch.object(crates.time, 'time', return_value=0))
        self.enterContext(patch.object(crates.time, 'monotonic', return_value=0))
        self.source = self.enterContext(patch.object(crates, 'check_source'))
        self.available = self.enterContext(patch.object(crates, 'available'))
        self.watcher = self.enterContext(patch.object(crates, 'check_watcher'))
        self.upload = self.enterContext(patch.object(crates, 'upload'))

    def test_resume_skips_existing(self):
        self.available.return_value = 'ready'
        crates.publish(PACKAGE, TAG, SHA, 600, None)
        self.upload.assert_not_called()

    def test_timeout_after_upload_only_polls(self):
        self.available.side_effect = ['missing', 'missing', 'pending', 'ready']
        self.upload.return_value = result(UPLOADED + ' timed out waiting for index')
        crates.publish(PACKAGE, TAG, SHA, 600, None)
        self.upload.assert_called_once_with('lsc', None)
        self.assertEqual(self.sleep.call_args_list, [call(10), call(20), call(30)])

    def test_unconfirmed_success_stops(self):
        self.available.return_value = 'missing'
        self.upload.return_value = result(UPLOADED, 0)
        with self.assertRaisesRegex(ValueError, 'unconfirmed'):
            crates.publish(PACKAGE, TAG, SHA, 600, None)
        self.upload.assert_called_once()

    def test_retry_rechecks_registry_and_release(self):
        self.available.side_effect = ['missing', 'missing', 'ready']
        self.upload.side_effect = [result(LIMIT), result(UPLOADED, 0)]
        crates.publish(PACKAGE, TAG, SHA, 600, None)
        self.assertEqual(self.source.call_count, 2)
        self.assertEqual(self.sleep.call_args_list, [call(65), call(10)])

    def test_no_second_upload_if_visible_after_limit(self):
        self.available.side_effect = ['missing', 'ready']
        self.upload.return_value = result(LIMIT)
        crates.publish(PACKAGE, TAG, SHA, 600, None)
        self.upload.assert_called_once()

    def test_no_retry_for_ambiguous_or_late_errors(self):
        self.available.return_value = 'missing'
        for message in ('authentication failed', 'timeout', LIMIT, UPLOADED + LIMIT, 'status 429'):
            self.upload.reset_mock()
            self.upload.return_value = result(message)
            with self.assertRaises(ValueError):
                crates.publish(PACKAGE, TAG, SHA, 30, None)
            self.upload.assert_called_once()
        self.sleep.assert_not_called()

    def test_repeated_limit_stops(self):
        self.available.return_value = 'missing'
        self.upload.return_value = result(LIMIT)
        with self.assertRaises(ValueError):
            crates.publish(PACKAGE, TAG, SHA, 600, None)
        self.assertEqual(self.upload.call_count, 2)

    def test_watcher_lost_during_rate_limit_blocks_retry(self):
        self.available.return_value = 'missing'
        self.upload.return_value = result(LIMIT)
        self.watcher.side_effect = [None, ValueError('watch ended')]
        with self.assertRaisesRegex(ValueError, 'watch ended'):
            crates.publish(PACKAGE, TAG, SHA, 600, None)
        self.upload.assert_called_once()

    def test_wait_for_index_retries_transient_errors_only(self):
        self.available.side_effect = [crates.release.TransientAPIError('HTTP 503'), 'pending', 'ready']
        crates.wait_for_index(PACKAGE)
        self.assertEqual(self.sleep.call_args_list, [call(10), call(20), call(30)])
        self.sleep.reset_mock()
        self.available.side_effect = [ValueError('Index checksum mismatch for lsc')]
        with self.assertRaisesRegex(ValueError, 'checksum'):
            crates.wait_for_index(PACKAGE)
        self.assertEqual(self.sleep.call_args_list, [call(10)])


class UploadEnvironment(unittest.TestCase):
    @patch.object(subprocess, 'run')
    def test_upload_strips_gh_token_and_skips_verify(self, run):
        with patch.object(crates.os, 'environ', {'PATH': '/usr/bin', 'GH_TOKEN': 'secret-gh'}):
            crates.upload('lsc', 'crates-token')
        run.assert_called_once()
        self.assertEqual(run.call_args.args[0], ['cargo', 'publish', '--locked', '--no-verify', '-p', 'lsc'])
        env = run.call_args.kwargs['env']
        self.assertNotIn('GH_TOKEN', env)
        self.assertEqual(env['CARGO_REGISTRY_TOKEN'], 'crates-token')

    def test_fetch_classifies_transient_and_not_found_errors(self):
        import urllib.error
        with patch.object(crates.urllib.request, 'build_opener') as build:
            opener = build.return_value
            opener.open.side_effect = urllib.error.HTTPError('https://x', 404, 'Not Found', {}, None)
            self.assertIsNone(crates.fetch('https://x'))
            for code in (429, 500, 503):
                opener.open.side_effect = urllib.error.HTTPError('https://x', code, 'Err', {}, None)
                with self.assertRaises(crates.release.TransientAPIError):
                    crates.fetch('https://x')
            opener.open.side_effect = urllib.error.URLError('dns')
            with self.assertRaises(crates.release.TransientAPIError):
                crates.fetch('https://x')
            opener.open.side_effect = urllib.error.HTTPError('https://x', 403, 'Forbidden', {}, None)
            with self.assertRaises(urllib.error.HTTPError):
                crates.fetch('https://x')
