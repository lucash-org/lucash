"""Integration tests using a real lsc and isolated Git fixture repositories."""

import hashlib
import io
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import tempfile
import unittest
from unittest.mock import patch

ACTION = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ACTION))
import audit
import install

BINARY = Path(os.environ["LSC_TEST_BINARY"]).resolve()


class ActionTests(unittest.TestCase):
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

    def run_action(self, **overrides):
        env = os.environ | {
            "GITHUB_WORKSPACE": str(self.root), "AUDIT_DIRECTORY": ".",
            "LSC_BINARY": str(BINARY), "AUDIT_VERIFY": "false",
            "AUDIT_SHELLCHECK": "false", "AUDIT_EXCLUDE": "", "AUDIT_LEVEL": "basic",
        } | overrides
        return subprocess.run(
            [sys.executable, ACTION / "audit.py"], env=env, capture_output=True,
            text=True, cwd=self.root, check=False,
        )

    def test_discovers_extensions_and_shebang_ignores_untracked_and_outside(self):
        self.file("space name.sh", "echo ok\n")
        self.file("-tool", "#!/usr/bin/env -S bash -e\necho ok\n")
        self.file("type.lsh", "function greet(name: string) { echo \"$name\"; }\n")
        self.file("other.bash", "touch marker\n")
        self.file("tools.d.lsh", "command sleep(seconds: number): boolean\n")
        self.file("not-shell.sh", "#!/usr/bin/env python3\nthis is not Bash\n")
        self.file("vendor/bad.sh", "cp $src /tmp\n")
        (self.root / "untracked.sh").write_text("cp $src /tmp\n")
        (self.root / "link.sh").symlink_to("/dev/null")
        subprocess.run(["git", "add", "--", "link.sh"], cwd=self.root, check=True)
        result = self.run_action(AUDIT_EXCLUDE="vendor/*")
        self.assertEqual(0, result.returncode, result.stdout + result.stderr)
        self.assertIn("checked 5 tracked shell file(s)", result.stdout)
        self.assertFalse((self.root / "marker").exists())

    def test_both_audit_and_type_errors_are_annotated(self):
        self.file("weird, file:1.sh", "cp $src /tmp\n")
        self.file("typed.sh", "function wait_for(seconds: number) {\n  sleep \"$seconds\"\n}\nwait_for soon\n")
        self.file("invalid.sh", "if then\n")
        output = self.run_action()
        self.assertEqual(1, output.returncode, output.stdout)
        self.assertIn("::error file=weird%2C file%3A1.sh,line=1,", output.stdout)
        self.assertIn("[unsafe-split]", output.stdout)
        self.assertIn("::error file=typed.sh,line=4,", output.stdout)
        self.assertIn("must be a number", output.stdout)
        self.assertIn("::error file=invalid.sh", output.stdout)

    def test_typed_file_reports_audit_and_types(self):
        self.file("deploy", "#!/usr/bin/env bash\nfunction ship(name: string, count: number) {\n  cp $name /tmp\n}\nship demo nope\n")
        output = self.run_action()
        self.assertEqual(1, output.returncode)
        self.assertIn("[unsafe-split]", output.stdout)
        self.assertIn("must be a number", output.stdout)

    @unittest.skipUnless(shutil.which("shellcheck"), "ShellCheck not installed")
    def test_optional_shellcheck_only_for_plain_shell(self):
        self.file("plain.sh", "#!/bin/bash\nvalue='two words'\necho $value\n")
        self.file("typed.sh", "function greet(name: string) { echo \"$name\"; }\ngreet hi\n")
        default = self.run_action()
        self.assertEqual(0, default.returncode, default.stdout)
        result = self.run_action(AUDIT_SHELLCHECK="true")
        self.assertEqual(1, result.returncode, result.stdout)
        self.assertIn("SC2086", result.stdout)
        self.assertIn("ShellCheck checked 1", result.stdout)
        self.assertNotIn("file=typed.sh", result.stdout)

    @unittest.skipUnless(shutil.which("z3"), "Z3 not installed")
    def test_optional_verify_proves_and_refutes(self):
        self.file("contract.lsh", "# typed: strong\nfunction check(n: integer): boolean\n  requires n >= 1\n  ensures n > 0\n{\n  return 0\n}\n")
        good = self.run_action(AUDIT_VERIFY="true")
        self.assertEqual(0, good.returncode, good.stdout)
        self.assertIn("proven", good.stdout)
        self.file("contract.lsh", "# typed: strong\nfunction check(n: integer): boolean\n  requires n >= 0\n  ensures n > 0\n{\n  return 0\n}\n")
        bad = self.run_action(AUDIT_VERIFY="true")
        self.assertEqual(1, bad.returncode, bad.stdout)
        self.assertIn("counterexample", bad.stdout)

    def test_nested_workspace_and_zero_scripts(self):
        output = self.run_action()
        self.assertEqual(0, output.returncode, output.stdout)
        self.assertIn("checked 0 tracked shell", output.stdout)
        output = self.run_action(AUDIT_DIRECTORY="..")
        self.assertEqual(1, output.returncode)
        self.assertIn("inside GITHUB_WORKSPACE", output.stdout)

    def test_workflow_command_escape(self):
        self.assertEqual("a%25%0D%0A%2C%3A", audit.escape("a%\r\n,:", True))
        self.assertEqual("a%25%0D%0A,:", audit.escape("a%\r\n,:"))
        self.file("line\n::warning::injection.sh", "cp $src /tmp\n")
        output = self.run_action()
        self.assertEqual(1, output.returncode, output.stdout)
        self.assertNotIn("\n::warning::injection", output.stdout)

    def test_install_reuses_compatible_binary_and_rejects_old(self):
        output_file = self.root / "output"
        env = os.environ | {"GITHUB_OUTPUT": str(output_file), "LSC_PATH": str(BINARY)}
        result = subprocess.run([sys.executable, ACTION / "install.py"], env=env, capture_output=True)
        self.assertEqual(0, result.returncode, result.stdout)
        self.assertEqual(f"binary={BINARY}\n", output_file.read_text())
        env["LSC_PATH"] = "/bin/echo"
        result = subprocess.run([sys.executable, ACTION / "install.py"], env=env, capture_output=True)
        self.assertNotEqual(0, result.returncode)

    def test_checker_subprocesses_do_not_receive_download_tokens(self):
        with patch.dict(os.environ, {"GH_TOKEN": "synthetic-token", "GITHUB_TOKEN": "synthetic-token"}):
            environment = install.checker_environment()
        self.assertNotIn("GH_TOKEN", environment)
        self.assertNotIn("GITHUB_TOKEN", environment)

    def test_archive_extraction_never_follows_links_or_writes_other_members(self):
        archive = self.root / "asset.tar.gz"
        with tarfile.open(archive, "w:gz") as tar:
            member = tarfile.TarInfo("../../outside")
            member.size = 1
            tar.addfile(member, io.BytesIO(b"x"))
            member = tarfile.TarInfo("release/lsc")
            member.size = 3
            tar.addfile(member, io.BytesIO(b"lsc"))
        binary = self.root / "lsc"
        install.extract_lsc(archive, binary)
        self.assertEqual(b"lsc", binary.read_bytes())
        with tarfile.open(archive, "w:gz") as tar:
            member = tarfile.TarInfo("lsc")
            member.type = tarfile.SYMTYPE
            member.linkname = "/bin/echo"
            tar.addfile(member)
        with self.assertRaises(ValueError):
            install.extract_lsc(archive, self.root / "other")


    def test_release_rejects_mismatched_checksum_before_attestation_or_execution(self):
        temporary = self.root / "release"
        temporary.mkdir()
        stem = f"lucash-{install.target()}"
        archive = temporary / f"{stem}.tar.gz"
        checksum = temporary / f"{stem}.sha256"
        calls = []

        def download(*args, **_kwargs):
            calls.append(args)
            archive.write_bytes(b"not attested executable data")
            checksum.write_text("0" * 64 + "\n")

        with patch.object(install, "run", side_effect=download):
            with self.assertRaisesRegex(ValueError, "checksum mismatch"):
                install.release("v9.8.7", temporary)
        self.assertEqual(1, len(calls))
        self.assertEqual(("gh", "release", "download"), calls[0][:3])
        self.assertFalse((temporary / "lsc").exists())

    def test_release_requires_workflow_provenance_before_extracting(self):
        temporary = self.root / "release"
        temporary.mkdir()
        stem = f"lucash-{install.target()}"
        archive = temporary / f"{stem}.tar.gz"
        checksum = temporary / f"{stem}.sha256"
        calls = []

        def download_or_fail(*args, **_kwargs):
            calls.append(args)
            if args[:3] == ("gh", "release", "download"):
                archive.write_bytes(b"matching but unsigned")
                checksum.write_text(hashlib.sha256(archive.read_bytes()).hexdigest() + "\n")
            else:
                raise subprocess.CalledProcessError(1, args)

        with patch.object(install, "run", side_effect=download_or_fail):
            with self.assertRaises(subprocess.CalledProcessError):
                install.release("v9.8.7", temporary)
        self.assertEqual(("gh", "attestation", "verify"), calls[1][:3])
        self.assertIn(install.WORKFLOW, calls[1])
        self.assertIn("--deny-self-hosted-runners", calls[1])
        self.assertFalse((temporary / "lsc").exists())


if __name__ == "__main__":
    unittest.main()
