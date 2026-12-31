//! Regression tests for Copilot PR #68 review findings.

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
    fn unrelated_matrix_target_field_does_not_skip_bash_audit() {
        let dir = tempfile::tempdir().unwrap();
        let wf = write_workflow(
            &dir,
            "cross.yml",
            concat!(
                "on: push\n",
                "jobs:\n",
                "  build:\n",
                "    runs-on: ${{ matrix.runner }}\n",
                "    steps:\n",
                "      - if: contains(matrix.platform, 'windows')\n",
                "        run: cp $a /tmp\n",
                "      - if: runner.os == 'Windows'\n",
                "        run: if ($true) { Write-Host ok }\n",
            ),
        );
        let out = lsc(&dir).args(["--ci", &wf]).assert().code(1);
        let text = String::from_utf8_lossy(&out.get_output().stdout);
        assert!(
            text.contains(":7:") && text.contains("[unsafe-split]"),
            "{text}"
        );
        assert!(text.contains("skipping Windows-only"), "{text}");
    }

    #[test]
    fn ignore_directive_inside_expression_or_quotes_does_not_suppress_injection() {
        let dir = tempfile::tempdir().unwrap();
        let wf = write_workflow(
            &dir,
            "ignore-bypass.yml",
            concat!(
                "on: pull_request\n",
                "jobs:\n",
                "  j:\n",
                "    runs-on: ubuntu-latest\n",
                "    steps:\n",
                "      - run: |\n",
                "          echo \"${{ github.event.pull_request.title || '# lucash-ignore[gha-script-injection]: fake' }}\"\n",
                "          echo \"# lucash-ignore[gha-script-injection]: fake\" ${{ github.head_ref }}\n",
                "          echo '${{ github.head_ref }} # lucash-ignore[gha-script-injection]: fake'\n",
                "          echo \"${{ inputs.ok }}\" # lucash-ignore[gha-script-injection]: validated\n",
            ),
        );
        let out = lsc(&dir).args(["--ci", &wf]).assert().code(1);
        let text = String::from_utf8_lossy(&out.get_output().stdout);
        assert_eq!(text.lines().count(), 3, "{text}");
        assert!(
            text.contains(":7:") && text.contains(":8:") && text.contains(":9:"),
            "{text}"
        );
        assert!(!text.contains("inputs.ok"), "{text}");
    }

    #[test]
    fn script_count_budget_is_checked_before_any_analysis() {
        let dir = tempfile::tempdir().unwrap();
        let mut yaml = String::from(
            "on: pull_request_target\njobs:\n  j:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo ${{ github.head_ref }}\n",
        );
        for _ in 0..512 {
            yaml.push_str("      - run: echo ok\n");
        }
        let wf = write_workflow(&dir, "too-many.yml", &yaml);
        let out = lsc(&dir).args(["--ci", &wf]).assert().code(1);
        let text = String::from_utf8_lossy(&out.get_output().stdout);
        assert!(text.contains("maximum of 512 embedded scripts"), "{text}");
        assert_eq!(
            text.lines().count(),
            1,
            "budget must precede analysis: {text}"
        );
    }

    #[test]
    fn aliased_large_run_scalar_respects_budget_before_trigger_analysis() {
        let dir = tempfile::tempdir().unwrap();
        let payload = format!("echo {}\n", "a".repeat(2_000)).repeat(500);
        let mut yaml = format!(
            "on: pull_request_target\nx-big: &big |\n  {}\njobs:\n  j:\n    runs-on: ubuntu-latest\n    steps:\n",
            payload.trim_end().replace('\n', "\n  ")
        );
        for _ in 0..24 {
            let _ = writeln!(yaml, "      - run: *big");
        }
        let wf = write_workflow(&dir, "aliased-big.yml", &yaml);
        let start = Instant::now();
        let out = lsc(&dir).args(["--ci", &wf]).assert().code(1);
        let text = String::from_utf8_lossy(&out.get_output().stdout);
        assert!(text.contains("exceed 16 MiB"), "{text}");
        assert!(start.elapsed().as_secs() < 5);
    }

    #[test]
    fn bracket_context_access_and_git_fetch_tainted_var_trigger() {
        let dir = tempfile::tempdir().unwrap();
        let bracket = write_workflow(
            &dir,
            "bracket.yml",
            concat!(
                "on: pull_request_target\n",
                "jobs:\n",
                "  j:\n",
                "    runs-on: ubuntu-latest\n",
                "    steps:\n",
                "      - env:\n",
                "          REF: ${{ github['head_ref'] }}\n",
                "        run: git checkout \"$REF\"\n",
            ),
        );
        let fetch = write_workflow(
            &dir,
            "fetch-var.yml",
            concat!(
                "on: pull_request_target\n",
                "jobs:\n",
                "  j:\n",
                "    runs-on: ubuntu-latest\n",
                "    steps:\n",
                "      - env:\n",
                "          HEAD_REF: refs/pull/${{ github.event.number }}/head\n",
                "        run: |\n",
                "          git fetch origin \"$HEAD_REF:review\"\n",
                "          git checkout review\n",
            ),
        );
        for wf in [&bracket, &fetch] {
            let out = lsc(&dir).args(["--ci", wf]).assert().code(1);
            assert!(
                String::from_utf8_lossy(&out.get_output().stdout)
                    .contains("[gha-dangerous-trigger]"),
                "{wf}"
            );
        }
    }

    #[test]
    fn command_position_matching_catches_extra_spaces_and_ignores_comments_quotes_heredocs() {
        let dir = tempfile::tempdir().unwrap();
        let spaced = write_workflow(
            &dir,
            "spaced.yml",
            "on: pull_request_target\njobs:\n  j:\n    runs-on: ubuntu-latest\n    steps:\n      - run: gh  pr  checkout 123\n",
        );
        let spaced_out = lsc(&dir).args(["--ci", &spaced]).assert().code(1);
        assert!(
            String::from_utf8_lossy(&spaced_out.get_output().stdout)
                .contains("[gha-dangerous-trigger]")
        );

        let safe = write_workflow(
            &dir,
            "comments.yml",
            concat!(
                "on: [pull_request_target, workflow_run]\n",
                "jobs:\n",
                "  j:\n",
                "    runs-on: ubuntu-latest\n",
                "    steps:\n",
                "      - run: |\n",
                "          # gh pr checkout 123\n",
                "          # gh run download\n",
                "          echo \"gh pr checkout 123\"\n",
                "          echo \"gh run download\"\n",
                "          cat <<'EOF'\n",
                "          gh pr checkout 123\n",
                "          git checkout \"${{ github.head_ref }}\"\n",
                "          EOF\n",
            ),
        );
        let safe_out = lsc(&dir).args(["--ci", &safe]).assert().code(1);
        let safe_text = String::from_utf8_lossy(&safe_out.get_output().stdout);
        assert!(
            !safe_text.contains("[gha-dangerous-trigger]"),
            "{safe_text}"
        );
    }

    #[test]
    fn safe_env_override_clears_inherited_taint() {
        let dir = tempfile::tempdir().unwrap();
        let override_wf = write_workflow(
            &dir,
            "override.yml",
            concat!(
                "on: pull_request_target\n",
                "env:\n",
                "  REF: ${{ github.head_ref }}\n",
                "jobs:\n",
                "  j:\n",
                "    runs-on: ubuntu-latest\n",
                "    env:\n",
                "      REF: main\n",
                "    steps:\n",
                "      - run: git checkout \"$REF\"\n",
            ),
        );
        lsc(&dir)
            .args(["--ci", &override_wf])
            .assert()
            .success()
            .stdout("");
    }

    #[test]
    fn numeric_expressions_typecheck_in_lucash_steps() {
        let dir = tempfile::tempdir().unwrap();
        let numeric_wf = write_workflow(
            &dir,
            "numeric.yml",
            concat!(
                "on: push\n",
                "jobs:\n",
                "  j:\n",
                "    runs-on: ubuntu-latest\n",
                "    steps:\n",
                "      - shell: lucash {0}\n",
                "        run: |\n",
                "          function ship(n: number) {\n",
                "            echo \"$n\"\n",
                "          }\n",
                "          ship ${{ 42 }}\n",
                "          ship ${{ github.run_number }}\n",
            ),
        );
        lsc(&dir)
            .args(["--ci", &numeric_wf])
            .assert()
            .success()
            .stdout("");
    }

    #[test]
    fn executable_quoted_commands_and_substitutions_are_checked_but_literal_data_is_not() {
        let dir = tempfile::tempdir().unwrap();
        for command in [
            "\"gh\" pr checkout 123",
            "git \"checkout\" \"$REF\"",
            "printf '%s' \"$(gh pr checkout 123)\"",
            "printf '%s' $(gh pr checkout 123)",
            "echo \"$(git checkout $REF)\"",
        ] {
            let wf = write_workflow(
                &dir,
                "command.yml",
                &format!(
                    "on: pull_request_target\nenv:\n  REF: ${{{{ github.head_ref }}}}\njobs:\n  j:\n    runs-on: ubuntu-latest\n    steps:\n      - run: |\n          {command}\n"
                ),
            );
            let out = lsc(&dir).args(["--ci", &wf]).assert().code(1);
            assert!(
                String::from_utf8_lossy(&out.get_output().stdout)
                    .contains("[gha-dangerous-trigger]"),
                "{command}"
            );
        }
        let wf = write_workflow(
            &dir,
            "literal.yml",
            "on: pull_request_target\njobs:\n  j:\n    runs-on: ubuntu-latest\n    steps:\n      - run: |\n          echo '$(gh pr checkout 123)'\n          echo \"gh pr checkout 123\"\n",
        );
        lsc(&dir).args(["--ci", &wf]).assert().success().stdout("");
    }

    #[test]
    fn numeric_literals_keep_their_exact_value_during_extraction() {
        let dir = tempfile::tempdir().unwrap();
        let wf = write_workflow(
            &dir,
            "literal-number.yml",
            "on: push\njobs:\n  j:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo ${{ 42 }}\n",
        );
        let out = lsc(&dir).args(["--extract-yaml", &wf]).assert().success();
        assert!(String::from_utf8_lossy(&out.get_output().stdout).contains("echo 42"));
    }
}
