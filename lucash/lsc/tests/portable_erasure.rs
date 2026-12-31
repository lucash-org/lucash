//! Exercise the opt-in CLI boundary using ordinary Bash, not script execution by lsc.

#[cfg(test)]
mod tests {
    use std::{fs, process};

    fn compile(source: &str, flags: &[&str]) -> process::Output {
        let directory = tempfile::tempdir().unwrap();
        fs::write(directory.path().join("test.lsh"), source).unwrap();
        process::Command::new(assert_cmd::cargo::cargo_bin!("lsc"))
            .current_dir(directory.path())
            .env_remove("LUCASH_LEVEL")
            .args(flags)
            .arg("test.lsh")
            .output()
            .unwrap()
    }

    #[cfg(unix)]
    fn shells() -> Vec<&'static str> {
        let mut shells = vec!["bash"];
        if std::path::Path::new("/bin/bash").exists() {
            shells.push("/bin/bash");
        }
        shells
    }

    const ERASE: &[&str] = &["--target", "bash", "--erase-types"];

    #[test]
    fn explicit_erasure_requires_bash_target_and_checks_original() {
        for flags in [&["--erase-types"][..], &["--audit", "--erase-types"][..]] {
            assert_eq!(compile("echo hello\n", flags).status.code(), Some(2));
        }
        let invalid = compile("const count: number = \"not a number\"\n", ERASE);
        assert_eq!(invalid.status.code(), Some(1), "{invalid:?}");
        assert_eq!(invalid.stdout, b"");
    }

    #[cfg(unix)]
    #[test]
    fn checked_source_can_opt_in_to_erased_contracts_and_numeric_bindings() {
        let source = r#"function greet(name: string, count: number): boolean
  requires name != ""
  ensures result
{
  local n: number = "$count"
  printf '%s:%s\n' "$name" "$n"
  true
}
greet "$1" "$2"
"#;
        assert_eq!(
            compile(source, &["--target", "bash"]).status.code(),
            Some(1)
        );
        let result = compile(source, ERASE);
        assert!(result.status.success(), "{result:?}");
        let script = String::from_utf8(result.stdout).unwrap();
        assert!(!script.contains("__lucash_"));
        for shell in shells() {
            let run = |arg: &str, n: &str| {
                process::Command::new(shell)
                    .args(["--noprofile", "--norc", "-c", &script, "test.sh", arg, n])
                    .env_remove("BASH_ENV")
                    .output()
                    .unwrap()
            };
            let valid = run("Lucas", "12");
            assert!(valid.status.success());
            assert_eq!(valid.stdout, b"Lucas:12\n");
            let invalid = run("", "not a number");
            assert!(invalid.status.success());
            assert_eq!(invalid.stdout, b":not a number\n");
        }
    }

    #[test]
    fn erasure_does_not_erase_quoted_contract_text_or_accept_native_runtime() {
        let literal = "cat <<'EOF'\nfunction f(): boolean\n  ensures result\n{\n  true\n}\nEOF\n";
        let result = compile(literal, ERASE);
        assert!(result.status.success(), "{result:?}");
        assert_eq!(result.stdout, literal.as_bytes());
        for source in [
            "packed_open integers 8\n",
            "import { thing } from \"./missing.lsh\"\n",
        ] {
            let rejected = compile(source, ERASE);
            assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
            assert_eq!(rejected.stdout, b"");
        }
    }
    #[cfg(unix)]
    #[test]
    fn erased_primitive_comparisons_short_circuit_and_never_evaluate_numeric_text() {
        let source = r#"shopt -s nocasematch
[[ old =~ (old) ]]
function f(flag: boolean, n: number) {
  if (flag || n >= 2) { echo yes; } else { echo no; }
  printf '%s\n' "${BASH_REMATCH[1]}"
}
f "$1" "$2"
"#;
        let result = compile(source, ERASE);
        assert!(result.status.success(), "{result:?}");
        let script = String::from_utf8(result.stdout).unwrap();
        for shell in shells() {
            let run = |flag: &str, n: &str| {
                process::Command::new(shell)
                    .args(["--noprofile", "--norc", "-c", &script, "test.sh", flag, n])
                    .env_remove("BASH_ENV")
                    .output()
                    .unwrap()
            };
            assert_eq!(run("true", "anything").stdout, b"yes\nold\n");
            assert_eq!(run("false", "08").stdout, b"yes\nold\n");
            assert_eq!(run("false", "-2").stdout, b"no\nold\n");
            assert_invalid_numeric_operands(run);
            assert_eq!(run("TRUE", "2").status.code(), Some(2));
        }
    }

    #[cfg(unix)]
    fn assert_invalid_numeric_operands(run: impl Fn(&str, &str) -> process::Output) {
        for n in ["1.5", "1000000000000000000", "a[$(printf INJECTED >&2)]"] {
            let rejected = run("false", n);
            assert_eq!(rejected.status.code(), Some(2), "{rejected:?}");
            assert_eq!(rejected.stdout, b"");
            assert!(!String::from_utf8_lossy(&rejected.stderr).contains("INJECTED"));
        }
    }
    #[cfg(unix)]
    #[test]
    fn erased_alias_and_typed_command_substitution_preserve_shell_arguments() {
        let source = r#"type Count = integer
const value: Count = $(printf 42)
var label: string = $(printf 'a b\nc')
function show(n: Count) {
  printf '<%s>\n' "$n" "$label"
}
show "$value"
"#;
        let output = compile(source, ERASE);
        assert!(output.status.success(), "{output:?}");
        let script = String::from_utf8(output.stdout).unwrap();
        for shell in shells() {
            let result = process::Command::new(shell)
                .args(["--noprofile", "--norc", "-c", &script, "test.sh"])
                .env_remove("BASH_ENV")
                .output()
                .unwrap();
            assert!(result.status.success(), "{result:?}");
            assert_eq!(result.stdout, b"<42>\n<a b\nc>\n");
        }
    }

    #[cfg(unix)]
    #[test]
    fn erased_nested_arrays_preserve_literal_json_and_prefix_access() {
        let source = r#"const matrix = [[1, 2], [3]]
const second = matrix[0][1] * 10
const escaped = [["a'b", "a\"b", "back\\slash"]]
printf '%s\n' "${matrix[0]}" "$second" "${escaped[0]}"
"#;
        let result = compile(source, ERASE);
        assert!(result.status.success(), "{result:?}");
        let script = String::from_utf8(result.stdout).unwrap();
        for shell in shells() {
            let output = process::Command::new(shell)
                .args(["--noprofile", "--norc", "-c", &script, "test.sh"])
                .env_remove("BASH_ENV")
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            assert_eq!(
                output.stdout,
                b"[1,2]\n20\n[\"a'b\",\"a\\\"b\",\"back\\\\slash\"]\n"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn erased_nullable_local_initializers_remain_scalar() {
        let source = r#"declare next: number | null = null
echo "[$next]"
next=5
echo "[$next]"
declare last: number | null = ""
set -- "${last[@]}"
printf '[%s] %s\n' "$last" "$#"
"#;
        let result = compile(source, ERASE);
        assert!(result.status.success(), "{result:?}");
        let script = String::from_utf8(result.stdout).unwrap();
        for shell in shells() {
            let output = process::Command::new(shell)
                .args(["--noprofile", "--norc", "-c", &script, "test.sh"])
                .env_remove("BASH_ENV")
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            assert_eq!(output.stdout, b"[]\n[5]\n[] 1\n");
        }
    }

    #[cfg(unix)]
    #[test]
    fn erased_literal_json_arrays_of_alias_types_are_checked() {
        let source = r#"type Host = "web1" | "db1"
type Hosts = Host[]
declare hosts: Hosts = '["web1", "db1"]'
printf '%s\n' "${hosts[*]}"
"#;
        let result = compile(source, ERASE);
        assert!(result.status.success(), "{result:?}");
        let script = String::from_utf8(result.stdout).unwrap();
        for shell in shells() {
            let output = process::Command::new(shell)
                .args(["--noprofile", "--norc", "-c", &script, "test.sh"])
                .env_remove("BASH_ENV")
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            assert_eq!(output.stdout, b"web1 db1\n");
        }
        for invalid in [
            "declare hosts: string[] = '[a]'\n",
            "declare hosts: string[] = '[\"$HOME\"]'\n",
            "declare hosts: number[] = '[01]'\n",
        ] {
            assert!(!compile(invalid, ERASE).status.success(), "{invalid}");
        }
    }
}
