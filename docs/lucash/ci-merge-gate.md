# CI merge protection

Protect `main` with required status checks and enforce them for administrators.
The source of each required check is the GitHub Actions app rather than an
arbitrary commit status.

The following checks are required on pull requests:

- All nine jobs in the `lucash` workflow (guardrails, lint, tests, standard
  library, coverage, WASI, Bash compatibility, MSRV and dependency checks).
- Pre-commit hooks, Generate usage docs, ClusterFuzzLite (address), and the three
  CodeQL Analyze jobs (actions, python, rust).
- CI merge gate, smoke (Lucash audit action), shellcheck, and Lucash distribution
  tests.

The `CI merge gate` job waits for every job in the cross-platform CI matrix.
A failed, cancelled, missing or unexpectedly skipped job fails the gate. For
changes limited to the previous CI path exclusions, the scope job explicitly
skips the expensive matrix; the gate still runs and verifies that decision.
The Lucash workflow continues to run on every pull request. The gate tests also
check that every job declared in the matrix workflow is included.

The release/distribution publishing jobs are not required pull-request checks:
they are designed to skip on pull requests. The online zizmor analysis remains
advisory; the offline hook is required. Optional review bots are not CI gates.

When adding a matrix job, update the gate's dependencies and expected job list,
and run `python3 -B -m unittest discover -s scripts/lucash/tests`. Do not
replace the gate with an individual path-filtered required status, which would
leave unrelated pull requests waiting for a check that never appears.
