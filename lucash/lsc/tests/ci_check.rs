//! Exercise auto-audit and dialect discovery through the actual CLI.

#[cfg(test)]
mod tests {
    use assert_cmd::Command;
    use std::fs;

    fn command(dir: &tempfile::TempDir) -> Command {
        let mut cmd = Command::new(assert_cmd::cargo::cargo_bin!("lsc"));
        cmd.current_dir(dir.path()).env_remove("LUCASH_LEVEL");
        cmd
    }

    #[test]
    fn combined_check_reports_hazards_and_type_errors_without_execution() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("deploy"),
            "# typed: off\nfunction ship(name: string, count: number) {\n  cp $name /tmp\n}\nship demo nope\ntouch marker\n",
        )
        .unwrap();
        let output = command(&dir)
            .args(["--ci", "--", "deploy"])
            .assert()
            .code(1);
        let text = String::from_utf8_lossy(&output.get_output().stdout);
        assert!(text.contains("deploy:3:"), "{text}");
        assert!(text.contains("[unsafe-split]"), "{text}");
        assert!(text.contains("must be a number"), "{text}");
        assert!(!dir.path().join("marker").exists());
    }

    #[test]
    fn ordinary_bash_passes_and_unsafe_bash_fails() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("safe.sh"), "echo hello\n").unwrap();
        fs::write(dir.path().join("unsafe.sh"), "cp $src ./out\n").unwrap();
        command(&dir)
            .args(["--ci", "safe.sh"])
            .assert()
            .success()
            .stdout("");
        let output = command(&dir).args(["--ci", "unsafe.sh"]).assert().code(1);
        assert!(String::from_utf8_lossy(&output.get_output().stdout).contains("[unsafe-split]"));
    }

    #[test]
    fn classification_handles_extensionless_types_and_plain_quoted_examples() {
        let dir = tempfile::tempdir().unwrap();
        for (name, source, expected) in [
            (
                "script.sh",
                "function f(x: string) { echo \"$x\"; }\n",
                "lucash\n",
            ),
            ("script", "#!/usr/bin/env lucash\necho ok\n", "lucash\n"),
            ("types.lsh", "echo ok\n", "lucash\n"),
            ("directive.sh", "# typed: strict\necho ok\n", "lucash\n"),
            (
                "plain",
                "#!/bin/bash\ncat <<'EOF'\nconst x: string = a\nEOF\n",
                "bash\n",
            ),
        ] {
            fs::write(dir.path().join(name), source).unwrap();
            command(&dir)
                .args(["--dialect", "--", name])
                .assert()
                .success()
                .stdout(expected);
        }
    }

    #[test]
    fn rejects_conflicting_modes_and_missing_files() {
        let dir = tempfile::tempdir().unwrap();
        for args in [
            ["--ci", "--audit", "missing"],
            ["--dialect", "--verify", "missing"],
            ["--dialect", "one", "two"],
        ] {
            command(&dir).args(args).assert().code(2);
        }
        command(&dir).args(["--ci", "missing"]).assert().code(1);
    }
    #[test]
    fn checks_nonexecutable_declaration_files_as_declarations() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("tools.d.lsh"),
            "command sleep(seconds: number): boolean\n",
        )
        .unwrap();
        command(&dir)
            .args(["--ci", "tools.d.lsh"])
            .assert()
            .success()
            .stdout("");
        fs::write(dir.path().join("tools.d.lsh"), "command sleep\n").unwrap();
        command(&dir).args(["--ci", "tools.d.lsh"]).assert().code(1);
    }
}
