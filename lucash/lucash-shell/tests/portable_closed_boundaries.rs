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
}
