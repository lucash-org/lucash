import importlib.util
import json
from pathlib import Path
import unittest
from unittest.mock import Mock, patch

SCRIPT = Path(__file__).resolve().parents[1] / 'distribute_release.py'
spec = importlib.util.spec_from_file_location('distribute_release', SCRIPT)
release = importlib.util.module_from_spec(spec)
spec.loader.exec_module(release)

TAG = 'v0.11.0'
SHA = 'a' * 40
HASH = 'b' * 64
MANIFEST = {'tag': TAG, 'source_sha': SHA, 'sha256': {target: HASH for target in release.NATIVE_TARGETS}}


class ReleaseTests(unittest.TestCase):
    def test_manifest_requires_exact_stable_release_and_all_architectures(self):
        self.assertEqual(release.validate_manifest(MANIFEST), MANIFEST)
        for data in ({**MANIFEST, 'tag': 'v0.11.0-pre'}, {**MANIFEST, 'source_sha': 'main'},
                     {**MANIFEST, 'sha256': {}}, {**MANIFEST, 'sha256': dict(MANIFEST['sha256'], evil=HASH)},
                     {**MANIFEST, 'sha256': {target: 'nonsense' for target in release.NATIVE_TARGETS}}):
            with self.assertRaises(ValueError):
                release.validate_manifest(data)

    def test_github_dispatch_payload_is_fixed(self):
        url, headers, body = release.dispatch_request('homebrew', MANIFEST, 'test-secret')
        self.assertEqual(url, 'https://api.github.com/repos/cardmagic/homebrew-tap/actions/workflows/lucash-release.yml/dispatches')
        self.assertEqual(headers['Authorization'], 'Bearer test-secret')
        self.assertEqual(json.loads(body)['ref'], 'main')
        self.assertEqual(json.loads(json.loads(body)['inputs']['manifest']), MANIFEST)
        self.assertEqual(release.dispatch_request('github-action', MANIFEST, 'test-secret')[0],
                         'https://api.github.com/repos/lucash-org/lucash-audit-action/actions/workflows/lucash-distribute.yml/dispatches')

    def test_gitlab_uses_typed_inputs_without_pipeline_variables(self):
        url, headers, body = release.dispatch_request('gitlab', MANIFEST, 'test-secret')
        self.assertEqual(url, 'https://gitlab.com/api/v4/projects/90938171/trigger/pipeline')
        self.assertNotIn('Authorization', headers)
        self.assertEqual(json.loads(body), {'token': 'test-secret', 'ref': 'main', 'inputs': {
            'LUCASH_RELEASE_TAG': TAG, 'LUCASH_SOURCE_SHA': SHA,
            'LUCASH_LINUX_AMD64_SHA256': HASH, 'LUCASH_LINUX_ARM64_SHA256': HASH}})

    @patch.object(release, 'read_api', return_value={'workflow_run_id': 123})
    def test_github_dispatch_uses_exact_run_id(self, api):
        endpoint, headers, receipt = release.dispatch('homebrew', MANIFEST, 'test-secret')
        self.assertEqual(endpoint, 'https://api.github.com/repos/cardmagic/homebrew-tap/actions/runs/123')
        self.assertEqual(receipt, 'https://github.com/cardmagic/homebrew-tap/actions/runs/123')
        self.assertIn('Authorization', headers)

    @patch.object(release, 'read_api', return_value={'id': 456})
    def test_gitlab_dispatch_does_not_reuse_trigger_token_for_polling(self, api):
        endpoint, headers, receipt = release.dispatch('gitlab', MANIFEST, 'test-secret')
        self.assertEqual(endpoint, 'https://gitlab.com/api/v4/projects/90938171/pipelines/456')
        self.assertNotIn('test-secret', str(headers))

    @patch.object(release, 'read_api', return_value={'status': 'completed', 'conclusion': 'failure'})
    def test_downstream_failed_job_fails_upstream(self, api):
        with self.assertRaisesRegex(ValueError, 'failure'):
            release.wait_for_run('homebrew', 'https://example.test', {})

    @patch.object(release, 'read_api', return_value={'status': 'success'})
    def test_gitlab_pipeline_success(self, api):
        release.wait_for_run('gitlab', 'https://example.test', {})

    @patch.object(release.time, 'sleep')
    @patch.object(release, 'read_api')
    def test_poll_retries_transient_get_without_dispatch(self, api, sleep):
        api.side_effect = [release.TransientAPIError('temporarily unavailable'), {'status': 'completed', 'conclusion': 'success'}]
        release.wait_for_run('homebrew', 'https://example.test', {})
        self.assertEqual(api.call_count, 2)
        sleep.assert_called_once()

    def test_channel_wait_windows_match_downstream_runtime(self):
        self.assertEqual(release.wait_seconds('homebrew'), 5400)
        self.assertEqual(release.wait_seconds('github-action'), 9900)
        self.assertEqual(release.wait_seconds('gitlab'), 2100)

    @patch.object(release.time, 'monotonic', side_effect=[0, 2])
    def test_wait_timeout_fails_closed(self, clock):
        receipt = 'https://github.com/cardmagic/homebrew-tap/actions/runs/123'
        with self.assertRaisesRegex(ValueError, r'not confirmed after waiting 1s: https://github.com/cardmagic/homebrew-tap/actions/runs/123'):
            release.wait_for_run('homebrew', 'https://example.test', {}, seconds=1, receipt=receipt)

    def test_token_whitespace_is_rejected_or_trimmed(self):
        url, headers, body = release.dispatch_request('homebrew', MANIFEST, 'token\n')
        self.assertEqual(headers['Authorization'], 'Bearer token')
        with self.assertRaises(ValueError):
            release.dispatch_request('homebrew', MANIFEST, 'invalid\nsecret')

    def test_redirects_are_not_followed(self):
        self.assertIsNone(release.NoRedirect().redirect_request(None, None, 302, None, None, 'https://example.test'))

    def test_unknown_destination_or_missing_secret_rejected(self):
        for channel, token in [('unknown', 'token'), ('gitlab', ''), ('homebrew', '  ')]:
            with self.assertRaises(ValueError):
                release.dispatch_request(channel, MANIFEST, token)

    def test_tag_resolves_annotated_reference_without_using_branch(self):
        api = Mock(side_effect=[{'object': {'sha': 'c' * 40, 'type': 'tag'}},
                                {'object': {'sha': SHA, 'type': 'commit'}}])
        self.assertEqual(release.tag_commit(TAG, api), SHA)
        self.assertIn('git/ref/tags/v0.11.0', api.call_args_list[0].args[0])

    def test_wrong_tag_or_draft_not_dispatched(self):
        for record in ({'tag_name': 'v0.10.0'}, {'tag_name': TAG, 'draft': True},
                       {'tag_name': TAG, 'prerelease': True}):
            with self.assertRaises(ValueError):
                release.require_latest(TAG, record)

    def test_checksum_sidecar_and_asset_metadata_must_both_match(self):
        filename = 'lucash-aarch64-apple-darwin.tar.gz'
        self.assertEqual(release.check_hashes(filename, HASH, f'{HASH}  {filename}\n', 'sha256:' + HASH), HASH)
        for sidecar, digest in [(f'{HASH}  wrong.tar.gz\n', 'sha256:' + HASH),
                                (f'{HASH}  {filename}\n', 'sha256:' + 'c' * 64),
                                ('c' * 64 + '  ' + filename, 'sha256:' + HASH),
                                (f'{HASH}  {filename}\nextra', 'sha256:' + HASH)]:
            with self.assertRaises(ValueError):
                release.check_hashes(filename, HASH, sidecar, digest)

    @patch.object(release, 'verify_archive', return_value=HASH)
    @patch.object(release, 'tag_commit', return_value=SHA)
    @patch.object(release, 'github_json', return_value={'tag_name': TAG, 'draft': False, 'prerelease': False, 'assets': []})
    def test_verify_every_archive_then_emit_only_native_hashes(self, api, tag, verify):
        self.assertEqual(release.verify_release(TAG), MANIFEST)
        self.assertEqual([call.args[2] for call in verify.call_args_list], list(release.ALL_TARGETS))
        self.assertEqual(api.call_count, 2)
        self.assertEqual(tag.call_count, 2)

    @patch.object(release, 'verify_archive', side_effect=[HASH, ValueError('bad attestation')])
    @patch.object(release, 'tag_commit', return_value=SHA)
    @patch.object(release, 'github_json', return_value={'tag_name': TAG, 'draft': False, 'prerelease': False, 'assets': []})
    def test_failure_prevents_manifest(self, api, tag, verify):
        with self.assertRaisesRegex(ValueError, 'bad attestation'):
            release.verify_release(TAG)


if __name__ == '__main__':
    unittest.main()
