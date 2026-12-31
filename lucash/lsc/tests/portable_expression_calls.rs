//! Real in-process scalar effects and faithful literal lookup diagnostics.

#![cfg(unix)]

#[cfg(test)]
mod tests {
    use std::{fs, process};

    const ERASE: &[&str] = &["--target", "bash", "--erase-types"];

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

    fn run(shell: &str, script: &str) -> process::Output {
        process::Command::new(shell)
            .args(["--noprofile", "--norc", "-c", script])
            .env_remove("BASH_ENV")
            .output()
            .unwrap()
    }

    fn shells() -> Vec<&'static str> {
        let mut shells = vec!["bash"];
        if std::path::Path::new("/bin/bash").exists() {
            shells.push("/bin/bash");
        }
        shells
    }

    fn verify(source: &str, status: i32, expected: (&[u8], &[u8])) {
        let output = compile(source, ERASE);
        assert!(output.status.success(), "{output:?}");
        let script = String::from_utf8(output.stdout).unwrap();
        for shell in shells() {
            let actual = run(shell, &script);
            assert_eq!(actual.status.code(), Some(status), "{actual:?}");
            assert_eq!(actual.stdout, expected.0, "{shell}");
            assert_eq!(actual.stderr, expected.1, "{actual:?}");
        }
    }

    #[test]
    fn lazy_calls_and_join_preserve_real_effect_order() {
        let source = r#"trail=""
function mark(name: string): string {
  trail="$trail$name"
  echo "$name"
}
const choice = true ? mark("yes") : mark("no")
const joined = [mark("a"), "$(echo b)", mark("c")].join("|")
echo "$choice $joined $trail"
"#;
        verify(source, 0, (b"yes a|b|c yesac\n", b""));
        assert!(!compile(source, &["--target", "bash"]).status.success());
    }

    #[test]
    fn boolean_calls_short_circuit_without_losing_global_mutation() {
        let source = r#"count=0
function flag(name: string): boolean {
  count=$((count + 1))
  [[ $name == yes ]]
}
const left = false && flag("yes")
const right = flag("yes") || flag("no")
echo "$left $right $count"
"#;
        verify(source, 0, (b"false true 1\n", b""));
    }

    #[test]
    fn opaque_effects_and_unsafe_printf_are_not_projected() {
        for source in [
            "function f(name: string): string {\n  eval \"$name\"\n}\nconst result = f(\"a\")\n",
            "count=0\nfunction f(name: string): number {\n  count=$((count + $1))\n  echo \"$count\"\n}\nconst result = f(\"a\")\n",
            "function f(name: string): string {\n  echo \"$name\"\n}\nconst result = printf(\"%n\", [\"a\"])\n",
            "function f(name: string): string {\n  echo \"$name\"\n}\nf a\nconst result = f(\"a\")\n",
        ] {
            assert!(!compile(source, ERASE).status.success(), "{source}");
        }
    }

    #[test]
    fn type_missing_names_preserve_status_control_flow_and_flags() {
        let source = r#"set -eu
type definitely-not-a-command-123 || echo "status $?"
type 'missing%word=123' || echo "status $?"
type -t type
type -t definitely-not-a-command-123 || echo "flag status $?"
type echo
case $- in (*e*u*|*u*e*) echo flags;; esac
"#;
        verify(source, 0, (b"status 1\nstatus 1\nbuiltin\nflag status 1\necho is a shell builtin\nflags\n",
            b"type: definitely-not-a-command-123: not found\ntype: missing%word=123: not found\n"));
        verify(
            "set -e\ntype another-absent-command\necho unreachable\n",
            1,
            (b"", b"type: another-absent-command: not found\n"),
        );
        let strict = compile("type absent-name\n", &["--target", "bash"]);
        assert_eq!(strict.stdout, b"type absent-name\n");
    }

    #[test]
    fn type_function_and_alias_overrides_are_not_bypassed() {
        verify(
            "type() { printf 'function:%s\\n' \"$1\"; }\ntype absent\n",
            0,
            (b"function:absent\n", b""),
        );
        verify(
            "shopt -s expand_aliases\nalias type='printf \"alias:%s\\n\"'\ntype absent\n",
            0,
            (b"alias:absent\n", b""),
        );
    }

    #[test]
    fn opaque_dispatch_and_nonliteral_or_redirected_type_calls_stay_ordinary_bash() {
        for source in [
            "builtin() { echo override; }\ntype missing\n",
            "command eval 'builtin() { echo override; }'\ntype missing\n",
            "type \"$1\"\n",
            "type missing > /dev/null\n",
            "type missing | cat\n",
            "type -a missing\n",
        ] {
            let output = compile(source, ERASE);
            assert!(output.status.success(), "{output:?}");
            assert_eq!(output.stdout, source.as_bytes(), "{source}");
        }
    }
}
