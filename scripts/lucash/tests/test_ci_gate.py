"""Regression tests for the required CI merge gate."""

import importlib.util
from pathlib import Path
import re
import unittest

SPEC = importlib.util.spec_from_file_location(
    "ci_gate", Path(__file__).resolve().parents[1] / "ci_gate.py"
)
ci_gate = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(ci_gate)


def result_for(matrix="true", event="pull_request"):
    result = {"scope": {"result": "success", "outputs": {"matrix": matrix}}}
    for job in ci_gate.MATRIX_JOBS:
        skip = matrix == "false" or (event != "pull_request" and job in ci_gate.PR_ONLY_JOBS)
        result[job] = {"result": "skipped" if skip else "success"}
    return result


class CIGateTests(unittest.TestCase):
    def test_all_workflow_jobs_are_in_gate(self):
        workflow = Path(__file__).resolve().parents[3] / ".github/workflows/ci.yaml"
        jobs = workflow.read_text(encoding="utf-8").split("\njobs:\n", 1)[1]
        declared = set(re.findall(r"(?m)^  ([a-z][a-z0-9-]*):$", jobs))
        expected = ci_gate.MATRIX_JOBS | {"scope", "merge-gate"}
        self.assertEqual(declared, expected)
        gate = jobs.split("  merge-gate:\n", 1)[1]
        required = re.search(r"(?m)^    needs: \[([^]]+)\]$", gate)
        self.assertIsNotNone(required)
        self.assertEqual(set(required.group(1).split(", ")), expected - {"merge-gate"})

    def test_ignored_paths_do_not_run_matrix(self):
        self.assertFalse(ci_gate.matrix_required([
            "README.md", "docs/x.rst", "lucash/lsc/src/lib.rs",
            "scripts/lucash/check.sh", "justfile", ".github/workflows/lucash.yml",
        ]))

    def test_mixed_or_unknown_paths_run_matrix(self):
        for path in ["brush-core/src/lib.rs", "Cargo.lock", ".github/workflows/ci.yaml",
                     "lucash-other/src/lib.rs", "docs-old/a.rst", "README.md.sh"]:
            with self.subTest(path=path):
                self.assertTrue(ci_gate.matrix_required(["README.md", path]))

    def test_full_matrix_passes_only_when_every_job_succeeds(self):
        self.assertEqual(ci_gate.errors_for(result_for(), "pull_request"), [])
        for job in ci_gate.MATRIX_JOBS:
            for status in ["failure", "cancelled", "skipped", "neutral", None]:
                with self.subTest(job=job, status=status):
                    result = result_for()
                    result[job]["result"] = status
                    self.assertTrue(ci_gate.errors_for(result, "pull_request"))

    def test_docs_only_and_push_have_explicit_skip_policy(self):
        self.assertEqual(ci_gate.errors_for(result_for("false"), "pull_request"), [])
        self.assertEqual(ci_gate.errors_for(result_for(event="push"), "push"), [])
        self.assertTrue(ci_gate.errors_for(result_for("false"), "push"))

    def test_scope_failure_and_missing_jobs_fail_closed(self):
        for state in ["failure", "cancelled", "skipped"]:
            result = result_for()
            result["scope"]["result"] = state
            self.assertTrue(ci_gate.errors_for(result, "pull_request"))
        result = result_for()
        result["scope"]["outputs"] = {}
        self.assertTrue(ci_gate.errors_for(result, "pull_request"))
        del result["test"]
        self.assertTrue(ci_gate.errors_for(result, "pull_request"))
