//! Standalone Bash projection of function-local literal record fields.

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

    fn run(source: &str, argument: &str, expected: &[u8]) {
        let output = compile(source, ERASE);
        assert!(output.status.success(), "{output:?}");
        let script = String::from_utf8(output.stdout).unwrap();
        for shell in shells() {
            let actual = process::Command::new(shell)
                .args(["--noprofile", "--norc", "-c", &script, "test", argument])
                .env_remove("BASH_ENV")
                .env_remove("seen")
                .output()
                .unwrap();
            assert!(actual.status.success(), "{actual:?}");
            assert_eq!(actual.stdout, expected, "{shell}");
            assert_eq!(actual.stderr, b"", "{actual:?}");
        }
    }

    #[test]
    fn required_object_parameters_decode_out_of_order_fields_as_data() {
        let source = r#"function connect(server: { host: string; port: number }) {
  echo "${server[host]}:${server[port]}"
}
connect "$1"
"#;
        run(
            source,
            r#"{"port": 22, "host": "$(printf BAD >&2)"}"#,
            b"$(printf BAD >&2):22\n",
        );
        assert!(!compile(source, &["--target", "bash"]).status.success());
    }

    #[test]
    fn local_json_reconstruction_replaces_arrays_and_records_each_iteration() {
        let source = r#"show() {
  local host
  for host in web1 db1; do
    local server: Record<string, string> = "{\"host\": \"$host\"}"
    local names: string[] = "[\"$host\", \"$host-2\"]"
    local seen: number = $((seen + 1))
    echo "${server[host]} ${names[0]} ${names[1]} ${#names[@]} $seen"
  done
}
show
"#;
        run(source, "", b"web1 web1 web1-2 2 1\ndb1 db1 db1-2 2 2\n");
    }

    #[test]
    fn record_projection_rejects_dynamic_keys_and_observable_storage() {
        for tail in [
            "  echo \"${obj[$key]}\"\n",
            "  echo \"${obj[@]}\"\n",
            "  echo \"$((obj[a]))\"\n",
            "  obj[a]=3\n",
            "  declare -p obj\n",
            "  eval 'echo ok'\n",
        ] {
            let source =
                format!("function f(obj: {{ a: number }}) {{\n{tail}}}\nf '{{\"a\":1}}'\n");
            assert!(!compile(&source, ERASE).status.success(), "{source}");
        }
    }

    #[test]
    fn malformed_objects_fail_closed_and_field_names_cannot_collide() {
        let source = r#"function show(obj: { a: string; a_seen: number }) {
  echo "${obj[a]}:${obj[a_seen]}"
}
show "$1"
"#;
        run(source, r#"{"a_seen": 99, "a": "ok"}"#, b"ok:99\n");
        let output = compile(source, ERASE);
        assert!(output.status.success(), "{output:?}");
        let script = String::from_utf8(output.stdout).unwrap();
        for shell in shells() {
            for input in [
                r#"{"a":"x"}"#,
                r#"{"a":"x","a":"y","a_seen":1}"#,
                r#"{"a":"x","a_seen":1,"$(printf BAD >&2)":2}"#,
                r#"{"a":"x","a_seen":"$(printf BAD >&2)"}"#,
                r#"{"a":"x","a_seen":1,}"#,
            ] {
                let actual = process::Command::new(shell)
                    .args(["--noprofile", "--norc", "-c", &script, "test", input])
                    .env_remove("BASH_ENV")
                    .output()
                    .unwrap();
                assert_eq!(actual.status.code(), Some(2), "{actual:?}");
                assert_eq!(actual.stdout, b"");
                assert!(!String::from_utf8_lossy(&actual.stderr).contains("BAD"));
            }
        }
    }

    #[test]
    fn decimal_successor_does_not_evaluate_inherited_scalar_text() {
        let source = r#"show() {
  local record: { label: string } = '{"label":"ok"}'
  local count: number = $((count + 1))
  echo "${record[label]}:$count"
}
show
"#;
        let output = compile(source, ERASE);
        assert!(output.status.success(), "{output:?}");
        let script = String::from_utf8(output.stdout).unwrap();
        for shell in shells() {
            let run = |value: &str| {
                process::Command::new(shell)
                    .args(["--noprofile", "--norc", "-c", &script])
                    .env_remove("BASH_ENV")
                    .env("count", value)
                    .output()
                    .unwrap()
            };
            let good = run("99");
            assert_eq!(good.stdout, b"ok:100\n");
            assert!(good.status.success(), "{good:?}");
            let bad = run("x[$(printf BAD >&2)]");
            assert_eq!(bad.status.code(), Some(2), "{bad:?}");
            assert_eq!(bad.stdout, b"");
            assert!(!String::from_utf8_lossy(&bad.stderr).contains("BAD"));
        }
    }

    #[test]
    fn projection_does_not_allow_builtin_shadowing_or_uninitialized_reads() {
        for source in [
            r#"function echo(obj: { a: number }) {
  echo "${obj[a]}"
}
echo '{"a":1}'
"#,
            r#"function f(obj: { a: number }) {
  local x
  echo "$x : ${obj[a]}"
}
f '{"a":1}'
"#,
        ] {
            assert!(!compile(source, ERASE).status.success(), "{source}");
        }
    }
}
