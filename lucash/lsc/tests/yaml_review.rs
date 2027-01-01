//! Regression tests for every finding from the independent YAML review.

#[cfg(test)]
mod tests {
    use assert_cmd::Command;
    use std::{fmt::Write as _, fs, time::Instant};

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
    fn injection_runs_on_skipped_shells_and_wrapped_bash() {
        let dir = tempfile::tempdir().unwrap();
        let wf = write_workflow(
            &dir,
            "skipped.yml",
            concat!(
                "on: pull_request\n",
                "jobs:\n",
                "  win:\n",
                "    runs-on: windows-latest\n",
                "    steps:\n",
                "      - run: Write-Host \"${{ github.head_ref }}\"\n",
                "      - shell: python\n",
                "        run: print(\"${{ inputs.x }}\")\n",
                "      - shell: sudo bash {0}\n",
                "        run: cp $a /tmp\n",
            ),
        );
        let out = lsc(&dir).args(["--ci", &wf]).assert().code(1);
        let text = String::from_utf8_lossy(&out.get_output().stdout);
        assert!(
            text.contains(":6:") && text.contains("[gha-script-injection]"),
            "{text}"
        );
        assert!(
            text.contains(":8:") && text.contains("[gha-script-injection]"),
            "{text}"
        );
        assert!(
            text.contains(":10:") && text.contains("[unsafe-split]"),
            "{text}"
        );
    }

    #[test]
    fn trigger_catches_repo_case_run_checkout_and_allows_safe_base_refs() {
        let dir = tempfile::tempdir().unwrap();
        let repo_wf = write_workflow(
            &dir,
            "repo.yml",
            "on: pull_request_target\njobs:\n  j:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: Actions/Checkout@v4\n        with:\n          repository: ${{ github.event.pull_request.head.repo.full_name }}\n      - run: echo hi\n",
        );
        let cli_wf = write_workflow(
            &dir,
            "cli.yml",
            "on: pull_request_target\njobs:\n  j:\n    runs-on: ubuntu-latest\n    steps:\n      - run: gh pr checkout 123\n",
        );
        let api_wf = write_workflow(
            &dir,
            "api.yml",
            "on: workflow_run\njobs:\n  j:\n    runs-on: ubuntu-latest\n    steps:\n      - run: gh api repos/o/r/actions/artifacts/1/zip\n",
        );
        let safe_wf = write_workflow(
            &dir,
            "safe.yml",
            "on: pull_request_target\njobs:\n  j:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v4\n        with:\n          ref: ${{ github.event.pull_request.base.sha }}\n      - run: echo safe\n",
        );
        for bad in [&repo_wf, &cli_wf, &api_wf] {
            let out = lsc(&dir).args(["--ci", bad]).assert().code(1);
            assert!(
                String::from_utf8_lossy(&out.get_output().stdout)
                    .contains("[gha-dangerous-trigger]"),
                "{bad}"
            );
        }
        lsc(&dir)
            .args(["--ci", &safe_wf])
            .assert()
            .success()
            .stdout("");
    }

    #[test]
    fn flow_closer_at_parent_key_indent_parses_like_github_actions() {
        let dir = tempfile::tempdir().unwrap();
        let wf = write_workflow(
            &dir,
            "blake3.yml",
            concat!(
                "on: push\n",
                "jobs:\n",
                "  build:\n",
                "    runs-on: ubuntu-latest\n",
                "    strategy:\n",
                "      matrix:\n",
                "        include: [\n",
                "          { \"os\": \"ubuntu-latest\", \"name\": \"linux\" }\n",
                "        ]\n",
                "    steps:\n",
                "      - run: |\n",
                "          echo \"${{ matrix.os }}\"\n",
                "          cp $src /tmp\n",
            ),
        );
        let out = lsc(&dir).args(["--ci", &wf]).assert().code(1);
        let text = String::from_utf8_lossy(&out.get_output().stdout);
        assert!(!text.contains("invalid YAML"), "{text}");
        assert!(!text.contains("[gha-script-injection]"), "{text}");
        assert!(
            text.contains(":13:") && text.contains("[unsafe-split]"),
            "{text}"
        );
    }

    #[test]
    fn static_matrix_inline_ignore_and_runner_env_in_strict_mode() {
        let dir = tempfile::tempdir().unwrap();
        let wf = write_workflow(
            &dir,
            "strict.yml",
            concat!(
                "on: push\n",
                "jobs:\n",
                "  build:\n",
                "    runs-on: ubuntu-latest\n",
                "    strategy:\n",
                "      matrix:\n",
                "        target: [x86_64-unknown-linux-gnu, aarch64-apple-darwin]\n",
                "    steps:\n",
                "      - run: |\n",
                "          echo \"${{ matrix.target }}\" >> \"$GITHUB_OUTPUT\"\n",
                "          echo \"${{ env.CUSTOM }}\" # lucash-ignore[gha-script-injection]: fixed CI token\n",
                "          echo \"$RUNNER_TEMP\"\n",
            ),
        );
        lsc(&dir)
            .args(["--ci", "--level", "strict", &wf])
            .assert()
            .success()
            .stdout("");
    }

    #[test]
    fn unclosed_expressions_run_in_linear_time_and_anchor_reuse_works() {
        let dir = tempfile::tempdir().unwrap();
        let repeated = "${{ ".repeat(8_000);
        let linear_wf = write_workflow(
            &dir,
            "linear.yml",
            &format!(
                "on: push\njobs:\n  b:\n    runs-on: ubuntu-latest\n    steps:\n      - run: |\n          echo '{repeated}'\n"
            ),
        );
        let start = Instant::now();
        lsc(&dir).args(["--ci", &linear_wf]).assert().success();
        assert!(start.elapsed().as_secs() < 5);

        let mut reuse = String::from("on: push\nx-steps: &shared\n");
        for idx in 0..20 {
            let _ = writeln!(reuse, "  - run: echo step{idx}");
        }
        reuse.push_str("jobs:\n");
        for job in 0..13 {
            let _ = writeln!(
                reuse,
                "  j{job}:\n    runs-on: ubuntu-latest\n    steps: *shared"
            );
        }
        let reuse_wf = write_workflow(&dir, "reuse.yml", &reuse);
        lsc(&dir).args(["--ci", &reuse_wf]).assert().success();
    }

    #[test]
    fn lucash_in_bash_step_fails_and_container_crlf_folded_escapes_remap_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        let mismatch = write_workflow(
            &dir,
            "mismatch.yml",
            "on: push\njobs:\n  b:\n    runs-on: ubuntu-latest\n    steps:\n      - run: |\n          function greet(name: string) { echo \"$name\"; }\n",
        );
        let out = lsc(&dir).args(["--ci", &mismatch]).assert().code(1);
        assert!(String::from_utf8_lossy(&out.get_output().stdout).contains("[gha-shell-mismatch]"));

        let crlf_and_folded = write_workflow(
            &dir,
            "edge.yml",
            "on: push\r\njobs:\r\n  c:\r\n    runs-on: ubuntu-latest\r\n    container: alpine:3\r\n    steps:\r\n      - run: \"cp\\t$x /tmp\"\r\n      - run: >\r\n          cp $a /tmp\r\n\r\n          cp $a /tmp\r\n",
        );
        let edge_out = lsc(&dir).args(["--ci", &crlf_and_folded]).assert().code(1);
        let edge_text = String::from_utf8_lossy(&edge_out.get_output().stdout);
        assert!(edge_text.contains(":7:1:"), "{edge_text}");
        assert!(
            edge_text.contains(":9:1:") && edge_text.contains(":11:1:"),
            "{edge_text}"
        );
        let json = lsc(&dir)
            .args(["--extract-yaml", &crlf_and_folded])
            .assert()
            .success();
        assert!(String::from_utf8_lossy(&json.get_output().stdout).contains("\"dialect\":\"sh\""));
    }

    #[test]
    fn windows_function_and_parenthesized_guards_skip_powershell() {
        let dir = tempfile::tempdir().unwrap();
        let win_fn = write_workflow(
            &dir,
            "win-fn.yml",
            "on: push\njobs:\n  m:\n    runs-on: ${{ matrix.os }}\n    steps:\n      - if: (runner.os == 'Windows' && matrix.x)\n        run: if ($true) { Write-Host ok }\n      - if: startsWith(matrix.os, 'windows')\n        run: if ($true) { Write-Host ok }\n  p:\n    runs-on: ${{ matrix.platform }}\n    steps:\n      - if: contains(matrix.platform, 'windows')\n        run: if ($true) { Write-Host ok }\n",
        );
        let win_out = lsc(&dir).args(["--ci", &win_fn]).assert().success();
        let win_text = String::from_utf8_lossy(&win_out.get_output().stdout);
        assert_eq!(
            win_text.matches("skipping Windows-only").count(),
            3,
            "{win_text}"
        );
    }

    #[test]
    fn multiline_or_quoted_script_var_git_checkouts_respect_statement_order() {
        let dir = tempfile::tempdir().unwrap();
        for (name, run) in [
            (
                "cont.yml",
                "git fetch origin \\\n            pull/${{ github.event.number }}/head:pr\n          git checkout pr",
            ),
            (
                "or-expr.yml",
                "git checkout ${{ inputs.ref || github.event.pull_request.head.sha }}",
            ),
            (
                "script-var.yml",
                "REF=\"${{ steps.pr.outputs.sha }}\"\n          git checkout \"$REF\"",
            ),
        ] {
            let wf = write_workflow(
                &dir,
                name,
                &format!(
                    "on: pull_request_target\njobs:\n  j:\n    runs-on: ubuntu-latest\n    steps:\n      - run: |\n          {run}\n"
                ),
            );
            let out = lsc(&dir).args(["--ci", &wf]).assert().code(1);
            assert!(
                String::from_utf8_lossy(&out.get_output().stdout)
                    .contains("[gha-dangerous-trigger]"),
                "{name}"
            );
        }
        let ordered = write_workflow(
            &dir,
            "ordered.yml",
            "on: pull_request_target\njobs:\n  j:\n    runs-on: ubuntu-latest\n    steps:\n      - run: |\n          REF=main\n          git checkout \"$REF\"\n          REF=\"${{ github.event.pull_request.head.sha }}\"\n          echo \"$REF\"\n",
        );
        let ordered_out = lsc(&dir).args(["--ci", &ordered]).assert().code(1);
        let ordered_text = String::from_utf8_lossy(&ordered_out.get_output().stdout);
        assert!(
            !ordered_text.contains("[gha-dangerous-trigger]"),
            "{ordered_text}"
        );
    }
}
