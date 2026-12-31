#!/usr/bin/env python3
"""Measure standalone-Bash compilation and (explicitly) reviewed corpus behavior."""
import argparse
from collections import Counter
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile

import yaml

CASES = Path("lucash/lucash-shell/tests/cases")


def corpus(repo):
    for file in sorted((repo / CASES).glob("*.yaml")):
        for index, case in enumerate(yaml.safe_load(file.read_text())["cases"]):
            if ("stdin" in case and not case.get("test_files") and not case.get("args")
                    and not case.get("env") and not case.get("home_dir")
                    and case.get("expected_exit_code", 0) == 0):
                yield file.stem, index, case


def run_case(case, lsc, shells, erase_types):
    source = case["stdin"]
    # Do not contact dependency providers when measuring compilation.
    if re.search(r"^\s*(import|needs)\b", source, re.M):
        return {"compile": "dependency", **{shell: "not compiled" for shell in shells}}
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder)
        (root / "source.lsh").write_text(source)
        env = {"PATH": "/usr/bin:/bin", "HOME": folder, "TMPDIR": folder,
               "LC_ALL": "C", "LUCASH_OFFLINE": "1", "XDG_CACHE_HOME": folder}
        flags = ["--erase-types"] if erase_types else []
        result = subprocess.run([lsc, "--target", "bash", *flags, str(root / "source.lsh")],
                                cwd=root, env=env, capture_output=True, timeout=10)
        if result.returncode:
            return {"compile": "rejected", **{shell: "not compiled" for shell in shells}}
        checks = {"compile": "accepted"}
        for shell in shells:
            output = subprocess.run([shell, "--noprofile", "--norc"], input=result.stdout,
                                    cwd=root, env=env, capture_output=True, timeout=10)
            matches = (output.returncode == case.get("expected_exit_code", 0)
                       and output.stdout == case.get("expected_stdout", "").encode()
                       and (case.get("ignore_stderr")
                            or output.stderr == case.get("expected_stderr", "").encode()))
            checks[shell] = "pass" if matches else "mismatch"
        return checks


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repo", type=Path, default=Path.cwd())
    parser.add_argument("--lsc", type=Path, required=True)
    parser.add_argument("--bash", action="append", default=[])
    parser.add_argument("--erase-types", action="store_true", help="Measure explicit runtime type erasure")
    parser.add_argument("--execute-reviewed-corpus", metavar="SHA256",
                        help="Run only the explicitly reviewed exact corpus fingerprint")
    args = parser.parse_args()
    entries = list(corpus(args.repo.resolve()))
    fingerprint = hashlib.sha256(json.dumps(entries, sort_keys=True).encode()).hexdigest()
    print(f"Corpus {fingerprint}: {len(entries)} successful self-contained stdin fixtures")
    if args.bash and args.execute_reviewed_corpus != fingerprint:
        parser.error("Review the corpus before executing it; pass the exact fingerprint")
    rows = []
    for group, index, case in entries:
        try:
            checks = run_case(case, str(args.lsc.resolve()), args.bash, args.erase_types)
        except subprocess.TimeoutExpired:
            checks = {"compile": "timeout", **{shell: "timeout" for shell in args.bash}}
        rows.append({"group": group, "index": index, "name": case["name"], **checks})
    for key in ["compile", *args.bash]:
        print(key, dict(Counter(row[key] for row in rows)))
    print(json.dumps(rows, indent=2))


if __name__ == "__main__":
    main()
