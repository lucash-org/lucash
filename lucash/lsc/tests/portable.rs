//! Black-box tests of the standalone compiler CLI and Bash execution.

#[cfg(test)]
mod tests {
    use std::{fs, io, process};

    fn compile(source: &str, flags: &[&str]) -> process::Output {
        let directory = tempfile::tempdir().unwrap();
        fs::write(directory.path().join("test.lsh"), source).unwrap();
        process::Command::new(assert_cmd::cargo::cargo_bin!("lsc"))
            .current_dir(directory.path())
            .env_remove("LUCASH_LEVEL")
            .args(["--target", "bash"])
            .args(flags)
            .arg("test.lsh")
            .output()
            .unwrap()
    }

    #[cfg(unix)]
    fn bash(script: &str, argument: &str) -> process::Output {
        process::Command::new("bash")
            .args(["--noprofile", "--norc", "-c", script, "test.sh", argument])
            .env_remove("BASH_ENV")
            .output()
            .unwrap()
    }

    struct FailingWriter;

    impl io::Write for FailingWriter {
        fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
            Err(io::Error::other("disk full"))
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn ordinary_bash_and_quoted_text_are_preserved() {
        let source =
            "cat <<'EOF'\nconst stuff: string = 'text'\nEOF\nprintf '%s\\n' 'type N = number'\n";
        let output = compile(source, &[]);
        assert!(output.status.success(), "{output:?}");
        assert_eq!(output.stdout, source.as_bytes());
    }

    #[cfg(unix)]
    #[test]
    fn default_rest_template_arrays_and_for_of_execute_in_bash() {
        let source = r#"#!/usr/bin/env lucash
function greet(name: string, place: string = home, ...extra: string[]) {
  local label: string = "$name@$place"
  printf '%s\n' "$label" "${extra[@]}"
}
const hosts: string[] = ["web one", "db *", "it's here"]
for (const host of hosts) {
  greet "$host" "" "two words" "*"
}
const version: integer = 42
var title: string = "v$version"
printf '%s\n' "$title"
"#;
        let compiled = compile(source, &[]);
        assert!(compiled.status.success(), "{compiled:?}");
        assert!(compiled.stderr.is_empty(), "{compiled:?}");
        let script = String::from_utf8(compiled.stdout).unwrap();
        assert!(script.starts_with("#!/usr/bin/env bash\n"));
        assert!(!script.contains("__lucash_"));
        let executed = bash(&script, "");
        assert!(executed.status.success(), "{executed:?}");
        assert_eq!(
            executed.stdout,
            b"web one@home\ntwo words\n*\ndb *@home\ntwo words\n*\nit's here@home\ntwo words\n*\nv42\n"
        );
    }

    #[cfg(unix)]
    #[test]
    fn string_requires_stops_the_script_even_in_a_conditional_or_shadowed_builtins() {
        let source = r#"printf() {
  builtin printf 'shadowed\n'
}
exit() {
  builtin printf 'shadowed exit\n'
}
function greet(name: string): boolean
  requires name != ""
{
  builtin printf 'Hello %s\n' "$name"
}
if greet "$1"; then
  builtin printf 'continued\n'
fi
"#;
        let compiled = compile(source, &[]);
        assert!(compiled.status.success(), "{compiled:?}");
        let script = String::from_utf8(compiled.stdout).unwrap();
        let good = bash(&script, "Lucas");
        assert_eq!(good.status.code(), Some(0));
        assert_eq!(good.stdout, b"Hello Lucas\ncontinued\n");
        let bad = bash(&script, "");
        assert_eq!(bad.status.code(), Some(2));
        assert_eq!(bad.stdout, b"");
        assert!(String::from_utf8_lossy(&bad.stderr).contains("requires"));
    }

    #[cfg(unix)]
    #[test]
    fn closed_arithmetic_uses_lucash_semantics_and_not_bash_arithmetic() {
        let source = r#"const half: number = 7 / 2
const negative: integer = -7 % 3
const wide: integer = 9223372036854775808 + 1
printf '%s\n' "$half" "$negative" "$wide"
"#;
        let output = compile(source, &[]);
        assert!(output.status.success(), "{output:?}");
        let script = String::from_utf8(output.stdout).unwrap();
        let executed = bash(&script, "");
        assert_eq!(executed.status.code(), Some(0));
        assert_eq!(executed.stdout, b"3.5\n-1\n9223372036854775809\n");
    }

    #[test]
    fn runtime_features_fail_closed_without_partial_stdout() {
        for source in [
            "echo before\nconst half: number = 7 / 0\n",
            "function count(n: number) {\n  echo \"$n\"\n}\n",
            "function f(): boolean\n  ensures result\n{\n  true\n}\n",
            "import { thing } from \"./module.lsh\"\n",
            "var values: string[] = [\"a\"]\n",
            "local count: number = 1\n",
            "declare status: string = \"$?\"\n",
            "declare status: string = \"${?:-0}\"\n",
            "declare last: string = \"$_\"\n",
            "if (true) {\n  echo hello\n}\n",
            "printf '%s' \"${value@J}\"\n",
        ] {
            let output = compile(source, &[]);
            assert_eq!(output.status.code(), Some(1), "{source}\n{output:?}");
            assert!(output.stdout.is_empty(), "{source}\n{output:?}");
            assert!(!output.stderr.is_empty(), "{source}\n{output:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn inline_typed_locals_and_trailing_comments_survive() {
        let source = "f() { local x: string = 'a b'; printf '%s\\n' \"$x\"; } # comment\nf\n";
        let output = compile(source, &[]);
        assert!(output.status.success(), "{output:?}");
        let script = String::from_utf8(output.stdout).unwrap();
        assert!(script.contains("# comment"));
        assert_eq!(bash(&script, "").stdout, b"a b\n");
    }

    #[cfg(unix)]
    #[test]
    fn attributed_names_fail_closed_instead_of_evaluating_text_as_arithmetic() {
        for declaration in [
            "const name: string = \"1+2\"",
            "declare name: string = \"1+2\"",
        ] {
            let source = format!("declare -i name=0\n{declaration}\nprintf '%s\\n' \"$name\"\n");
            let output = compile(&source, &[]);
            assert!(output.status.success(), "{output:?}");
            let script = String::from_utf8(output.stdout).unwrap();
            let executed = bash(&script, "");
            assert_eq!(executed.status.code(), Some(2), "{executed:?}");
            assert_eq!(executed.stdout, b"");
            assert!(
                String::from_utf8_lossy(&executed.stderr).contains("unsupported shell attributes")
            );
        }
    }

    #[test]
    fn type_check_failure_is_not_emitted_as_bash_even_when_directive_is_off() {
        let output = compile(
            "# typed: off\nfunction greet(name: string) {\n  echo \"$name\"\n}\ngreet\n",
            &[],
        );
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert_eq!(output.stdout, b"");
        assert!(String::from_utf8_lossy(&output.stderr).contains("argument"));
    }

    #[test]
    fn target_rejects_audit_multiple_files_and_duplicate_target() {
        for flags in [
            vec!["--audit", "--"],
            vec!["--", "second.lsh"],
            vec!["--target", "bash"],
            vec!["--target", "sh"],
        ] {
            let output = compile("echo hello\n", &flags);
            assert_eq!(output.status.code(), Some(2), "{flags:?}\n{output:?}");
            assert_eq!(output.stdout, b"");
        }
    }

    #[test]
    fn compile_reports_missing_input_and_write_errors() {
        let directory = tempfile::tempdir().unwrap();
        let missing = directory.path().join("missing.lsh");
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let status = lsc::run(
            &[
                "--target".to_owned(),
                "bash".to_owned(),
                missing.to_str().unwrap().to_owned(),
            ],
            None,
            &mut stdout,
            &mut stderr,
        );
        assert_eq!(status, 1);
        assert_eq!(stdout, b"");
        assert!(String::from_utf8_lossy(&stderr).contains("cannot read"));

        let file = directory.path().join("ok.lsh");
        fs::write(&file, "echo hi\n").unwrap();
        let mut write_errors = Vec::new();
        let write_status = lsc::run(
            &[
                "--target".to_owned(),
                "bash".to_owned(),
                file.to_str().unwrap().to_owned(),
            ],
            None,
            &mut FailingWriter,
            &mut write_errors,
        );
        assert_eq!(write_status, 1);
        assert!(String::from_utf8_lossy(&write_errors).contains("cannot write output"));
    }
}
