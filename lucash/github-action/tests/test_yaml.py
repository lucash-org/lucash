"""Integration tests for embedded YAML scanning in the Lucash GitHub Action."""

import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

ACTION = Path(__file__).resolve().parents[1]
BINARY = Path(os.environ["LSC_TEST_BINARY"]).resolve()


class YamlActionTests(unittest.TestCase):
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
            "GITHUB_WORKSPACE": str(self.root),
            "AUDIT_DIRECTORY": ".",
            "LSC_BINARY": str(BINARY),
            "AUDIT_VERIFY": "false",
            "AUDIT_SHELLCHECK": "false",
            "AUDIT_EXCLUDE": "",
            "AUDIT_LEVEL": "basic",
            "AUDIT_SCAN_YAML": "true",
        } | overrides
        return subprocess.run(
            [sys.executable, ACTION / "audit.py"],
            env=env,
            capture_output=True,
            text=True,
            cwd=self.root,
            check=False,
        )

    def test_discovers_workflows_and_composite_actions_ignores_other_yaml_and_untracked(self):
        self.file(
            ".github/workflows/ci.yml",
            "on: push\njobs:\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo ok\n",
        )
        self.file(
            "actions/helper/action.yml",
            "name: Helper\nruns:\n  using: composite\n  steps:\n    - shell: bash\n      run: echo ok\n",
        )
        self.file("fixtures/test.yaml", "not: [valid workflow\n")
        self.file(".github/workflows/vendor.yml", "on: push\njobs:\n  b:\n    runs-on: ubuntu-latest\n    steps:\n      - run: cp $a /tmp\n")
        untracked = self.root / ".github/workflows/untracked.yml"
        untracked.write_text("on: push\njobs:\n  b:\n    runs-on: ubuntu-latest\n    steps:\n      - run: cp $a /tmp\n")
        link = self.root / ".github/workflows/link.yml"
        link.symlink_to("/dev/null")
        subprocess.run(["git", "add", "--", ".github/workflows/link.yml"], cwd=self.root, check=True)

        result = self.run_action(AUDIT_EXCLUDE=".github/workflows/vendor.yml")
        self.assertEqual(0, result.returncode, result.stdout + result.stderr)
        self.assertIn("and 2 YAML file(s)", result.stdout)

    def test_annotates_injection_trigger_and_bash_errors_on_exact_yaml_lines(self):
        self.file(
            ".github/workflows/bad.yml",
            (
                "on: pull_request_target\n"
                "jobs:\n"
                "  check:\n"
                "    runs-on: ubuntu-latest\n"
                "    steps:\n"
                "      - uses: actions/checkout@v4\n"
                "        with:\n"
                "          ref: ${{ github.event.pull_request.head.sha }}\n"
                "      - run: |\n"
                "          echo \"${{ github.event.pull_request.title }}\"\n"
                "          cp $src /tmp\n"
            ),
        )
        result = self.run_action()
        self.assertEqual(1, result.returncode, result.stdout)
        self.assertIn("::error file=.github/workflows/bad.yml,line=8,", result.stdout)
        self.assertIn("[gha-dangerous-trigger]", result.stdout)
        self.assertIn("::error file=.github/workflows/bad.yml,line=10,", result.stdout)
        self.assertIn("[gha-script-injection]", result.stdout)
        self.assertIn("::error file=.github/workflows/bad.yml,line=11,", result.stdout)
        self.assertIn("[unsafe-split]", result.stdout)

    def test_scan_yaml_false_skips_workflows(self):
        self.file(
            ".github/workflows/bad.yml",
            "on: push\njobs:\n  b:\n    runs-on: ubuntu-latest\n    steps:\n      - run: cp $src /tmp\n",
        )
        result = self.run_action(AUDIT_SCAN_YAML="false")
        self.assertEqual(0, result.returncode, result.stdout)
        self.assertIn("checked 0 tracked shell file(s)", result.stdout)

    @unittest.skipUnless(shutil.which("shellcheck"), "ShellCheck not installed")
    def test_shellcheck_maps_embedded_yaml_lines_and_skips_lucash_steps(self):
        self.file(
            ".github/workflows/sc.yml",
            (
                "on: push\n"
                "jobs:\n"
                "  check:\n"
                "    runs-on: ubuntu-latest\n"
                "    env:\n"
                "      my_env_var: ok\n"
                "    steps:\n"
                "      - run: |\n"
                "          cd /tmp\n"
                "          echo \"$my_env_var\"\n"
                "          if [ \"${{ github.sha }}\" = \"abc\" ]; then echo ok; fi\n"
                "          value='two words'\n"
                "          echo $value\n"
                "      - shell: lucash {0}\n"
                "        run: |\n"
                "          function greet(name: string) { echo \"$name\"; }\n"
                "          greet hi\n"
            ),
        )
        result = self.run_action(AUDIT_SHELLCHECK="true")
        self.assertEqual(1, result.returncode, result.stdout)
        self.assertIn("::warning file=.github/workflows/sc.yml,line=13", result.stdout)
        self.assertIn("SC2086", result.stdout)
        self.assertNotIn("SC2164", result.stdout)
        self.assertNotIn("SC2154", result.stdout)
        self.assertNotIn("SC2050", result.stdout)
        self.assertIn("ShellCheck skipped: Lucash-only dialect in embedded YAML script", result.stdout)
        self.assertIn("ShellCheck checked 1", result.stdout)

    @unittest.skipUnless(shutil.which("shellcheck"), "ShellCheck not installed")
    def test_shellcheck_suppresses_constant_expr_false_positives_on_safe_expressions(self):
        self.file(
            ".github/workflows/safe-sc.yml",
            (
                "on: push\n"
                "jobs:\n"
                "  check:\n"
                "    runs-on: ubuntu-latest\n"
                "    strategy:\n"
                "      matrix:\n"
                "        os: [ubuntu-latest]\n"
                "        target: [x86_64]\n"
                "    steps:\n"
                "      - run: |\n"
                "          case \"${{ matrix.os }}\" in ubuntu*) echo ok ;; esac\n"
                "          if [ ${{ github.run_number }} -gt 5 ]; then echo ok; fi\n"
                "          if [ -n \"${{ matrix.os }}\" ]; then echo ok; fi\n"
                "          if [[ \"${{ matrix.os }}\" == ubuntu* ]]; then echo ok; fi\n"
                "          if [ \"${{ matrix.os }}\" ]; then echo ok; fi\n"
                "          for target in ${{ matrix.target }}; do echo \"$target\"; done\n"
                "          echo $(( ${{ github.run_number }} + 1 ))\n"
                "          if [[ ${{ github.run_number }} -eq 1 ]]; then echo ok; fi\n"
            ),
        )
        result = self.run_action(AUDIT_SHELLCHECK="true")
        self.assertEqual(0, result.returncode, result.stdout)

    @unittest.skipUnless(shutil.which("shellcheck"), "ShellCheck not installed")
    def test_shellcheck_keeps_unrelated_constant_warning_on_interpolated_line(self):
        self.file(
            ".github/workflows/mixed-sc.yml",
            (
                "on: push\n"
                "jobs:\n"
                "  check:\n"
                "    runs-on: ubuntu-latest\n"
                "    steps:\n"
                "      - run: |\n"
                "          echo \"${{ github.sha }}\"; if [ 1 = 2 ]; then echo bad; fi\n"
            ),
        )
        result = self.run_action(AUDIT_SHELLCHECK="true")
        self.assertEqual(1, result.returncode, result.stdout)
        self.assertIn("SC2050", result.stdout)

    @unittest.skipUnless(shutil.which("shellcheck"), "ShellCheck not installed")
    def test_shellcheck_keeps_unrelated_warning_in_nested_command_substitution(self):
        self.file(
            ".github/workflows/nested-sc.yml",
            (
                "on: push\n"
                "jobs:\n"
                "  check:\n"
                "    runs-on: ubuntu-latest\n"
                "    steps:\n"
                "      - run: |\n"
                "          echo \"${{ github.sha }} $(if [ 1 = 2 ]; then echo bad; fi)\"\n"
            ),
        )
        result = self.run_action(AUDIT_SHELLCHECK="true")
        self.assertEqual(1, result.returncode, result.stdout)
        self.assertIn("SC2050", result.stdout)

    def test_install_requires_extract_yaml_only_when_scan_yaml_enabled(self):
        fake = self.root / "fake-lsc"
        fake.write_text("#!/bin/sh\necho 'usage: lsc --ci --dialect'\n")
        fake.chmod(0o755)
        output_file = self.root / "output"
        env = os.environ | {
            "GITHUB_OUTPUT": str(output_file),
            "LSC_PATH": str(fake),
            "AUDIT_SCAN_YAML": "true",
        }
        rejected = subprocess.run([sys.executable, ACTION / "install.py"], env=env, capture_output=True, text=True)
        self.assertNotEqual(0, rejected.returncode)
        self.assertIn("does not support YAML scanning", rejected.stdout)
        env["AUDIT_SCAN_YAML"] = "false"
        accepted = subprocess.run([sys.executable, ACTION / "install.py"], env=env, capture_output=True, text=True)
        self.assertEqual(0, accepted.returncode, accepted.stdout + accepted.stderr)


if __name__ == "__main__":
    unittest.main()
