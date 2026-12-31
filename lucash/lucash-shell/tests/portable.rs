//! Run the same program through Lucash and its portable Bash output.

#![cfg(unix)]

#[cfg(test)]
mod tests {
    use std::{fs, process};

    fn run(shell: &str, path: &std::path::Path, argument: &str) -> process::Output {
        process::Command::new(shell)
            .args(["--noprofile", "--norc"])
            .arg(path)
            .arg(argument)
            .env_remove("BASH_ENV")
            .env_remove("LUCASH_LEVEL")
            .current_dir(path.parent().unwrap())
            .output()
            .unwrap()
    }

    fn compare(source: &str, argument: &str, status: i32, expected: &[u8]) {
        let directory = tempfile::tempdir().unwrap();
        let input = directory.path().join("test.lsh");
        let output = directory.path().join("test.sh");
        fs::write(&input, source).unwrap();
        let mut emitted = Vec::new();
        let mut errors = Vec::new();
        let compile_status = lsc::run(
            &[
                "--target".to_owned(),
                "bash".to_owned(),
                input.to_str().unwrap().to_owned(),
            ],
            None,
            &mut emitted,
            &mut errors,
        );
        assert_eq!(compile_status, 0, "{}", String::from_utf8_lossy(&errors));
        fs::write(&output, emitted).unwrap();
        let lucash = run(
            assert_cmd::cargo::cargo_bin!("lucash").to_str().unwrap(),
            &input,
            argument,
        );
        assert_eq!(lucash.status.code(), Some(status), "{lucash:?}");
        assert_eq!(lucash.stdout, expected);
        let mut shells = vec!["bash"];
        if cfg!(target_os = "macos") && std::path::Path::new("/bin/bash").exists() {
            shells.push("/bin/bash");
        }
        for shell in shells {
            let bash = run(shell, &output, argument);
            assert_eq!(bash.status.code(), Some(status), "{shell}: {bash:?}");
            assert_eq!(bash.stdout, expected, "{shell}");
        }
    }

    #[test]
    fn portable_shell_values_and_scope_match() {
        let source = r#"#!/usr/bin/env lucash
type Label = string
const hosts: string[] = ["web one", "db *", "it's here"]
const empty: string[] = []
const half: number = 7 / 2
const wide: integer = 9223372036854775808 + 1
const flag: boolean = true
function inner(...args: string[]) {
  printf 'in:%s\n' "$@"
}
function greet(name: string, place: string = home, ...extra: string[]) {
  var label: string = "$name@$place"
  local msg: string = "$label"
  printf '%s\n' "$msg"
  inner "${extra[@]}"
}
set -u
[ "$1" = "yes" ] &&
for (const host of hosts) {
  printf 'gated:%s\n' "$host"
}
for (const item of empty) {
  printf 'none:%s\n' "$item"
}
hosts.each do |host|
  greet "$host" "" "a b" "*"
done
printf '%s\n' "$half" "$wide" "$flag"
"#;
        compare(
            source,
            "no",
            0,
            b"web one@home\nin:a b\nin:*\ndb *@home\nin:a b\nin:*\nit's here@home\nin:a b\nin:*\n3.5\n9223372036854775809\ntrue\n",
        );
    }

    #[test]
    fn rejecting_an_input_stops_both_shells() {
        let source = r#"function greet(name: string): boolean
  requires name != ""
{
  printf 'Hello %s\n' "$name"
}
if greet "$1"; then
  printf 'continued\n'
fi
printf 'after\n'
"#;
        compare(source, "Lucas", 0, b"Hello Lucas\ncontinued\nafter\n");
        compare(source, "", 2, b"");
    }
}
