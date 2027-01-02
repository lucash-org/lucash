//! Integration tests for embedded YAML script scanning via `lsc --ci` and `lsc --extract-yaml`.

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
    fn literal_block_maps_exact_yaml_lines_for_bash_and_lucash_errors() {
        let dir = tempfile::tempdir().unwrap();
        let workflow = write_workflow(
            &dir,
            "ci.yml",
            concat!(
                "name: CI\n",
                "on: [push]\n",
                "jobs:\n",
                "  build:\n",
                "    runs-on: ubuntu-latest\n",
                "    steps:\n",
                "      - run: |\n",
                "          echo ok\n",
                "          cp $src /tmp\n",
                "      - shell: lucash {0}\n",
                "        run: |\n",
                "          function ship(count: number) { echo \"$count\"; }\n",
                "          ship nope\n",
            ),
        );
        let output = lsc(&dir).args(["--ci", &workflow]).assert().code(1);
        let stdout = String::from_utf8_lossy(&output.get_output().stdout);
        assert!(stdout.contains(".github/workflows/ci.yml:9:"), "{stdout}");
        assert!(stdout.contains("[unsafe-split]"), "{stdout}");
        assert!(stdout.contains(".github/workflows/ci.yml:13:"), "{stdout}");
        assert!(stdout.contains("must be a number"), "{stdout}");
    }

    #[test]
    fn folded_and_single_line_scalars_report_mapped_lines() {
        let dir = tempfile::tempdir().unwrap();
        let workflow = write_workflow(
            &dir,
            "scalars.yml",
            concat!(
                "name: Scalars\n",
                "on: push\n",
                "jobs:\n",
                "  build:\n",
                "    runs-on: ubuntu-latest\n",
                "    steps:\n",
                "      - run: cp $plain /tmp\n",
                "      - run: \"cp $dq /tmp\"\n",
                "      - run: 'cp $sq /tmp'\n",
                "      - run: >\n",
                "          echo ok\n",
                "\n",
                "          cp $folded /tmp\n",
            ),
        );
        let output = lsc(&dir).args(["--ci", &workflow]).assert().code(1);
        let stdout = String::from_utf8_lossy(&output.get_output().stdout);
        assert!(stdout.contains(":7:"), "{stdout}");
        assert!(stdout.contains(":8:"), "{stdout}");
        assert!(stdout.contains(":9:"), "{stdout}");
        assert!(stdout.contains(":13:"), "{stdout}");
    }

    #[test]
    fn shell_resolution_handles_defaults_windows_and_non_shell() {
        let dir = tempfile::tempdir().unwrap();
        let workflow = write_workflow(
            &dir,
            "shells.yml",
            concat!(
                "name: Shells\n",
                "on: push\n",
                "defaults:\n",
                "  run:\n",
                "    shell: sh\n",
                "jobs:\n",
                "  win:\n",
                "    runs-on: windows-latest\n",
                "    steps:\n",
                "      - shell: pwsh\n",
                "        run: Write-Host $env:PATH\n",
                "  linux:\n",
                "    runs-on: ubuntu-latest\n",
                "    steps:\n",
                "      - shell: python\n",
                "        run: print('hi')\n",
                "      - shell: /usr/bin/env bash -e {0}\n",
                "        run: cp $src /tmp\n",
            ),
        );
        let output = lsc(&dir).args(["--ci", &workflow]).assert().code(1);
        let stdout = String::from_utf8_lossy(&output.get_output().stdout);
        assert!(stdout.contains("skipping run step"), "{stdout}");
        assert!(
            stdout.contains(":18:") && stdout.contains("[unsafe-split]"),
            "{stdout}"
        );
    }

    #[test]
    fn composite_actions_are_checked_and_node_actions_are_skipped() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("action.yml"),
            "name: Demo\nruns:\n  using: composite\n  steps:\n    - shell: bash\n      run: cp $src /tmp\n",
        )
        .unwrap();
        let comp_out = lsc(&dir).args(["--ci", "action.yml"]).assert().code(1);
        let comp_stdout = String::from_utf8_lossy(&comp_out.get_output().stdout);
        assert!(
            comp_stdout.contains("action.yml:6:") && comp_stdout.contains("[unsafe-split]"),
            "{comp_stdout}"
        );

        let node_action = dir.path().join("node/action.yml");
        fs::create_dir_all(node_action.parent().unwrap()).unwrap();
        fs::write(
            &node_action,
            "name: Node\nruns:\n  using: node20\n  main: index.js\n",
        )
        .unwrap();
        lsc(&dir)
            .args(["--ci", "node/action.yml"])
            .assert()
            .success()
            .stdout("");
    }

    #[test]
    fn strict_mode_inherits_workflow_env_and_extract_yaml_emits_json() {
        let dir = tempfile::tempdir().unwrap();
        let workflow = write_workflow(
            &dir,
            "env.yml",
            concat!(
                "name: Env\n",
                "on: push\n",
                "env:\n",
                "  GLOBAL_FLAG: yes\n",
                "jobs:\n",
                "  build:\n",
                "    runs-on: ubuntu-latest\n",
                "    env:\n",
                "      JOB_FLAG: yes\n",
                "    steps:\n",
                "      - env:\n",
                "          STEP_FLAG: yes\n",
                "        run: |\n",
                "          echo \"$GLOBAL_FLAG $JOB_FLAG $STEP_FLAG\"\n",
            ),
        );
        lsc(&dir)
            .args(["--ci", "--level", "strict", &workflow])
            .assert()
            .success()
            .stdout("");

        let extract = lsc(&dir)
            .args(["--extract-yaml", &workflow])
            .assert()
            .success();
        let json = String::from_utf8_lossy(&extract.get_output().stdout);
        assert!(json.contains("\"dialect\":\"bash\""), "{json}");
        assert!(json.contains("\"is_lucash\":false"), "{json}");
        assert!(json.contains("\"line_map\":[14]"), "{json}");
    }
}
