# Lucash distribution CD

The release workflow builds and attests the five release archives. Only when
it marks a stable release as latest does it start the distribution workflow.
Distribution checks all five archive SHA-256 digests against their sidecars
and GitHub release metadata, verifies the signed provenance of each archive
against the exact source tag and commit and the hosted release workflow, then
checks that the tag and latest release have not changed during verification.

The workflow dispatches four independent downstream jobs and waits for each
exact run to succeed. A successful dispatch request alone is not a successful
release. Each destination verifies the manifest and runs its own tests before
updating the package, action or catalog. No downstream credentials are needed
in the verification job, and the three external dispatch credentials are isolated. The crates.io channel uses the repository workflow token for dispatch and GitHub OIDC for publication.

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
failure, change `verify_only` to `false` (optionally `-f channel=homebrew`, `github-action`, `gitlab`, or `crates-io` to retry only a failed channel). The destination workflows are
idempotent and must never overwrite a previously published version or roll a
package back to an older release. The source job logs the exact downstream run
URLs. The GitHub action receiver can require longer to build and test both architectures, and its verification window is bounded accordingly. If a window expires, inspect the exact downstream run before retrying; accepted is not published. Do not rerun the binary upload workflow just to retry distribution.

A prerelease, older release, missing asset, wrong checksum, moved tag, or
unverifiable provenance is rejected. A manually rebuilt archive whose
attestation does not identify the exact release tag and commit also fails
closed; do not waive that check to automate a recovered release. Use the existing manually reviewed formula update and destination release procedures for that exceptional recovery.

## crates.io

The `all` channel includes crates.io. Complete the following setup before enabling
production distribution. A missing name or failed verification stops this channel.
The [trusted publishing guide](https://crates.io/docs/trusted-publishing) covers
the initial owner publication and the temporary credentials used for later releases.

### Bootstrap once

1. Use a clean checkout of the immutable release tag. Confirm the exact commit,
   `Cargo.lock` and `cargo metadata --locked --no-deps --format-version 1`.
   Check each name and version on crates.io. Confirm ownership of existing names.
   Stop on a conflict. The initial owner must publish each new name manually
   using a personal crates.io login before registering its trusted publisher.
2. For each missing name in the table, run `cargo publish --locked -p NAME`
   individually. Wait for Cargo's index confirmation before proceeding. Apply
   the recovery rules below if interrupted. Never publish the entire workspace.
3. Protect version tags against changes and deletion and restrict the GitHub
   environment `crates-io` to protected `main` only. Require a reviewer for the
   first automated release. Allow time for publication and
   installation checks within the parent job's 150-minute window.
4. As an owner of **each** crate, add a GitHub trusted publisher in its crates.io
   settings with owner `lucash-org`, repository `lucash`, workflow filename
   `crates-io-publish.yml` and environment `crates-io`. Enter the filename alone.
   Verify all twelve entries. Revoke the manual bootstrap token at
   [account tokens](https://crates.io/settings/tokens). Keep personal tokens out
   of Actions. Only the publish job has `id-token: write`. The
   [Rust authentication action](https://github.com/rust-lang/crates-io-auth-action)
   exchanges the job identity for a temporary token and revokes it on job exit.

| Order | Crate | Version scheme |
| ---: | --- | --- |
| 1 | lucash-wasm | Matches release tag |
| 2 | lucash-lv | Matches release tag |
| 3 | lucash-brush-parser | Independent Brush crate version |
| 4 | lucash-syntax | Matches release tag |
| 5 | lucash-brush-core | Independent Brush crate version |
| 6 | lucash-brush-winnow-args-adapter | Independent Brush crate version |
| 7 | lucash-brush-interactive | Independent Brush crate version |
| 8 | lucash-brush-builtins | Independent Brush crate version |
| 9 | lucash-runtime | Matches release tag |
| 10 | lsc | Matches release tag |
| 11 | lucash-brush-shell | Independent Brush crate version |
| 12 | lucash | Matches release tag |

### Prepare and verify a release

Run `python3 -B scripts/lucash/publish_crates.py versions` on the proposed
release commit with full history and tags. PR and `main` push CI check the same rules. The
six Lucash versions must match the tag. When advancing the release, bump the
version of every Brush crate whose directory changed since the preceding stable
tag, including dependency edits. Keep each local dependency's caret requirement
based on the exact workspace version. Update the lockfile. For example, bumping
`lucash-runtime` requires a new `lucash-brush-shell` version and an updated
`lucash-brush-shell` requirement in `lucash`. The two optional upstream packages
`brush-coreutils-builtins` and `brush-experimental-builtins` must be available
at their declared base versions in the public index. They are excluded from uploads.

Run the following rehearsal after bootstrap while the tag is still latest.
Supply the actual stable tag and its full commit SHA. The parent distribution
workflow's verification-only mode checks release assets without dispatching
any channel. This direct rehearsal also verifies the published crates.

```sh
gh workflow run crates-io-publish.yml -R lucash-org/lucash --ref main \
  -f tag=vX.Y.Z -f source_sha=<full-release-commit-sha> \
  -f verify_only=true
```

The workflow runs the verifier from protected main, verifies all five signed
archives again, and checks out the verified release tag commit from the local
canonical repository in a detached worktree. It compares API,
sparse index and archive checksums, checks the archive's Git metadata and
rejects changed crate directories at an existing version. It compares the
archive file list and source bytes, including Cargo.toml.orig, against the
checkout. Shared Brush README files and symlinked LICENSE files use the original publication commit.
Cargo-generated manifests, lockfiles and Git metadata are excluded from the
byte comparison. Before any upload starts, the unprivileged `verify` job runs
`cargo package --locked` across all twelve crates to verify packaging and
compilation without publish credentials. The `publish` job then uploads missing
versions with `cargo publish --locked --no-verify`, so third-party build scripts
and proc macros never execute with `CARGO_REGISTRY_TOKEN`. A separate job installs
the exact tagged versions of lucash and lsc with locked dependencies into a
temporary root, checks both version lines and runs a typed script through both.
Verification-only requires every version to exist and never requests a publish token.

### Dispatch acknowledgement

Only the distribution workflow can start a live publication. It uses GitHub
REST version `2026-03-10` with Actions write, validates the numeric run ID and
both URLs in the [dispatch response](https://docs.github.com/en/rest/actions/workflows?apiVersion=2026-03-10#create-a-workflow-dispatch-event),
records a receipt named for the parent attempt and child run ID, then watches
the exact run with Checks read. The child uses Actions read to check the
parent workflow, branch, current attempt, receipt and
[watch step on that attempt](https://docs.github.com/en/rest/actions/workflow-jobs#list-jobs-for-a-workflow-run-attempt).
The receipt can appear before the step starts. During startup only, the child
allows 12 five-second waits for both to appear. API errors stop immediately.
After environment approval and before each upload, including a rate-limit
retry, the watch step must already be running with a start time, no completion
time and no conclusion. A job still running cleanup after watch failure fails
this check. An empty dispatch response, invalid ID or lost receipt blocks publication.

These checks are not atomic. GitHub may report stale state, and the watcher
can exit between the final status read and Cargo's upload or during the upload.
Canceling the parent cannot undo an accepted upload. Check the child logs and
the exact registry version before deciding whether to resume.
Inspect both runs before retrying through distribution. If an older
`crates-io-publish.yml` run is still `waiting` for approval (for example, if
parent cleanup failed after a timeout), reject or cancel that run first so it
does not hold the `lucash-crates-io` concurrency group. Direct live dispatches
and child reruns cannot pass this gate.

### Resume a partial publication

The publisher serializes releases, checks the complete plan before uploading,
and skips verified versions. It rechecks the checkout, latest release and tag
before every upload. Cargo waits for index propagation. If an upload times out
after acceptance, poll the API and index after 10, 20, 30, 60 and 60 seconds.
Never retry that upload. If confirmation fails, inspect the exact version at
`https://crates.io/api/v1/crates/NAME/VERSION` and the sparse index before
resuming. Resolve ambiguous results with the registry first.
See [Cargo publish](https://doc.rust-lang.org/cargo/commands/cargo-publish.html).

[Rate limits](https://crates.io/docs/rate-limits) allow five new names in a
burst, then one per ten minutes. Existing crates allow thirty versions in a
burst, then one per minute. Follow the server's retry time. Only an explicit
publish rejection with HTTP 429 and a parseable deadline permits one automatic
retry, after five extra seconds and a fresh registry check. A wait above 620
seconds, a second rejection, or exhaustion of the 24-minute upload window
requires a new run. Other errors stop immediately.

After checking the previous run and resolving the failure, retry only this
channel on the same stable latest release. This command authorizes publication.

```sh
gh workflow run lucash-distribute.yml -R lucash-org/lucash --ref main \
  -f tag=vX.Y.Z -f channel=crates-io -f verify_only=false
```
