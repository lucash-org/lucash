# Lucash distribution CD

The release workflow builds and attests the five release archives. Only when
it marks a stable release as latest does it start the distribution workflow.
Distribution checks all five archive SHA-256 digests against their sidecars
and GitHub release metadata, verifies the signed provenance of each archive
against the exact source tag and commit and the hosted release workflow, then
checks that the tag and latest release have not changed during verification.

The workflow dispatches three independent downstream jobs and waits for each
exact run to succeed. A successful dispatch request alone is not a successful
release. Each destination verifies the manifest and runs its own tests before
updating the package, action or catalog. No downstream credentials are needed
in the verification job, and the three dispatch credentials are isolated.

## One-time setup (maintainer)

1. Protect `main` and version tags `v*` in this source repository; only the
   authorized release maintainer or scoped release automation should create
   version tags. Protect version tags against update and deletion. Do not enable
   broad administrator bypasses. The release stage refuses unprotected refs.
2. Install the reviewed downstream workflows on their own default branches:
   - `cardmagic/homebrew-tap`: `.github/workflows/lucash-release.yml`.
   - `lucash-org/lucash-audit-action`: `.github/workflows/lucash-distribute.yml`.
   - `lucash-org/lucash-ci` on GitLab.com: protected main pipeline with typed
     release inputs and its tested catalog release workflow.
3. Create the `lucash-distributions` environment in this repository with deployment branches restricted to protected `main` (no manual approval if fully automatic CD is desired). Add three **environment secrets** there,
   not in the source code, public logs or pull requests:

   | Secret | Scope |
   | --- | --- |
   | `LUCASH_HOMEBREW_DISPATCH_TOKEN` | Fine-grained GitHub personal access token for `cardmagic/homebrew-tap` only, Actions write (not Contents write). |
   | `LUCASH_ACTION_DISPATCH_TOKEN` | Fine-grained GitHub personal access token for `lucash-org/lucash-audit-action` only, Actions write (not Contents write). |
   | `LUCASH_GITLAB_TRIGGER_TOKEN` | Project pipeline trigger token for public GitLab.com project `lucash-org/lucash-ci` only. |

   No credential is needed to publish from untrusted PRs; PRs only run the
   dispatcher unit tests. Rotate scoped tokens before expiry; a GitHub App installation token is not a durable stored secret because it expires after one hour. A future App-based setup must mint a fresh repository-scoped installation token in each release job. Destination
   workflows use their own narrowly scoped job tokens for tested updates.
   The GitLab project must use protected main/version tags and reject arbitrary pipeline variable overrides (`no_one_allowed`); the trigger passes typed inputs instead. Keep CI job-token repository pushes disabled. In the destination, configure a dedicated project-only write deploy key, allowed explicitly on the protected default branch/version tags, with its private key scoped to the protected `lucash-release-publisher` environment. Verify and test jobs never have that key. The GitLab receiver documents the exact variable/setup and must be tested in a disposable project before enabling live publication.
4. The GitHub action image release uses the action repository's own protected
   tag and package-only publishing permissions. Before its first public use,
   set the **specific** GHCR package's visibility to public and verify that the
   immutable manifest digest can be pulled anonymously on both architectures.
   GitHub's documented API creates ordinary repository releases; if a new
   action release needs the Marketplace publication checkbox, use the release
   UI and verify the actual listing. The dispatcher does not claim to have
   published a Marketplace listing solely from a successful API release.

Do not enable production dispatch until all downstream code, protected-ref
settings and credentials are ready. A missing credential or failed downstream
run is a visible distribution failure, not a successful release. Existing
binary releases and the website rebuild are unaffected by a distribution retry.

## Verify or retry an existing release

Run this from a trusted local shell after the workflow is on protected main:

```sh
gh workflow run lucash-distribute.yml -R lucash-org/lucash --ref main -f tag=vX.Y.Z -f verify_only=true
```

This downloads/verifies the exact latest stable release without contacting any
of the downstream write endpoints. To retry publication after resolving the
failure, change `verify_only` to `false` (optionally `-f channel=homebrew`, `github-action`, or `gitlab` to retry only a failed channel). The destination workflows are
idempotent and must never overwrite a previously published version or roll a
package back to an older release. The source job logs the exact downstream run
URLs. The GitHub action receiver can require longer to build and test both architectures, and its verification window is bounded accordingly. If a window expires, inspect the exact downstream run before retrying; accepted is not published. Do not rerun the binary upload workflow just to retry distribution.

A prerelease, older release, missing asset, wrong checksum, moved tag, or
unverifiable provenance is rejected. A manually rebuilt archive whose
attestation does not identify the exact release tag and commit also fails
closed; do not waive that check to automate a recovered release. Use the existing manually reviewed formula update and destination release procedures for that exceptional recovery.
