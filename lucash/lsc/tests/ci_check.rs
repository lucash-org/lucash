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
            ("directive.sh", "# typed: strict\necho ok\n", "bash\n"),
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
    #[test]
    fn typed_declarations_count_only_in_their_lexical_scope() {
        let dir = tempfile::tempdir().unwrap();
        let good = "var total: number = 0\nfunction bump() {\n  var step: number = 1\n  local text: string = 'one'\n  step=2\n  text=two\n  total=5\n}\nbump\n";
        fs::write(dir.path().join("typed.sh"), good).unwrap();
        command(&dir)
            .args(["--ci", "typed.sh"])
            .assert()
            .success()
            .stdout("");
        let bad = "function f() {\n  var step: number = 1\n}\nfunction g() {\n  step=2\n}\n";
        fs::write(dir.path().join("typed.sh"), bad).unwrap();
        let output = command(&dir).args(["--ci", "typed.sh"]).assert().code(1);
        assert!(
            String::from_utf8_lossy(&output.get_output().stdout).contains("[missing-local] `step`")
        );
    }

    #[test]
    fn preserves_real_typed_loop_and_posix_scope_hazards() {
        let dir = tempfile::tempdir().unwrap();
        let loop_source = "function f() {\n  const xs: string[] = [\"a\"]\n  for (const x of xs) {\n    echo \"$x\"\n  }\n}\n";
        fs::write(dir.path().join("loop.lsh"), loop_source).unwrap();
        let output = command(&dir).args(["--ci", "loop.lsh"]).assert().code(1);
        assert!(
            String::from_utf8_lossy(&output.get_output().stdout).contains("[missing-local] `x`")
        );
        fs::write(
            dir.path().join("posix.sh"),
            "#!/bin/sh\nf() ( x=1; echo \"$x\"; )\nf\n",
        )
        .unwrap();
        command(&dir)
            .args(["--ci", "posix.sh"])
            .assert()
            .success()
            .stdout("");
    }

    #[test]
    fn user_written_runtime_name_does_not_suppress_scope_audit() {
        let dir = tempfile::tempdir().unwrap();
        let source = "f() { __lucash_declare var x string a file 1; x=two; }\n";
        fs::write(dir.path().join("raw.sh"), source).unwrap();
        let output = command(&dir).args(["--ci", "raw.sh"]).assert().code(1);
        assert!(
            String::from_utf8_lossy(&output.get_output().stdout).contains("[missing-local] `x`")
        );
    }
    #[cfg(unix)]
    #[test]
    fn rejects_nonregular_declaration_dependency_without_opening_it() {
        let dir = tempfile::tempdir().unwrap();
        let declarations = dir.path().join("example.d.lsh");
        fs::write(
            &declarations,
            "export function hello(name: string): boolean\n",
        )
        .unwrap();
        let target = dir.path().join("not_file");
        fs::create_dir(&target).unwrap();
        std::os::unix::fs::symlink(&target, dir.path().join("example.lsh")).unwrap();
        let output = command(&dir)
            .args(["--ci", "example.d.lsh"])
            .assert()
            .code(1);
        assert!(
            String::from_utf8_lossy(&output.get_output().stdout).contains("not a regular file")
        );
    }

    #[test]
    fn detects_actual_json_and_nested_lucash_without_marking_quoted_examples() {
        let dir = tempfile::tempdir().unwrap();
        for (source, expected) in [
            ("printf '%s' \"${name@J}\"\n", "lucash\n"),
            ("printf '%s' '${name@J}'\n", "bash\n"),
            (
                "out=$(\nconst value: string = \"a\"\necho \"$value\"\n)\n",
                "lucash\n",
            ),
            ("# typed: nonsense\necho hi\n", "bash\n"),
            ("#!/usr/bin/env bash lucash\necho hi\n", "bash\n"),
            ("#!/usr/bin/env -S lucash -e\necho hi\n", "lucash\n"),
        ] {
            fs::write(dir.path().join("example.sh"), source).unwrap();
            command(&dir)
                .args(["--dialect", "example.sh"])
                .assert()
                .success()
                .stdout(expected);
        }
    }
    #[test]
    fn unreadable_module_source_is_an_error_not_a_quiet_typecheck_pass() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("invalid.lsh"), [0xff]).unwrap();
        fs::write(
            dir.path().join("main.lsh"),
            "import { hello } from \"./invalid.lsh\"\nhello\n",
        )
        .unwrap();
        let output = command(&dir).args(["--ci", "main.lsh"]).assert().code(1);
        assert!(String::from_utf8_lossy(&output.get_output().stdout).contains("cannot import"));
    }
    #[test]
    fn typed_parameters_and_nested_declarations_are_checked_without_false_scope_errors() {
        let dir = tempfile::tempdir().unwrap();
        let good = "function f(name: string) {\n  name=other\n  echo \"$name\"\n}\nf hi\nout=$(\nfunction g() {\n  var step: number = 1\n  step=2\n}\ng\n)\n";
        fs::write(dir.path().join("typed.sh"), good).unwrap();
        command(&dir)
            .args(["--ci", "typed.sh"])
            .assert()
            .success()
            .stdout("");
        fs::write(
            dir.path().join("typed.sh"),
            good.replace("step=2", "step=wrong"),
        )
        .unwrap();
        let result = command(&dir).args(["--ci", "typed.sh"]).assert().code(1);
        assert!(String::from_utf8_lossy(&result.get_output().stdout).contains("must be a number"));
    }
}
