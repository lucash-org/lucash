//! Compare erased JSON boundaries and scalar flow with native Lucash.

#![cfg(unix)]

#[cfg(test)]
mod tests {
    use std::{fs, process};

    fn compare(source: &str, expected: &[u8]) {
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
                "--erase-types".to_owned(),
                input.to_str().unwrap().to_owned(),
            ],
            None,
            &mut emitted,
            &mut errors,
        );
        assert_eq!(compile_status, 0, "{}", String::from_utf8_lossy(&errors));
        fs::write(&output, emitted).unwrap();
        let native = run(
            assert_cmd::cargo::cargo_bin!("lucash").to_str().unwrap(),
            &input,
        );
        assert!(native.status.success(), "{native:?}");
        assert_eq!(native.stdout, expected, "{native:?}");
        assert_eq!(native.stderr, b"");
        for shell in ["bash", "/bin/bash"] {
            let actual = run(shell, &output);
            assert_eq!(actual.status, native.status, "{actual:?}");
            assert_eq!(actual.stdout, native.stdout, "{shell}");
            assert_eq!(actual.stderr, native.stderr, "{shell}");
        }
    }

    fn run(shell: &str, path: &std::path::Path) -> process::Output {
        process::Command::new(shell)
            .args(["--noprofile", "--norc"])
            .arg(path)
            .env_remove("BASH_ENV")
            .env_remove("LUCASH_LEVEL")
            .env_remove("seen")
            .current_dir(path.parent().unwrap())
            .output()
            .unwrap()
    }

    #[test]
    fn native_json_transform_and_export_agree_on_sorted_record_order_and_null() {
        let source = r#"const hosts = ["a", "b"]
const rec = { z: [2, 3], a: [1] }
const nothing = null
echo "${rec@J} ${rec[z]@J} ${hosts[99]@J} ${nothing@J}"
export hosts rec nothing
printenv hosts
printenv rec
printenv nothing
"#;
        compare(source, b"{\"a\":[1],\"z\":[2,3]} [2,3] null null\n[\"a\",\"b\"]\n{\"a\":[1],\"z\":[2,3]}\nnull\n");
    }

    #[test]
    fn native_inferred_scalar_reads_follow_the_initial_tag_and_later_assignments() {
        let source = r#"var count = 5
count=$((count - 3))
const first = count + 10
count=label
const second = count + "!"
echo "$first $second"
"#;
        compare(source, b"12 label!\n");
    }

    #[test]
    fn native_object_parameter_projection_agrees_with_literal_scalar_field_reads() {
        let source = r#"function connect(server: { host: string; port: number }) {
  echo "${server[host]}:${server[port]}"
}
connect '{"port":22,"host":"web1"}'
"#;
        compare(source, b"web1:22\n");
    }

    #[test]
    fn native_repeated_structured_locals_agree_with_field_projection() {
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
        compare(source, b"web1 web1 web1-2 2 1\ndb1 db1 db1-2 2 2\n");
    }
}
