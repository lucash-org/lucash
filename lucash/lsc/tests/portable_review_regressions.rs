//! Regression tests for PR #65 code review findings: security boundaries,
//! scope invalidation, Bash 3.2/5.3 parity, and positional parameters >= 10.

#![cfg(unix)]

#[cfg(test)]
mod tests {
    use std::{fs, path::Path, process};

    const ERASE: &[&str] = &["--target", "bash", "--erase-types"];
    const STRICT: &[&str] = &["--target", "bash"];

    fn shells() -> Vec<&'static str> {
        let mut shells = vec!["bash"];
        if Path::new("/bin/bash").exists() {
            shells.push("/bin/bash");
        }
        shells
    }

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

    fn run_erased(source: &str, expected: &[u8]) {
        let compiled = compile(source, ERASE);
        assert!(compiled.status.success(), "{compiled:?}");
        let script = String::from_utf8(compiled.stdout).unwrap();
        for shell in shells() {
            let output = process::Command::new(shell)
                .args(["--noprofile", "--norc", "-c", &script])
                .env_remove("BASH_ENV")
                .output()
                .unwrap();
            assert!(output.status.success(), "{shell}: {output:?}");
            assert_eq!(output.stdout, expected, "{shell}");
            assert_eq!(output.stderr, b"", "{shell}");
        }
    }

    #[test]
    fn record_mode_rejects_printf_v_duplicate_redirects_empty_arith_for_and_command_wrappers() {
        for tail in [
            "printf '-v' 'a[$(printf BAD >&2)]' '%s' '1'\n",
            "printf ''-v'' 'a[$(printf BAD >&2)]' '%s' '1'\n",
            "printf '--' '%b' '\\x41'\n",
            "echo hi >&$(printf BAD >&2; echo 1)\n",
            "for (( ; ; )); do echo x; exit 0; done\n",
            "builtin command -p echo hi\n",
        ] {
            let source = format!("var rec = {{ a: \"1\" }}\n{tail}");
            assert!(!compile(&source, ERASE).status.success(), "{source}");
        }
    }

    #[test]
    fn const_primitives_work_in_erased_conditions_and_optional_params_fail_closed() {
        run_erased(
            "const n: number = 2\nconst flag: boolean = true\nif (n > 1 && flag) { echo ok; }\n",
            b"ok\n",
        );
        for source in [
            "function f(n?: number) {\n  if (n == 1) { echo yes; }\n}\nf\n",
            "var n: number = 2\nf() { declare '-g' n=\"bad\"; }\nf\nif (n > 1) { echo no; }\n",
            "var n: number = 2\nf() { export n=\"bad\"; }\nf\nif (n > 1) { echo no; }\n",
            "var n: number = 2\ndeclare n=\"bad\" &&\nif (n > 1) { echo no; }\n",
            "function f(n: number) { unset n && {\n  true\n}\n  if (n > 1) { echo no; }\n}\n",
        ] {
            assert!(!compile(source, ERASE).status.success(), "{source}");
        }
    }

    #[test]
    fn loops_preserve_ifs_empty_case_alternations_and_reject_shadowed_text_scopes() {
        run_erased(
            "const xs = [\"a\", \"b\", \"c\"]\nIFS=\"\"\nfor (const x of xs) {\n  printf '[%s]' \"$x\"\n}\nprintf '\\n'\n",
            b"[a][b][c]\n",
        );
        run_erased(
            "const xs = [\"a\", \"done\"]\nxs.each { |x|\n  case \"$x\" in\n    a|done|b) echo \"hit:$x\";;\n  esac\n}\n",
            b"hit:a\nhit:done\n",
        );
        for source in [
            "const hosts = [\"1\", \"2\"]\nconst nums = [1, 2]\nhosts.each { |h|\n  nums.each { |h|\n    if (h == \"1\") { echo bug; }\n  }\n}\n",
            "const hosts = [\"1\"]\nhosts.each { |h|\n  declare h: number = 1\n  if (h == \"1\") { echo bug; }\n}\n",
        ] {
            assert!(!compile(source, STRICT).status.success(), "{source}");
            assert!(!compile(source, ERASE).status.success(), "{source}");
        }
    }

    #[test]
    fn nested_and_repeated_json_arrays_and_tenth_positional_parameters_work() {
        run_erased(
            r#"function make(xs: string[]) {
  printf '["%s"]\n' "${xs[0]}"
}
function run() {
  local out: string[] = "$(make '["ok"]')"
  for v in '["a"]' '["b"]'; do
    local cur: string[] = "$v"
    printf '%s:%s\n' "${out[0]}" "${cur[0]}"
  done
}
run
"#,
            b"ok:a\nok:b\n",
        );
        run_erased(
            r#"function tenth(a1: string, a2: string, a3: string, a4: string, a5: string, a6: string, a7: string, a8: string, a9: string, xs: string[]) {
  echo "${xs[0]}"
}
tenth 1 2 3 4 5 6 7 8 9 '["ten"]'
"#,
            b"ten\n",
        );
    }

    #[test]
    fn json_array_nocasematch_guard_still_rejects_associative_array() {
        let source = r#"function f(xs: string[]) {
  echo "${xs[0]}"
}
shopt -s nocasematch
declare -A xs=([k]=v)
f '["ok"]'
"#;
        let compiled = compile(source, ERASE);
        assert!(compiled.status.success(), "{compiled:?}");
        let script = String::from_utf8(compiled.stdout).unwrap();
        let output = process::Command::new("bash")
            .args(["--noprofile", "--norc", "-c", &script])
            .env_remove("BASH_ENV")
            .output()
            .unwrap();
        let modern = process::Command::new("bash")
            .args(["--noprofile", "--norc", "-c", "declare -A t=()"])
            .output()
            .unwrap()
            .status
            .success();
        if modern {
            assert_eq!(output.status.code(), Some(2), "{output:?}");
            assert_eq!(output.stdout, b"");
        }
    }

    #[test]
    fn scalar_flow_boundary_and_prefix_reject_miscompilations() {
        for source in [
            "var x = 5\nvar y = 0\ny=$((--x))\nconst z = x + y\necho \"$x $y $z\"\n",
            "const a = [1, 2]\nexport a\nexit 0\n",
            "const a = [1, 2]\nexport a\npwd\n",
            "a=(foo # )\necho \"${a@J}\"\n",
            "const a = [1, 2]\necho hi # @J}\n",
            "var x = 1\nx=oops\nconst a: string = x\nconst b: number = x\n",
            "const s = \"42\"\nconst n: number = \"$s\"\nconst bad = n + \"x\"\n",
        ] {
            assert!(!compile(source, ERASE).status.success(), "{source}");
        }
        let compiled = compile(
            "const inline_k = { z: \"1\", a: \"2\" }.keys()\nconst rec = { z: \"1\", a: \"2\" }\nconst bound_k = rec.keys()\necho \"${inline_k[*]} | ${bound_k[*]}\"\n",
            ERASE,
        );
        assert!(compiled.status.success(), "{compiled:?}");
        let script = String::from_utf8(compiled.stdout).unwrap();
        let modern = process::Command::new("bash")
            .args([
                "--noprofile",
                "--norc",
                "-c",
                "test \"${BASH_VERSINFO[0]}\" -gt 5 || { test \"${BASH_VERSINFO[0]}\" -eq 5 && test \"${BASH_VERSINFO[1]}\" -ge 2; }",
            ])
            .output()
            .unwrap()
            .status
            .success();
        if modern {
            let output = process::Command::new("bash")
                .args(["--noprofile", "--norc", "-c", &script])
                .env_remove("BASH_ENV")
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            assert_eq!(output.stdout, b"z a | a z\n");
        }
    }

    #[test]
    fn projected_records_and_call_effects_handle_open_records_tenth_param_and_fail_closed() {
        run_erased(
            r#"show() {
  # ${r[phantom]}
  local r: Record<string, string> = '{"a":"1","extra":"2"}'
  echo "${r[a]}"
}
show
"#,
            b"1\n",
        );
        run_erased(
            r#"function show(a1: string, a2: string, a3: string, a4: string, a5: string, a6: string, a7: string, a8: string, a9: string, r: { k: string }) {
  echo "${r[k]}"
}
show 1 2 3 4 5 6 7 8 9 '{"k":"ten"}'
"#,
            b"ten\n",
        );
        run_erased(
            r#"function tenth(p1: string, p2: string, p3: string, p4: string, p5: string, p6: string, p7: string, p8: string, p9: string, p10: string): string {
  echo "$p10"
}
const out = tenth("1", "2", "3", "4", "5", "6", "7", "8", "9", "ten")
echo "$out"
"#,
            b"ten\n",
        );
        for source in [
            "function f(): string { echo first; # {\n  echo second\n}\nconst r = f()\necho \"$r\"\n",
            "function f(x: string): string {\n  echo \"$x\"\n}\nconst x = f(\"a\")\nconst y = f(\"b\")\necho \"$x $y\"\n",
            "function do(r: { k: string }) {\n  echo \"${r[k]}\"\n}\ndo '{\"k\":\"v\"}'\n",
            "function f(x: string): string {\n  case $x in esac) echo hit;; esac\n}\nconst r = f(\"esac\")\n",
            "function f(x: string): boolean {\n  [[ $x ==\u{00a0}ok ]]\n}\nconst r = f(\"ok\")\n",
        ] {
            assert!(!compile(source, ERASE).status.success(), "{source}");
        }
    }

    #[test]
    fn inline_redeclarations_piped_loops_unset_arrays_dynamic_exports_and_fd_allocs() {
        run_erased(
            "const hosts: string[] = [\"web2\", \"web1\"]\nfor (const host of hosts) {\n  echo \"$host\"\n} | sort\n(\nfor (const host of hosts) {\n  (for i in 1; do echo \"$host:$i\"; done)\n}\n)\n",
            b"web1\nweb2\nweb2:1\nweb1:1\n",
        );
        run_erased(
            "set -u\nvar xs: string[] = [\"a\"]\nunset xs\nfor (const x of xs) {\n  echo \"$x\"\n}\necho end\n",
            b"end\n",
        );
        run_erased(
            "f() { echo '[\"a\"]'; return 1; }\ng() {\n  local xs: string[] = \"$(f)\"\n  echo \"${xs[0]} rc=$?\"\n}\ng\necho after\n",
            b"a rc=0\nafter\n",
        );
        for source in [
            "const hosts = [\"1\", \"2\"]\nhosts.each { |h|\n  [ \"$h\" = 1 ] && declare h: number = 7\n  if (h == \"7\") { echo text7; }\n}\n",
            "const a = [1, 2]\nn=a\nexport \"$n\"\n",
            "var rec = { a: \"1\" }\necho x {rec[a]}>/dev/null\n",
            "var s: string = \"keep\"\necho x {s}>/dev/null\n",
        ] {
            assert!(!compile(source, ERASE).status.success(), "{source}");
        }
    }
}
