# Lucash audit action (preview)

Audit all the Bash and Lucash source scripts in your checkout, without
executing them. Use the Action on an ordinary pull request workflow.

~~~yaml
name: Shell audit
on: [pull_request]
permissions:
  contents: read
jobs:
  audit:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1 # v7.0.1
        with:
          persist-credentials: false
      - uses: lucash-org/lucash/lucash/github-action@<reviewed-full-commit-sha>
        with:
          shellcheck: "true"
          # verify: "true"
          # exclude: |
          #   vendor/*
          #   fixtures/*
~~~

Replace the placeholder with a reviewed full commit SHA containing this
action. The initial preview defaults to source mode: it builds the pinned
action checkout's checker using the repository's pinned Rust toolchain and
lockfile, not code in the repository being audited. This is intentionally
slower than downloading an official binary. After a release containing
`lsc --ci` and `lsc --dialect` is published, set `version` to its exact
`vMAJOR.MINOR.PATCH` tag. The action validates its SHA-256, GitHub build
provenance from Lucash's release workflow on GitHub-hosted runners, bound
to the requested tag ref and resolved commit, and the executable version
before use. A rebuild attested only from another ref is rejected; use a
tag-run attestation. It fails if verification fails. The currently
released 0.10.0 checker does not have these new CLI modes.

## What is checked

- Git-tracked regular files with `.sh`, `.bash` or `.lsh` extensions, plus
  extensionless (or differently named) scripts with a supported shell shebang:
  Bash, sh, dash, ash and Lucash, including common `/usr/bin/env`, BusyBox
  and with-contenv forms, including quoted environment assignments and
  composed interpreter wrappers. A malformed shebang falls back to a shell
  extension. An explicit unsupported interpreter (Python, zsh, fish, etc.)
  is not treated as Bash; skips on shell-extension files are visible as
  notices. Untracked files, symlinks, submodules and missing sparse-checkout
  files are not scanned. Unexpected discovery/read errors fail the audit
  while remaining files are checked. A script without an identifying
  extension or shebang cannot be reliably discovered.
- Git-tracked regular GitHub Actions workflow files
  (`.github/workflows/*.yml`, `.github/workflows/*.yaml`) and composite action
  manifests (`action.yml`, `action.yaml`, `**/action.yml`, `**/action.yaml`
  with `runs.using: composite`) when `scan-yaml: "true"` (the default).
  Embedded `run:` blocks are checked for `[gha-script-injection]` (fail-closed
  allowlist on `${{ ... }}` expressions, including skipped non-Bash shells,
  while allowing verified static `strategy.matrix` literals and explicit
  `# lucash-ignore[gha-script-injection]: <reason>` lines),
  `[gha-dangerous-trigger]` (`pull_request_target` / `workflow_run` untrusted
  checkouts and `workflow_run` artifact downloads with `run-id` before `run:`
  or local `./` actions), `[gha-shell-mismatch]` (Lucash syntax inside a
  non-`lucash` `shell:` step), Bash hazards, Lucash types, optional Z3
  contracts, and optional ShellCheck with diagnostics mapped back to the YAML
  line. Non-shell steps (`pwsh`, `powershell`, `cmd`, `python`, or default
  Windows runners) skip only Bash/Lucash/ShellCheck analysis with a visible
  notice; they are still checked for `${{ ... }}` script injection. In matrix
  jobs with dynamic `runs-on:` and no explicit `shell:`, steps without a
  Windows-only `if:` condition are audited as `bash` (set an explicit `shell:`
  for PowerShell steps). Third-party actions invoked after an untrusted checkout are not modeled; for full
  workflow permissions, OIDC, and action SHA-pinning audits, pair this action
  with `zizmor`. Note: `scan-yaml: "true"` requires an `lsc` release
  supporting `--extract-yaml` or `version: source`; older pinned releases
  without `--extract-yaml` can set `scan-yaml: "false"`.
- `lsc --ci` audits Bash hazards and type-checks original source with a
  minimum of basic (including explicit `# typed: off` files). It audits
  Lucash forms through the existing Bash lowering; on rewritten lines,
  audit annotations point at the source line, not an invented column.
  Non-executable `.d.lsh` files are checked as declarations only. Correct
  typed declarations count in their actual scope. Lucash loop iterators
  still have Bash dynamic scope; declare them local in functions when
  appropriate. POSIX sh can isolate temporary writes in a subshell function.
  Parsed command substitutions, including declaration expressions, inherit
  the outer type level and optional verifier. They are checked separately;
  unsupported obligations still produce explicit notes, not proof claims.
- `shellcheck: "true"` adds ShellCheck for ordinary Bash/sh scripts only.
  `lsc --dialect` identifies Lucash by extension, explicit shebang, or
  actual parsed Lucash syntax, including typed `.sh` files. A `# typed:`
  directive alone does not disable ShellCheck. Skips are visible. ShellCheck
  runs with `--norc`, without external-source following; inline ShellCheck
  directives still apply. The SC1091 not-followed-source finding is a
  visible coverage notice, not a failure by itself. Recognized ash and
  BusyBox sh/ash shebangs use their corresponding ShellCheck dialects;
  ShellCheck before 0.10 uses dash with a coverage notice. Tracked source files
  are audited independently. Other ShellCheck findings remain blocking.
- `verify: "true"` also runs the verifier using Z3 and checks the solver
  health. Unsupported proof obligations are reported as notes, not claims
  of proof. Unavailable or inconclusive solver responses fail the Action.

Errors are GitHub file/line annotations and fail the step. Locations are
also in log messages, beyond the annotation display limit. All discovered
files are attempted even if an earlier one has findings or times out. On
POSIX runners a timed-out static checker and its process group are killed.
A repository containing no discoverable scripts passes and reports zero.
No script or shell substitution is executed. The analyzer may read imported
regular files, declaration files and project metadata. The lsc CI source,
declaration and configuration text readers are bounded to 16 MiB. The CI
import walk rejects unreachable source reads or script syntax errors, handles
cycles and caps traversal at 64 levels and 1024 distinct paths. Command
substitution checking is bounded to 32 levels. Reaching a limit fails CI.
Package resolver/cache metadata has separate behavior. This is static analysis, not a
sandbox or a guarantee of runtime behavior. Run on unprivileged ephemeral
pull request workflows without secrets; do not use `pull_request_target`
to audit untrusted pull requests.


## Inputs

| Input | Default | Meaning |
|---|---|---|
| `version` | `source` | Exact release tag supporting both new modes, or build pinned action checkout |
| `lsc-path` | empty | Absolute executable provided by the caller; overrides version |
| `working-directory` | `.` | Git root relative to GitHub workspace |
| `exclude` | empty | Newline-separated case-sensitive glob patterns matched against repository-relative paths |
| `level` | `basic` | Raise the type-checking floor to `strict` or `strong` |
| `shellcheck` | `false` | Also run ShellCheck (install it on the runner if absent) |
| `verify` | `false` | Enable Z3 verification (install Z3 on the runner if absent) |
| `scan-yaml` | `true` | Scan embedded shell scripts, expression injections, and dangerous triggers in GitHub Actions YAML files |

Python 3.10+ and Git are required. Source mode needs Rustup/Cargo; GitHub
hosted Linux/macOS images include them. Release mode needs the GitHub CLI
and supports Linux/macOS on x86-64 and ARM64. Optional tools are never
silently skipped when requested. The action does not publish anything.
