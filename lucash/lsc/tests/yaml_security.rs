//! Security tests for embedded YAML expression injection, dangerous triggers, and bounds.

#[cfg(test)]
mod tests {
    use assert_cmd::Command;
    use std::fs;

    fn lsc(dir: &tempfile::TempDir) -> Command {
        let mut command = Command::new(assert_cmd::cargo::cargo_bin!("lsc"));
        command.current_dir(dir.path()).env_remove("LUCASH_LEVEL");
        command
    }

    fn write_workflow(dir: &tempfile::TempDir, name: &str, body: &str) -> String {
        let relative = format!(".github/workflows/{name}");
        let path = dir.path().join(&relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, body).unwrap();
        relative
    }

    #[test]
    fn script_injection_flags_untrusted_expressions_and_allows_safe_contexts() {
        let dir = tempfile::tempdir().unwrap();
        let workflow = write_workflow(
            &dir,
            "inject.yml",
            concat!(
                "name: Inject\n",
                "on: [pull_request]\n",
                "jobs:\n",
                "  check:\n",
                "    runs-on: ubuntu-latest\n",
                "    steps:\n",
                "      - run: |\n",
                "          echo \"${{ github.sha }}\"\n",
                "          echo \"${{ runner.os }}\"\n",
                "          echo \"${{ github.event.pull_request.title }}\"\n",
                "          echo '${{ inputs.tag }}'\n",
                "          echo ${{ matrix.target }}\n",
                "          echo \"${{ '}}' || github.head_ref }}\"\n",
                "          cp $unquoted /tmp\n",
            ),
        );
        let output = lsc(&dir).args(["--ci", &workflow]).assert().code(1);
        let stdout = String::from_utf8_lossy(&output.get_output().stdout);
        assert!(!stdout.contains(":8:"), "{stdout}");
        assert!(!stdout.contains(":9:"), "{stdout}");
        assert!(stdout.contains(":10:"), "{stdout}");
        assert!(stdout.contains(":11:"), "{stdout}");
        assert!(stdout.contains(":12:"), "{stdout}");
        assert!(stdout.contains(":13:"), "{stdout}");
        assert!(stdout.contains("[gha-script-injection]"), "{stdout}");
        assert!(
            stdout.contains(":14:") && stdout.contains("[unsafe-split]"),
            "{stdout}"
        );
    }

    #[test]
    fn multiline_expression_preserves_subsequent_line_numbers() {
        let dir = tempfile::tempdir().unwrap();
        let workflow = write_workflow(
            &dir,
            "multiline.yml",
            concat!(
                "name: Multiline\n",
                "on: [push]\n",
                "jobs:\n",
                "  build:\n",
                "    runs-on: ubuntu-latest\n",
                "    steps:\n",
                "      - run: |\n",
                "          echo \"${{\n",
                "            github.sha\n",
                "          }}\"\n",
                "          cp $src /tmp\n",
            ),
        );
        let output = lsc(&dir).args(["--ci", &workflow]).assert().code(1);
        let stdout = String::from_utf8_lossy(&output.get_output().stdout);
        assert!(!stdout.contains("[gha-script-injection]"), "{stdout}");
        assert!(
            stdout.contains(":11:") && stdout.contains("[unsafe-split]"),
            "{stdout}"
        );
    }

    #[test]
    fn dangerous_pull_request_target_flags_untrusted_checkout_before_run_or_local_action() {
        let dir = tempfile::tempdir().unwrap();
        let bad_prt = write_workflow(
            &dir,
            "bad-prt.yml",
            "on: pull_request_target\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v4\n        with:\n          ref: ${{ github.event.pull_request.head.sha }}\n      - run: echo building\n",
        );
        let bad_local = write_workflow(
            &dir,
            "bad-local.yml",
            "on: pull_request_target\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v4\n        with:\n          ref: ${{ github.head_ref }}\n      - uses: ./my-local-action\n",
        );
        let safe_prt = write_workflow(
            &dir,
            "safe-prt.yml",
            "on: [pull_request_target]\njobs:\n  label:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v4\n        with:\n          ref: ${{ github.base_ref }}\n      - run: echo labeling\n",
        );
        for bad in [&bad_prt, &bad_local] {
            let output = lsc(&dir).args(["--ci", bad]).assert().code(1);
            assert!(
                String::from_utf8_lossy(&output.get_output().stdout)
                    .contains("[gha-dangerous-trigger]"),
                "{bad}"
            );
        }
        lsc(&dir)
            .args(["--ci", &safe_prt])
            .assert()
            .success()
            .stdout("");
    }

    #[test]
    fn dangerous_workflow_run_flags_untrusted_artifact_download_with_run_id() {
        let dir = tempfile::tempdir().unwrap();
        let bad_wrun = write_workflow(
            &dir,
            "bad-wrun.yml",
            "on:\n  workflow_run:\n    workflows: [CI]\n    types: [completed]\njobs:\n  comment:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/download-artifact@v4\n        with:\n          run-id: ${{ github.event.workflow_run.id }}\n      - run: echo posting\n",
        );
        let output = lsc(&dir).args(["--ci", &bad_wrun]).assert().code(1);
        assert!(
            String::from_utf8_lossy(&output.get_output().stdout)
                .contains("[gha-dangerous-trigger]")
        );
        let safe_wrun = write_workflow(
            &dir,
            "safe-wrun.yml",
            "on:\n  workflow_run:\n    workflows: [CI]\n    types: [completed]\njobs:\n  comment:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/download-artifact@v4\n      - run: echo posting\n",
        );
        lsc(&dir)
            .args(["--ci", &safe_wrun])
            .assert()
            .success()
            .stdout("");
    }

    #[test]
    fn malformed_yaml_and_alias_bombs_fail_closed() {
        let dir = tempfile::tempdir().unwrap();
        let broken = write_workflow(&dir, "broken.yml", "jobs:\n  build: [unclosed\n");
        let output = lsc(&dir).args(["--ci", &broken]).assert().code(1);
        assert!(String::from_utf8_lossy(&output.get_output().stdout).contains("invalid YAML"));

        let bomb = write_workflow(
            &dir,
            "bomb.yml",
            concat!(
                "on: push\n",
                "a: &a [1, 1, 1, 1]\n",
                "b: &b [*a, *a, *a, *a]\n",
                "c: &c [*b, *b, *b, *b]\n",
                "d: &d [*c, *c, *c, *c]\n",
                "e: &e [*d, *d, *d, *d]\n",
                "f: &f [*e, *e, *e, *e]\n",
                "g: &g [*f, *f, *f, *f]\n",
                "h: &h [*g, *g, *g, *g]\n",
                "i: &i [*h, *h, *h, *h]\n",
                "jobs:\n",
                "  x:\n",
                "    runs-on: ubuntu-latest\n",
                "    steps:\n",
                "      - run: echo ok\n",
            ),
        );
        let bomb_out = lsc(&dir).args(["--ci", &bomb]).assert().code(1);
        assert!(String::from_utf8_lossy(&bomb_out.get_output().stdout).contains("YAML"));
    }

    #[test]
    fn trigger_catches_background_subshell_and_nested_script_var_checkouts() {
        let dir = tempfile::tempdir().unwrap();
        let cases = [
            (
                "bg-co.yml",
                "pull_request_target",
                "echo hi & gh pr checkout 123",
            ),
            ("sub-co.yml", "pull_request_target", "(gh pr checkout)"),
            ("sub-dl.yml", "workflow_run", "(gh run download)"),
            ("bg-dl.yml", "workflow_run", "echo hi & gh run download"),
            (
                "nested.yml",
                "pull_request_target",
                "TARGET=\"$PR_REF\"\n          out=$(git checkout \"$TARGET\")",
            ),
        ];
        for (name, trigger, run) in cases {
            let body = format!(
                "on: {trigger}\nenv:\n  PR_REF: ${{{{ github.event.pull_request.head.sha }}}}\njobs:\n  j:\n    runs-on: ubuntu-latest\n    steps:\n      - run: |\n          {run}\n"
            );
            let wf = write_workflow(&dir, name, &body);
            let out = lsc(&dir).args(["--ci", &wf]).assert().code(1);
            let text = String::from_utf8_lossy(&out.get_output().stdout);
            assert!(text.contains("[gha-dangerous-trigger]"), "{name}: {text}");
        }
        let safe = write_workflow(
            &dir,
            "safe-redir.yml",
            "on: pull_request_target\njobs:\n  j:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo ok 2>&1\n",
        );
        lsc(&dir)
            .args(["--ci", &safe])
            .assert()
            .success()
            .stdout("");
    }
}
