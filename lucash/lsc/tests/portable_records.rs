//! Conservative associative-record lowering for the explicit erasure target.

#![cfg(unix)]

#[cfg(test)]
mod tests {
    use std::{fs, process};

    const STRICT: &[&str] = &["--target", "bash"];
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

    fn run(shell: &str, script: &str, arg: &str) -> process::Output {
        process::Command::new(shell)
            .args(["--noprofile", "--norc", "-c", script, "test.sh", arg])
            .env_remove("BASH_ENV")
            .output()
            .unwrap()
    }

    fn supports_records(shell: &str) -> bool {
        run(shell, "test \"${BASH_VERSINFO[0]}\" -gt 5 || { test \"${BASH_VERSINFO[0]}\" -eq 5 && test \"${BASH_VERSINFO[1]}\" -ge 2; }", "").status.success()
    }

    fn shells() -> Vec<&'static str> {
        let mut shells = vec!["bash"];
        if std::path::Path::new("/bin/bash").exists() {
            shells.push("/bin/bash");
        }
        shells
    }

    fn assert_record_output(source: &str, arg: &str, expected: &[u8]) {
        assert!(!compile(source, STRICT).status.success());
        let output = compile(source, ERASE);
        assert!(output.status.success(), "{output:?}");
        let script = String::from_utf8(output.stdout).unwrap();
        for shell in shells() {
            let result = run(shell, &script, arg);
            assert_shell_output(shell, &result, expected);
        }
    }

    fn assert_shell_output(shell: &str, result: &process::Output, expected: &[u8]) {
        if supports_records(shell) {
            assert!(result.status.success(), "{result:?}");
            assert_eq!(result.stdout, expected);
            assert_eq!(result.stderr, b"");
        } else {
            assert_eq!(result.status.code(), Some(2), "{result:?}");
            assert_eq!(result.stdout, b"");
            assert!(String::from_utf8_lossy(&result.stderr).contains("Bash 5.2"));
        }
    }

    #[test]
    fn literal_readonly_records_keep_nested_json_and_prefix_values() {
        let source = r#"const ports: number[] = [80, 443]
const sum = ports.reduce((total, port) => total + port)
const lookup: Record<string, number[]> = { web: [80, 443] }
const first = lookup.web[0] + 1
const server = { name: "web1", role: "app" }
const name = server.name
const nothing = null?.name.length
printf '%s %s %s [%s] %s\n' "$sum" "$first" "$name" "$nothing" "${lookup[web]}"
"#;
        assert_record_output(source, "", b"523 81 web1 [] [80,443]\n");
    }

    #[test]
    fn mutable_record_lookup_never_evaluates_stored_key_text() {
        let source = r#"var ports: Record<string, number> = { web1: 8080, web2: 8081, db1: 5432 }
host=$1
printf '%s:%s\n' "${ports[$host]}" "${#ports[@]}"
ports[web1]=9000
printf '%s\n' "${ports[web1]}"
"#;
        assert_record_output(source, "web2", b"8081:3\n9000\n");
        assert_record_output(source, "$(printf BAD >&2)", b":3\n9000\n");
    }

    #[test]
    fn record_literal_json_and_initial_integer_aliases_are_supported() {
        let json = r#"declare server: { host: string; port?: number } = '{"host": "web1", "port": 8080}'
echo "${server[host]}:${server[port]}"
"#;
        assert_record_output(json, "", b"web1:8080\n");
        let integer = r#"# typed: strong
type Count = integer
const days: Count[] = [1, 2, -3]
const bounds: { lo: integer; hi: integer } = { lo: -170141183460469231731687303715884105728, hi: 170141183460469231731687303715884105727 }
const third: number = days[2]
const line: string = "${bounds.lo} ${bounds.hi} ${third}"
echo "$line"
"#;
        assert_record_output(integer, "", b"-170141183460469231731687303715884105728 170141183460469231731687303715884105727 -3\n");
    }

    #[test]
    fn closed_nested_record_iteration_after_proven_output_only_loop() {
        let source = r#"const groups = [["a", "b"], ["c"]]
groups[0].each { |item| echo "host $item" }
const ports: Record<string, number[]> = { web: [80, 443] }
ports["web"].each do |port|
  echo "port $port"
done
"#;
        let output = compile(source, ERASE);
        assert!(output.status.success(), "{output:?}");
        let script = String::from_utf8(output.stdout).unwrap();
        for shell in shells() {
            let result = run(shell, &script, "");
            if supports_records(shell) {
                assert_eq!(result.stdout, b"host a\nhost b\nport 80\nport 443\n");
                assert!(result.status.success(), "{result:?}");
                assert_eq!(result.stderr, b"");
            } else {
                assert_eq!(result.stdout, b"host a\nhost b\n");
                assert_eq!(result.status.code(), Some(2));
                assert!(String::from_utf8_lossy(&result.stderr).contains("Bash 5.2"));
            }
        }
    }

    #[test]
    fn record_iteration_never_uses_forward_or_effectful_bindings() {
        for source in [
            "const groups = [[\"a\"]]\ngroups[0].each { |h| echo $h; false }\nconst rec = { a: 1 }\n",
            "const groups = [[\"a\"]]\ngroups[0].each { |h| echo $(printf effect) }\nconst rec = { a: 1 }\n",
            "const groups = [[\"a\"]]\ngroups[0].each { |rec| echo $rec }\nconst rec = { a: 1 }\n",
            "const groups = [[\"a\"]]\nconst rec = { a: 1 }\ngroups[0].each { |h| for h in \"$1\"; do echo $h; done }\n",
        ] {
            assert!(!compile(source, ERASE).status.success(), "{source}");
        }
    }

    #[test]
    fn records_reject_arithmetic_indirection_rebinding_or_unproved_lifetimes() {
        for tail in [
            "echo \"$((rec[a]))\"\n",
            "echo \"$[rec[a]]\"\n",
            "echo \"$(echo $((rec[a])))\"\n",
            "(( rec[a] = 3 ))\n",
            "rec[$key]=2\n",
            "declare -a rec=(1 2)\n",
            "unset rec\n",
            "eval 'rec=1'\n",
            "printf -v 'rec[$key]' '%s' 4\n",
            "printf '%n' 'rec[$key]'\n",
            "echo \"${rec[@]}\"\n",
            "echo \"${!rec[@]}\"\n",
            "echo \"${!key}\"\n",
            "echo \"${rec[$(printf bad)]}\"\n",
            "echo \"${other[$key]}\"\n",
            "for rec in a b; do echo x; done\n",
            "helper() { echo x; }; helper\n",
        ] {
            let source = format!("var rec = {{ a: 1 }}\n{tail}");
            assert!(!compile(&source, ERASE).status.success(), "{source}");
        }
        for source in [
            "if false; then\nvar rec = { a: 1 }\nfi\necho \"${rec[$key]}\"\n",
            "echo before\nvar rec = { a: 1 }\n",
            "const rec = { \"$(printf bad)\": 1 }\n",
            "const rec = { a: 1, a: 2 }\n",
        ] {
            assert!(!compile(source, ERASE).status.success(), "{source}");
        }
    }
}
