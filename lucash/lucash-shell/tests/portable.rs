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
    fn closed_values_and_conditions_match() {
        let source = r#"# typed: basic
const numbers: number[] = [1, 7 / 2, -(14 - 20)]
const nullable = null
const joined: string = "web" + "1"
const fallback = null ?? 8080
const adjective = 3 > 2 ? "large" : "small"
const flag: boolean = 3 < 20 && "web" < "web1"
const invert = !(true)
const quoted: string = "value=${2 * 21} ${1 > 2}"
echo "${numbers[*]}"
set -- "${nullable[@]}"
echo "$#"
printf '%s\n' "$joined" "$fallback" "$adjective" "$flag" "$invert" "$quoted"
if (false) { echo unreachable } else if (1 < 2) { echo branch } else { echo wrong }
if (true) {
  echo yes
}
while (false) { echo unreachable }
"#;
        compare(
            source,
            "",
            0,
            b"1 3.5 6\n0\nweb1\n8080\nlarge\ntrue\nfalse\nvalue=42 false\nbranch\nyes\n",
        );
    }

    #[test]
    fn closed_constant_guards_match() {
        let good = "function f(name: string): boolean\n  requires 2 < 3\n{\n  echo ok\n}\nf test\n";
        compare(good, "", 0, b"ok\n");
        let bad =
            "function f(name: string): boolean\n  requires 2 > 3\n{\n  echo fail\n}\nf \"$1\"\n";
        compare(bad, "test", 2, b"");
    }

    #[test]
    fn string_command_substitutions_match() {
        let source = r#"set -e
const label = "a-$(echo "b c")-d"
const nested = "$(echo "$(printf x)")"
var failed: string = "$(false)"
printf '[%s] [%s] [%s]\n' "$label" "$nested" "$failed"
count=1
const out = "$(count=2; echo "$count")"
printf '%s %s\n' "$out" "$count"
"#;
        compare(source, "", 0, b"[a-b c-d] [x] []\n2 1\n");
    }

    #[test]
    fn immutable_prefix_methods_match() {
        let source = r#"const hosts = ["web1", "web2", "db1"]
const web = hosts.filter(h => h.startsWith("web"))
const later = hosts.filter((h, index) => index >= 1 && h != "db1")
const doubled = [1, 2, 3].map(n => n * 2).join(" ")
const total = [1, 2, 3].reduce((sum, n) => sum + n, 0)
const largest = [3, 10, 2].sort().slice(-1)[0]
const has = hosts.includes("db1")
const first = hosts.find(h => h.startsWith("db"))
const parts = "web1,web2".split(",").map(h => h.toUpperCase()).join(" ")
const keys = { b: 1, a: 2 }.keys().join("+")
const clean = "  db1  ".trim().endsWith("1")
const count = hosts.length
const second = hosts[1]
printf '%s\n' "${web[*]}" "${later[*]}" "$doubled" "$total" "$largest" "$has" "$first" "$parts" "$keys" "$clean" "$count" "$second"
"#;
        compare(
            source,
            "",
            0,
            b"web1 web2\nweb2\n2 4 6\n6\n10\ntrue\ndb1\nWEB1 WEB2\nb+a\ntrue\n3\nweb2\n",
        );
    }

    #[test]
    fn text_any_unknown_and_readonly_scalars_match() {
        let source = r#"declare anything: any = "a b"
declare later: unknown = 3
readonly limit: number = 10
readonly wide: integer = 9223372036854775809
readonly ready: boolean = true
printf '%s\n' "$anything" "$later" "$limit" "$wide" "$ready"
"#;
        compare(source, "", 0, b"a b\n3\n10\n9223372036854775809\ntrue\n");
    }

    #[test]
    fn immutable_array_chains_match_nested_loop_behavior() {
        let source = r#"const hosts: string[] = ["web1", "db1", "web2"]
const ports: string[] = ["80", "443"]
hosts.filter(h => h.startsWith("web")).each { |h| echo "deploy $h" }
hosts.filter(h => h != "db1").each { |h|
  ports.filter(p => p != "80").each { |p|
    echo "$h:$p"
  }
}
hosts.filter(h => h == "missing").each { |h| echo "unreachable $h" }
hosts.filter(h => h.startsWith("db")).each do |h|
  echo "backup $h"
done
"#;
        compare(
            source,
            "",
            0,
            b"deploy web1\ndeploy web2\nweb1:443\nweb2:443\nbackup db1\n",
        );
    }

    #[test]
    fn dynamic_text_predicates_match_even_with_nocasematch() {
        let source = r#"const hosts = ["web*1", "WEB*1", "db1", "web2"]
shopt -s nocasematch
for (const host of hosts) {
  if (host.startsWith("web*") && host.endsWith("1")) {
    printf 'literal:%s\n' "$host"
  } else if (host == "db1" || host.includes("web2")) {
    printf 'other:%s\n' "$host"
  } else {
    printf 'skip:%s\n' "$host"
  }
}
"#;
        compare(
            source,
            "",
            0,
            b"literal:web*1\nskip:WEB*1\nother:db1\nother:web2\n",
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
