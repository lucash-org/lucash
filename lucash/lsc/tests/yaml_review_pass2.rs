//! Regression tests for second-pass review findings.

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
    fn dynamic_matrix_include_or_insert_disables_all_matrix_allowlist() {
        let dir = tempfile::tempdir().unwrap();
        let before = write_workflow(
            &dir,
            "before.yml",
            "on: push\njobs:\n  b:\n    runs-on: ubuntu-latest\n    strategy:\n      matrix:\n        include: ${{ fromJSON(needs.prep.outputs.extra) }}\n        os: [ubuntu-latest]\n    steps:\n      - run: echo \"${{ matrix.os }}\"\n",
        );
        let item_expr = write_workflow(
            &dir,
            "item.yml",
            "on: push\njobs:\n  b:\n    runs-on: ubuntu-latest\n    strategy:\n      matrix:\n        os: [ubuntu-latest]\n        include:\n          - ${{ fromJSON(needs.prep.outputs.extra) }}\n    steps:\n      - run: echo \"${{ matrix.os }}\"\n",
        );
        let insert_expr = write_workflow(
            &dir,
            "insert.yml",
            "on: push\njobs:\n  b:\n    runs-on: ubuntu-latest\n    strategy:\n      matrix:\n        ${{ insert }}: ${{ fromJSON(needs.prep.outputs.extra) }}\n        os: [ubuntu-latest]\n    steps:\n      - run: echo \"${{ matrix.os }}\"\n",
        );
        for wf in [&before, &item_expr, &insert_expr] {
            let out = lsc(&dir).args(["--ci", wf]).assert().code(1);
            assert!(
                String::from_utf8_lossy(&out.get_output().stdout)
                    .contains("[gha-script-injection]"),
                "{wf}"
            );
        }
    }

    #[test]
    fn quoted_trailing_close_and_many_skipped_steps_stay_linear_and_bounded() {
        let dir = tempfile::tempdir().unwrap();
        let payload = format!("{}' }}}}", "${{ ".repeat(6_000));
        let quoted_wf = write_workflow(
            &dir,
            "quoted.yml",
            &format!(
                "on: push\njobs:\n  b:\n    runs-on: ubuntu-latest\n    steps:\n      - run: |\n          # {payload}\n          echo ok\n"
            ),
        );
        let start = Instant::now();
        lsc(&dir).args(["--ci", &quoted_wf]).assert().success();
        assert!(start.elapsed().as_secs() < 5);

        let mut many =
            String::from("on: push\njobs:\n  b:\n    runs-on: ubuntu-latest\n    steps:\n");
        for idx in 0..600 {
            let _ = writeln!(many, "      - shell: python\n        run: print({idx})");
        }
        let many_wf = write_workflow(&dir, "many.yml", &many);
        let out = lsc(&dir).args(["--ci", &many_wf]).assert().code(1);
        assert!(String::from_utf8_lossy(&out.get_output().stdout).contains("512 embedded scripts"));
    }

    #[test]
    fn trigger_catches_env_checkout_case_insensitive_with_and_artifact_local_action() {
        let dir = tempfile::tempdir().unwrap();
        let env_co = write_workflow(
            &dir,
            "env-co.yml",
            "on: pull_request_target\njobs:\n  j:\n    runs-on: ubuntu-latest\n    steps:\n      - env:\n          HEAD_SHA: ${{ github.event.pull_request.head.sha }}\n        run: git checkout \"$HEAD_SHA\"\n",
        );
        let case_with = write_workflow(
            &dir,
            "case-with.yml",
            "on: pull_request_target\njobs:\n  j:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v4\n        with:\n          Ref: ${{ github.head_ref }}\n      - run: echo hi\n",
        );
        let art_local = write_workflow(
            &dir,
            "art-local.yml",
            "on: workflow_run\njobs:\n  j:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/download-artifact@v4\n        with:\n          Run-ID: ${{ github.event.workflow_run.id }}\n      - uses: ./post-process\n",
        );
        for bad in [&env_co, &case_with, &art_local] {
            let out = lsc(&dir).args(["--ci", bad]).assert().code(1);
            assert!(
                String::from_utf8_lossy(&out.get_output().stdout)
                    .contains("[gha-dangerous-trigger]"),
                "{bad}"
            );
        }
    }

    #[test]
    fn safe_current_run_id_base_repo_deep_flow_closer_and_multiline_expr() {
        let dir = tempfile::tempdir().unwrap();
        let safe_wf = write_workflow(
            &dir,
            "safe.yml",
            concat!(
                "on: [pull_request_target, workflow_run]\n",
                "jobs:\n",
                "  j:\n",
                "    runs-on: ubuntu-latest\n",
                "    strategy:\n",
                "      matrix:\n",
                "        include: [\n",
                "          { \"os\": \"ubuntu-latest\" }\n",
                "      ]\n",
                "    steps:\n",
                "      - uses: actions/checkout@v4\n",
                "        with:\n",
                "          repository: ${{ github.event.pull_request.base.repo.full_name }}\n",
                "      - uses: actions/download-artifact@v4\n",
                "        with:\n",
                "          run-id: ${{ github.run_id }}\n",
                "      - shell: sudo env X=1 bash -o errexit {0}\n",
                "        run: |\n",
                "          cp ${{\n",
                "            github.sha\n",
                "          }} /tmp\n",
            ),
        );
        lsc(&dir)
            .args(["--ci", &safe_wf])
            .assert()
            .success()
            .stdout("");
        let extract = lsc(&dir)
            .args(["--extract-yaml", &safe_wf])
            .assert()
            .success();
        let json = String::from_utf8_lossy(&extract.get_output().stdout);
        assert!(json.contains("\"dialect\":\"bash\""), "{json}");
        assert!(json.contains("\"default_errexit\":true"), "{json}");
    }
}
