//! Exact standalone Bash behavior for closed typed value and JSON boundaries.

#![cfg(unix)]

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

    const ERASE: &[&str] = &["--target", "bash", "--erase-types"];

    fn shells() -> Vec<&'static str> {
        let mut shells = vec!["bash"];
        if std::path::Path::new("/bin/bash").exists() {
            shells.push("/bin/bash");
        }
        shells
    }

    fn run(source: &str, expected: &[u8]) {
        let compiled = compile(source, ERASE);
        assert!(compiled.status.success(), "{compiled:?}");
        let script = String::from_utf8(compiled.stdout).unwrap();
        for shell in shells() {
            let result = process::Command::new(shell)
                .args(["--noprofile", "--norc", "-c", &script])
                .env_remove("BASH_ENV")
                .env_remove("never_bound")
                .output()
                .unwrap();
            assert!(result.status.success(), "{result:?}");
            assert_eq!(result.stdout, expected);
            assert_eq!(result.stderr, b"");
        }
    }

    #[test]
    fn inferred_values_follow_proven_straight_line_assignments() {
        run(
            r#"var count = 3
count=$((count + 5))
const next = count + 1
count=many
const label = count + "!"
echo "$next $label"
"#,
            b"9 many!\n",
        );
    }

    #[test]
    fn closed_json_transforms_preserve_literals_and_missing_elements() {
        let source = r#"const hosts = ["a", "b"]
const records = { web: [80, 443] }
var count = 3
const none = null
plain=hello
words=(a "b c")
echo "${hosts@J} ${records@J} ${count@J} ${none@J}"
echo "${plain@J} ${words@J} ${never_bound@J} ${hosts[1]@J} ${records[web]@J}"
"#;
        run(source, b"[\"a\",\"b\"] {\"web\":[80,443]} 3 null\n\"hello\" [\"a\",\"b c\"] null \"b\" [80,443]\n");
        assert!(!compile(source, &["--target", "bash"]).status.success());
    }

    #[test]
    fn export_only_collections_reach_real_child_processes_as_json() {
        let source = r#"const hosts = ["a", "b"]
const ports: Record<string, number> = { web: 80 }
words=(a b)
export hosts ports words
printenv hosts
printenv ports
printenv words || echo "no words"
sh -c 'printf "%s:%s\n" "$hosts" "$ports"'
"#;
        run(
            source,
            b"[\"a\",\"b\"]\n{\"web\":80}\nno words\n[\"a\",\"b\"]:{\"web\":80}\n",
        );
        assert!(!compile(source, &["--target", "bash"]).status.success());
    }

    #[test]
    fn missing_json_name_must_actually_be_absent() {
        let source = "echo \"${never_bound@J}\"\n";
        let compiled = compile(source, ERASE);
        assert!(compiled.status.success(), "{compiled:?}");
        let script = String::from_utf8(compiled.stdout).unwrap();
        for shell in shells() {
            let output = process::Command::new(shell)
                .args(["--noprofile", "--norc", "-c", &script])
                .env_remove("BASH_ENV")
                .env("never_bound", "$(printf BAD >&2)")
                .output()
                .unwrap();
            assert_eq!(output.status.code(), Some(2), "{output:?}");
            assert_eq!(output.stdout, b"");
            assert!(!String::from_utf8_lossy(&output.stderr).contains("BAD"));
        }
    }

    #[test]
    fn unknown_effects_never_authorize_static_json_or_arithmetic() {
        for source in [
            "var count = 3\ncount=$((count + $1))\nconst next = count + 1\n",
            "const words = [\"a\"]\nwords[1]=b\necho \"${words@J}\"\n",
            "const words = [\"a\"]\nexport words\necho \"${words[@]}\"\n",
            "const words = [\"a\"]\nexport words\neval 'echo hello'\n",
            "const text = \"a\"\necho \"${text[$(printf BAD >&2)]@J}\"\n",
            "const words = [\"a\"]\nexport words\ndeclare -p words\n",
        ] {
            assert!(!compile(source, ERASE).status.success(), "{source}");
        }
    }
}
