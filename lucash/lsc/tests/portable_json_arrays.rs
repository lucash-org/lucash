//! Run erased JSON-array bindings in real Bash.

#![cfg(unix)]

#[cfg(test)]
mod tests {
    use std::process::{Command, Output};

    fn compile(source: &str) -> Output {
        use std::io::Write;
        let mut child = Command::new(assert_cmd::cargo::cargo_bin!("lsc"))
            .env_remove("LUCASH_LEVEL")
            .args(["--target", "bash", "--erase-types", "/dev/stdin"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(source.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    }

    fn run(shell: &str, source: &str, input: &str) -> Output {
        let output = compile(source);
        assert!(output.status.success(), "{output:?}");
        Command::new(shell)
            .args([
                "--noprofile",
                "--norc",
                "-c",
                &String::from_utf8(output.stdout).unwrap(),
                "test",
                input,
            ])
            .env_remove("BASH_ENV")
            .output()
            .unwrap()
    }

    #[test]
    fn required_json_array_parameters_and_dynamic_declarations() {
        let source = r#"function count(hosts: string[]): number
  ensures result >= 0
{
  printf '<%s>\n' "${hosts[@]}"
  echo "${#hosts[@]}"
}
count "$1"
declare ports: number[] = "$(echo '[80, 443]')"
echo "${ports[*]}"
"#;
        for shell in ["bash", "/bin/bash"] {
            let output = run(shell, source, r#"["a b","", "x,[]{}!", "$(printf BAD)"]"#);
            assert!(output.status.success(), "{output:?}");
            assert_eq!(
                output.stdout,
                b"<a b>\n<>\n<x,[]{}!>\n<$(printf BAD)>\n4\n80 443\n"
            );
            assert_eq!(output.stderr, b"");
        }
    }

    #[test]
    fn malformed_json_is_rejected_without_evaluating_input() {
        let source = "function count(hosts: number[]) { echo \"${hosts[*]}\"; }\ncount \"$1\"\n";
        for shell in ["bash", "/bin/bash"] {
            for input in [
                "[01]",
                "[1,]",
                "[1 2]",
                "[1,2] junk",
                "[1]declare -- hosts",
                "[a[$(printf BAD >&2)]]",
                "[1e2]",
            ] {
                let output = run(shell, source, input);
                assert_eq!(output.status.code(), Some(2), "{output:?}");
                assert_eq!(output.stdout, b"");
                assert!(!String::from_utf8_lossy(&output.stderr).contains("BAD"));
            }
            let output = run(shell, source, "[ -12, 0, 2.5 ]");
            assert!(output.status.success(), "{output:?}");
            assert_eq!(output.stdout, b"-12 0 2.5\n");
        }
    }

    #[test]
    fn array_decoder_preserves_empty_arrays_and_multiple_bindings_without_shell_evaluation() {
        let source = r#"function show(a: string[], b: number[], c: boolean[]) {
  printf '%s:%s:%s\n' "${a[0]}" "${b[0]}" "${c[0]}"
}
show "$1" '[-0.50]' '[true]'
declare items: string[] = $1
echo "${#items[@]}"
"#;
        for shell in ["bash", "/bin/bash"] {
            let output = run(shell, source, r#"["x -i injected=$(printf BAD >&2)"]"#);
            assert!(output.status.success(), "{output:?}");
            assert_eq!(
                output.stdout,
                b"x -i injected=$(printf BAD >&2):-0.50:true\n1\n"
            );
            assert_eq!(output.stderr, b"");
            let empty = run(
                shell,
                "function count(a: string[]) { echo \"${#a[@]}\"; }\ncount \"$1\"\n",
                " [ ] ",
            );
            assert!(empty.status.success(), "{empty:?}");
            assert_eq!(empty.stdout, b"0\n");
        }
    }
}
