"""Regression cases for the independent CI Action review."""

from contextlib import redirect_stdout
import hashlib
import io
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import tempfile
import time
import unittest
from unittest.mock import patch

ACTION = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ACTION))
import audit
import discovery
import install
import reporting

BINARY = Path(os.environ["LSC_TEST_BINARY"]).resolve()


class ReviewTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.root = Path(self.temp.name).resolve()
        subprocess.run(["git", "init", "-q", self.root], check=True)

    def tearDown(self):
        self.temp.cleanup()

    def file(self, name, body):
        path = self.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(body)
        subprocess.run(["git", "add", "--", name], cwd=self.root, check=True)

    def test_quoted_assignments_and_composed_wrappers_are_not_skips(self):
        lines = [
            '#!/usr/bin/env -S VAR="a b" bash',
            '#!/usr/bin/env -S VAR="a\'b" bash',
            '#!/usr/bin/env -S VAR="a b" -i bash',
            '#!/usr/bin/env --split-string=\'VAR="a b" bash\'',
            '#!/usr/bin/env -S -P "/a b" VAR="a b" bash',
            '#!/usr/bin/env -S -- VAR="a b" bash',
            '#!/usr/bin/with-contenv env bash',
            '#!/command/with-contenv /bin/busybox sh',
            '#!/usr/bin/env -S with-contenv env bash',
            '#!/usr/bin/env -SFOO=1 bash',
            '#!/usr/bin/env -SFOO="a b" bash',
            '#!/usr/bin/env --split-string=FOO="a b" bash',
        ]
        for index, shebang in enumerate(lines):
            for suffix in ("", ".sh"):
                self.file(f"bad{index}{suffix}", shebang + "\ncp $src /tmp\n")
        self.file("not-shell.sh", '#!/usr/bin/env -S VAR="a b" python3\nnot shell\n')
        log = io.StringIO()
        with redirect_stdout(log):
            self.assertEqual(1, audit.audit(self.root, str(BINARY), [], False, False, "basic"))
        self.assertEqual(2 * len(lines), log.getvalue().count("[unsafe-split]"), log.getvalue())
        self.assertIn(f"checked {2 * len(lines)} tracked shell", log.getvalue())
        self.assertIn("Skipping file with an explicit unsupported interpreter", log.getvalue())

    def test_discovery_reports_path_errors_and_continues(self):
        self.file("a.sh", "echo ok\n")
        self.file("b.sh", "cp $src /tmp\n")
        original = Path.lstat

        def inspect(path, *args, **kwargs):
            if path == self.root / "a.sh":
                raise PermissionError("fixture denied")
            return original(path, *args, **kwargs)

        with patch.object(discovery.Path, "lstat", inspect), redirect_stdout(io.StringIO()) as log:
            self.assertEqual(1, audit.audit(self.root, str(BINARY), [], False, False, "basic"))
        self.assertIn("::error file=a.sh", log.getvalue())
        self.assertIn("fixture denied", log.getvalue())
        self.assertIn("::error file=b.sh", log.getvalue())

    def test_foreign_solver_notes_fail_closed_and_cannot_inject_commands(self):
        for note in ("verification skipped: z3 not found or unavailable",
                     "verification skipped: inconclusive solver response"):
            for stdout in (f"lib.lsh:3:1: note: {note}\n",
                           f"main.lsh: note: verification proven\nlib.lsh:3:1: note: {note}\n"):
                result = subprocess.CompletedProcess([], 0, stdout + "::warning::injected\n", "")
                with self.subTest(note=note, stdout=stdout), redirect_stdout(io.StringIO()) as log:
                    self.assertTrue(reporting.lsc_findings(result, "main.lsh", True))
                self.assertIn("::error file=main.lsh", log.getvalue())
                self.assertIn(note, log.getvalue())
                self.assertNotIn("\n::warning::injected", log.getvalue())
            with redirect_stdout(io.StringIO()):
                self.assertFalse(reporting.lsc_findings(result, "main.lsh", False))
        good = subprocess.CompletedProcess([], 0, "inconclusive.lsh:3:1: note: verification proven\n", "")
        with redirect_stdout(io.StringIO()):
            self.assertFalse(reporting.lsc_findings(good, "main.lsh", True))
        bad = subprocess.CompletedProcess([], 0, "", "verification skipped: inconclusive solver response")
        with redirect_stdout(io.StringIO()):
            self.assertTrue(reporting.lsc_findings(bad, "main.lsh", True))

    def test_shellcheck_non_json_failure_surfaces_real_error(self):
        result = subprocess.CompletedProcess([], 4, "", "unknown dialect\n::warning::injected")
        with patch.object(audit, "command", return_value=result), redirect_stdout(io.StringIO()) as log:
            self.assertTrue(audit.shellcheck_file(self.root, "a.sh", "bash"))
        self.assertIn("unknown dialect", log.getvalue())
        self.assertIn("status 4", log.getvalue())
        self.assertNotIn("\n::warning::injected", log.getvalue())

    @unittest.skipUnless(os.name == "posix", "POSIX process groups required")
    def test_timeout_terminates_checker_descendant_group(self):
        child = "import pathlib,time; pathlib.Path('ready').touch(); time.sleep(2); pathlib.Path('escaped').touch()"
        parent = "import subprocess,sys,time; subprocess.Popen([sys.executable,'-c',sys.argv[1]]); time.sleep(10)"
        with self.assertRaises(subprocess.TimeoutExpired):
            audit.command([sys.executable, "-c", parent, child], self.root, timeout=1)
        self.assertTrue((self.root / "ready").exists(), "fixture descendant never started")
        time.sleep(1.3)
        self.assertFalse((self.root / "escaped").exists(), "checker descendant survived timeout")

    def test_attested_release_extracts_and_checks_version(self):
        for actual in ("lsc 9.8.7", "lsc 9.8.6"):
            with self.subTest(actual=actual), tempfile.TemporaryDirectory(dir=self.root) as directory:
                temp = Path(directory)
                stem = f"lucash-{install.target()}"
                archive = temp / f"{stem}.tar.gz"
                checksum = temp / f"{stem}.sha256"
                calls = []

                def download_or_attest(*args, **kwargs):
                    calls.append(args)
                    if args[:3] == ("gh", "release", "download"):
                        with tarfile.open(archive, "w:gz") as tar:
                            member = tarfile.TarInfo("release/lsc")
                            member.size = 3
                            tar.addfile(member, io.BytesIO(b"lsc"))
                        checksum.write_text(hashlib.sha256(archive.read_bytes()).hexdigest() + "\n")
                    else:
                        self.assertFalse((temp / "lsc").exists())

                with patch.object(install, "run", side_effect=download_or_attest), patch.object(install.subprocess, "check_output", side_effect=["a" * 40, actual]) as run:
                    if actual == "lsc 9.8.7":
                        self.assertEqual(temp / "lsc", install.release("v9.8.7", temp))
                    else:
                        with self.assertRaisesRegex(ValueError, "version does not match"):
                            install.release("v9.8.7", temp)
                    self.assertEqual([temp / "lsc", "--version"], run.call_args.args[0])
                self.assertEqual(b"lsc", (temp / "lsc").read_bytes())
                self.assertEqual(("gh", "attestation", "verify"), calls[1][:3])
                for flag in ("--source-ref", "--source-digest", "--signer-workflow", "--deny-self-hosted-runners"):
                    self.assertIn(flag, calls[1])

    @unittest.skipUnless(shutil.which("gh"), "GitHub CLI not installed")
    def test_installed_github_cli_supports_attestation_flags(self):
        help_text = subprocess.check_output(["gh", "attestation", "verify", "--help"], text=True, timeout=10)
        for flag in ("--source-ref", "--source-digest", "--signer-workflow", "--deny-self-hosted-runners"):
            self.assertIn(flag, help_text)
