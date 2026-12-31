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
provenance from Lucash's release workflow on GitHub-hosted runners, and
executable version before use. It fails if verification fails. The currently
released 0.10.0 checker does not have these new CLI modes.

## What is checked

- Git-tracked regular files with `.sh`, `.bash` or `.lsh` extensions, plus
  extensionless (or differently named) scripts with a supported shell shebang:
  Bash, sh, dash and Lucash, including common `/usr/bin/env` forms. A
  non-supported interpreter shebang (Python, zsh, fish, etc.) is not treated
  as Bash. Untracked files, symlinks, submodules and missing sparse-checkout
  files are not scanned. A script without an identifying extension or
  shebang cannot be reliably discovered.
- `lsc --ci` audits Bash hazards and type-checks original source with a
  minimum of basic (including explicit `# typed: off` files). It audits
  Lucash forms through the existing Bash lowering; on rewritten lines,
  audit annotations point at the source line, not an invented column.
  Non-executable `.d.lsh` declaration files are checked as declarations only.
- `shellcheck: "true"` adds ShellCheck for ordinary Bash/sh scripts only.
  `lsc --dialect` identifies Lucash by extension, explicit directive/shebang,
  or parser-backed translation, including typed `.sh` files. ShellCheck
  cannot parse Lucash-only syntax. ShellCheck runs with `--norc`, without
  external-source following; inline ShellCheck directives still apply.
  Scripts with dynamically sourced code or shell embedded in other files
  are not recursively discovered.
- `verify: "true"` also runs the existing verifier using Z3; unsupported
  proof obligations are reported as notes, not claims of proof.

Errors are GitHub file/line annotations and fail the step. All discovered
files are checked even when an earlier file has findings. ShellCheck
findings fail the step when enabled, per ShellCheck's exit status. A
repository containing no discoverable scripts passes and reports zero.
No script or shell substitution is executed. This is static analysis,
not a sandbox or a guarantee of runtime behavior. Run on unprivileged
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

Python 3.11+ and Git are required. Source mode needs Rustup/Cargo; GitHub
hosted Linux/macOS images include them. Release mode needs the GitHub CLI
and supports Linux/macOS on x86-64 and ARM64. Optional tools are never
silently skipped when requested. The action does not publish anything.
