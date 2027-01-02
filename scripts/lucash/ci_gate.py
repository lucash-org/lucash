"""Evaluate the CI matrix scope and its fail-closed merge gate."""

import json
import os
import subprocess
import sys

IGNORED_PATHS = {
    "release-plz.toml",
    "justfile",
    "CLAUDE.md",
    ".github/workflows/lucash.yml",
    ".github/workflows/upstream-sync.yml",
    ".github/workflows/lucash-release.yml",
}
IGNORED_PREFIXES = ("docs/", "lucash/", "scripts/lucash/")
MATRIX_JOBS = {
    "build", "test", "check", "check-deps", "check-schemas",
    "analyze-public-api", "benchmark", "e2e-tests", "os-tests",
}
PR_ONLY_JOBS = {"analyze-public-api", "benchmark"}


def matrix_required(paths):
    """Match the previous pull_request paths-ignore filter."""
    return any(
        path not in IGNORED_PATHS
        and not path.endswith(".md")
        and not path.startswith(IGNORED_PREFIXES)
        for path in paths
    )


def errors_for(results, event):
    """Require success for every applicable job, never just a nonfailure."""
    if set(results) != MATRIX_JOBS | {"scope"}:
        return ["Unexpected or missing CI jobs"]
    scope = results["scope"]
    matrix = scope.get("outputs", {}).get("matrix")
    if scope.get("result") != "success" or matrix not in {"true", "false"}:
        return ["CI scope failed or did not produce a valid decision"]
    if event not in {"pull_request", "push"} or (event == "push" and matrix != "true"):
        return ["Invalid CI scope event or decision"]
    failures = []
    for job in sorted(MATRIX_JOBS):
        skip = matrix == "false" or (event != "pull_request" and job in PR_ONLY_JOBS)
        expected = "skipped" if skip else "success"
        actual = results[job].get("result")
        if actual != expected:
            failures.append(f"{job}: expected {expected}, got {actual}")
    return failures


def scope():
    if os.environ["GITHUB_EVENT_NAME"] == "push":
        required = True
    elif os.environ["GITHUB_EVENT_NAME"] == "pull_request":
        # The default PR checkout is GitHub's merge commit. Compare its first
        # parent to the tested tree; include both paths of renames.
        names = subprocess.check_output(
            ["git", "diff", "--name-only", "-z", "--no-renames", "HEAD^1", "HEAD"]
        ).split(b"\0")
        required = matrix_required(os.fsdecode(name) for name in names if name)
    else:
        raise ValueError("unexpected CI event")
    with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
        output.write(f"matrix={str(required).lower()}\n")


def gate():
    failures = errors_for(json.loads(os.environ["JOB_RESULTS"]), os.environ["GITHUB_EVENT_NAME"])
    for failure in failures:
        print(f"::error::{failure}")
    if failures:
        return 1
    print("Every applicable CI matrix job passed.")
    return 0


if __name__ == "__main__":
    if sys.argv[1:] == ["scope"]:
        scope()
    elif sys.argv[1:] == ["gate"]:
        sys.exit(gate())
    else:
        sys.exit("usage: ci_gate.py scope|gate")
