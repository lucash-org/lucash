//! Portable Bash declaration status and scalar conversion regressions.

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

    #[cfg(unix)]
    #[test]
    fn erased_numeric_status_declarations_capture_status_before_the_guard() {
        let source = r#"check() {
  false && :
  local status: number = $?
  (exit 3) && :
  local again: number = "$?"
  printf '%s %s %s\n' "$status" "$again" "$1"
}
set -eu
check keep
"#;
        let result = compile(source, ERASE);
        assert!(result.status.success(), "{result:?}");
        assert!(!compile(source, &["--target", "bash"]).status.success());
        let script = String::from_utf8(result.stdout).unwrap();
        for shell in shells() {
            let run = |prefix: &str| {
                process::Command::new(shell)
                    .args([
                        "--noprofile",
                        "--norc",
                        "-c",
                        &format!("{prefix}{script}"),
                        "test.sh",
                    ])
                    .env_remove("BASH_ENV")
                    .output()
                    .unwrap()
            };
            let output = run("");
            assert!(output.status.success(), "{output:?}");
            assert_eq!(output.stdout, b"1 3 keep\n");
            let unsafe_status = run("declare -a status=(original)\n");
            assert_eq!(unsafe_status.status.code(), Some(2), "{unsafe_status:?}");
            assert_eq!(unsafe_status.stdout, b"");
            assert!(
                String::from_utf8_lossy(&unsafe_status.stderr)
                    .contains("unsupported shell attributes")
            );
        }
    }

    #[test]
    fn erased_status_initializer_cannot_shadow_a_const() {
        let shadow = r"const status = 0
check() {
  false
  local status: number = $?
}
check
";
        assert!(!compile(shadow, ERASE).status.success());
    }

    #[cfg(unix)]
    #[test]
    fn erased_numeric_declarations_trim_initial_ascii_whitespace_only() {
        let source = r#"count_lines() {
  local lines: number = $(printf '      42\r\n')
  printf '[%s]\n' "$lines"
  lines=$(printf ' 7 ')
  printf '[%s]\n' "$lines"
}
count_lines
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
            assert_eq!(result.stdout, b"[42]\n[ 7 ]\n");
        }
    }

    #[cfg(unix)]
    #[test]
    fn numeric_trim_does_not_put_a_declaration_in_an_errexit_exception() {
        let source = r#"set -e
if ! shopt -s inherit_errexit 2>/dev/null; then
  exit 0
fi
f() {
  local n: number = $(printf ' 42 '; false; printf '8')
  printf '[%s]\n' "$n"
}
f
"#;
        let result = compile(source, ERASE);
        assert!(result.status.success(), "{result:?}");
        let script = String::from_utf8(result.stdout).unwrap();
        let shell = "bash";
        let supports_inherit = process::Command::new(shell)
            .args(["--noprofile", "--norc", "-c", "shopt -s inherit_errexit"])
            .env_remove("BASH_ENV")
            .output()
            .unwrap()
            .status
            .success();
        let output = process::Command::new(shell)
            .args(["--noprofile", "--norc", "-c", &script])
            .env_remove("BASH_ENV")
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        if supports_inherit {
            assert_eq!(output.stdout, b"[42]\n");
        }
    }
}
