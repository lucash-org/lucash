//! Unit tests for the standalone Bash portable target.

use crate::portable::{self, Error};

#[test]
fn shebang_handling_rewrites_standard_and_preserves_bash() {
    let standard = portable::transpile("#!/usr/bin/env lucash\necho ok\n").unwrap();
    assert_eq!(standard, "#!/usr/bin/env bash\necho ok\n");

    let bash_comment = portable::transpile("#!/usr/bin/env bash # ported from lucash\n").unwrap();
    assert_eq!(bash_comment, "#!/usr/bin/env bash # ported from lucash\n");

    for bad in [
        "#!/usr/bin/env lucash --strict\n",
        "#!/usr/bin/env -S lucash --strict\n",
        "#!/opt/custom/lucash\n",
    ] {
        let error = portable::transpile(bad).unwrap_err();
        assert_eq!(error.line, 1);
        assert!(error.to_string().contains("unsupported Lucash shebang"));
    }
}

#[test]
fn reserved_syntax_and_nul_bytes_are_rejected() {
    for source in [
        "__lucash_declare const x 'string' '\"a\"'\n",
        "printf '%s' \"${x@J}\"\n",
        "echo a\0b\n",
    ] {
        let error = portable::transpile(source).unwrap_err();
        assert_eq!(error.line, 1);
        assert!(error.message.contains("reserved"));
    }
}

#[test]
fn lucash_syntax_inside_command_substitutions_is_rejected_at_any_depth() {
    for source in [
        "out=$(\n  const target: string = \"/safe\"\n  echo \"$target\"\n)\n",
        "out=\"$(declare x: string = 'a'; echo \"$x\")\"\n",
        "out=`declare x: string = 'a'; echo \"$x\"`\n",
        "out=$(echo $(const x: string = \"a\"; echo \"$x\"))\n",
        "echo \"${x:-$(const y: string = \"a\"; echo \"$y\")}\"\n",
        "echo \"${u:-'$(const x: string = \"a\"; echo \"$x\")'}\"\n",
        "echo \"${a[$(const x: string = \"a\"; echo \"$x\")]}\"\n",
        "echo \"${#a[$(const x: string = \"a\"; echo \"$x\")]}\"\n",
        "cat <<EOF\nit's $(\nconst x: string = \"a\"\necho \"$x\"\n)\nEOF\n",
        "const hosts: string[] = [\"a\", \"b\"]\nout=$(\nhosts.each do |h|\n  echo \"$h\"\ndone\n)\n",
        "const hosts: string[] = [\"a\", \"b\"]\nout=$(\nhosts.each { |h|\n  echo \"$h\"\n}\n)\n",
    ] {
        let error = portable::transpile(source).unwrap_err();
        assert!(
            error.message.contains("command substitution"),
            "{source}\n{error}"
        );
    }

    for source in [
        "const out = \"$(const inner = 'x'; echo \"$inner\")\"\n",
        "var out: string = \"$(echo \"$(const inner = 'x')\")\"\n",
    ] {
        assert!(portable::transpile(source).is_err(), "{source}");
    }

    let quoted_heredoc = "cat <<'EOF'\nit's $(const x: string = \"a\")\nEOF\n";
    assert_eq!(portable::transpile(quoted_heredoc).unwrap(), quoted_heredoc);
}

#[test]
fn const_lifetimes_and_collisions_are_rejected_statically() {
    assert_rejected_pairs(&[
        (
            "for i in 1 2; do\nconst x: string = \"a\"\necho \"$x\"\ndone\n",
            "const inside a loop",
        ),
        (
            "const x: string = \"a\"\nconst x: string = \"b\"\n",
            "redeclaring const",
        ),
        (
            "const name: string = \"a\"\nfunction greet(name: string) {\n  echo \"$name\"\n}\n",
            "function parameter",
        ),
        (
            "const x: string = \"a\"\nfunction f() {\nconst x: string = \"b\"\n}\n",
            "top-level const",
        ),
        (
            "function rec(n: string) {\nconst x: string = \"$n\"\nrec \"$x\"\n}\n",
            "recursive function",
        ),
        (
            "function walk(n: string) {\nconst x: string = \"$n\"\necho \"$(walk \"x$x\")\"\n}\n",
            "recursive function",
        ),
        (
            "function b() {\nconst x: string = \"b\"\n}\nfunction a() {\nconst x: string = \"a\"\nb\n}\n",
            "active caller const",
        ),
        (
            "function inner() {\nconst dir: string = \"/tmp/inner\"\necho \"$dir\"\n}\nfunction outer() {\nconst dir: string = \"/tmp/outer\"\nlocal got: string = \"$(inner)\"\necho \"$got\"\n}\n",
            "active caller const",
        ),
    ]);
}

#[test]
fn array_exports_and_scalar_array_assignments_are_rejected_statically() {
    assert_rejected_pairs(&[
        (
            "const hosts: string[] = [\"a\", \"b\"]\nexport hosts\n",
            "exporting an array",
        ),
        (
            "const hosts: string[] = [\"a\", \"b\"]\nexport \"hosts\"\n",
            "exporting an array",
        ),
        (
            "const hosts: string[] = [\"a\", \"b\"]\ncommand export hosts\n",
            "exporting an array",
        ),
        (
            "const hosts: string[] = [\"a\", \"b\"]\nbuiltin export hosts\n",
            "exporting an array",
        ),
        (
            "const hosts: string[] = [\"a\", \"b\"]\nout=$(export hosts; printenv hosts)\n",
            "exporting an array",
        ),
        (
            "const hosts: string[] = [\"a\", \"b\"]\ndeclare -x hosts\n",
            "exporting an array",
        ),
        (
            "var x: string = \"a\"\nx=(1 2)\n",
            "assigning an array to a typed string variable",
        ),
    ]);
}

fn assert_rejected_pairs(cases: &[(&str, &str)]) {
    for (source, expected) in cases {
        let error = portable::transpile(source).unwrap_err();
        assert!(
            error.message.contains(expected),
            "expected `{expected}` for:\n{source}\ngot: {error}"
        );
    }
}

#[test]
fn contracts_validate_clauses_and_emit_builtin_guards() {
    let ok = portable::transpile(
        "function greet(name: string, other: string): boolean\n  requires name == other\n{\n  echo \"$name\"\n}\n",
    )
    .unwrap();
    assert!(ok.contains("builtin test \"${name}\" = \"${other}\""));
    assert!(ok.contains("builtin printf '%s\\n'"));
    assert!(ok.contains("builtin exit 2"));

    let ensures = portable::transpile(
        "function f(name: string): boolean\n  ensures result\n{\n  echo \"$name\"\n}\n",
    )
    .unwrap_err();
    assert_eq!(
        ensures,
        Error {
            line: 2,
            message: String::from("ensures requires the Lucash runtime"),
        }
    );

    let invalid = portable::transpile(
        "function f(name: string): boolean\n  requires name ==\n{\n  echo \"$name\"\n}\n",
    )
    .unwrap_err();
    assert_eq!(invalid.line, 2);
    assert!(invalid.message.contains("invalid contract expression"));

    for unsupported in [
        "function f(name: string): boolean\n  requires name < \"z\"\n{\n  echo \"$name\"\n}\n",
        "function f(...names: string[]): boolean\n  requires names != \"\"\n{\n  echo\n}\n",
        "function f(name: string): boolean\n  requires unknown != \"\"\n{\n  echo \"$name\"\n}\n",
    ] {
        let error = portable::transpile(unsupported).unwrap_err();
        assert_eq!(error.line, 2);
        assert!(error.message.contains("string equality preconditions"));
    }
}

#[test]
fn non_translating_contract_head_does_not_fail_in_guards() {
    let source = "function f(name: string): boolean\n  ensures result\necho plain\n";
    let error = portable::transpile(source).unwrap_err();
    assert!(error.message.contains("generated Bash could not be parsed"));
}

#[test]
fn declarations_loops_and_constants_handle_limits_and_status_vars() {
    let alias = portable::transpile("type Name = string\n").unwrap();
    assert_eq!(alias, ":\n");

    let underscore_var = portable::transpile("var x: string = \"$_ok-${_also}\"\n").unwrap();
    assert!(underscore_var.contains("declare x=\"${_ok-}\"'-'\"${_also-}\""));

    let loop_code = portable::transpile(
        "const xs: string[] = []\n[ \"$1\" = yes ] &&\nfor (const x of xs) {\n  echo \"$x\"\n}\n",
    )
    .unwrap();
    assert!(loop_code.contains("builtin test \"${#xs[@]}\" -gt 0"));
    assert!(loop_code.contains("{ case "));
    assert!(loop_code.contains("done; fi; }"));

    for rejected in [
        "local s: string = \"${?:-0}\"\n",
        "local s: string = \"$_\"\n",
        "local s: string = \"${_}\"\n",
        "var s: string = \"$_\"\n",
        "const bad: integer = 7 / 2\n",
        "const ctrl: string[] = [\"\x01\"]\n",
        "const del: string[] = [\"\x7f\"]\n",
        "const deep: number = 1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1\n",
        "const cmp: boolean = unknown < 2\n",
        "var n: number = 1\n",
        "const mixed = [1, \"a\"]\n",
        "function f(a: string) { local x: string = 'a'; echo \"$x\"; }\n",
        "export const x: string = \"a\"\n",
        "needs bash \">=5.0\"\n",
    ] {
        assert!(
            portable::transpile(rejected).is_err(),
            "expected rejection for:\n{rejected}"
        );
    }
}

#[test]
fn inline_typed_locals_and_unannotated_declarations_lower_cleanly() {
    let source = "f() { local a: string = 'x'; local b: string; printf '%s%s' \"$a\" \"$b\"; }\n";
    let bash = portable::transpile(source).unwrap();
    assert!(!bash.contains("__lucash_"));
    assert!(bash.contains("local a='x'"));
    assert!(bash.contains("local b"));
    assert!(bash.contains("builtin exit 2"));

    let without_newline = portable::transpile("const x: string = \"hi\"").unwrap();
    assert!(!without_newline.ends_with('\n'));
    assert!(without_newline.contains("declare -r x='hi'"));
}

#[test]
fn native_packed_calls_fail_closed_without_other_declarations() {
    for source in [
        "packed_open 1 2\n",
        "echo \"$(command packed_terms_open 3)\"\n",
        "f() { builtin packed_terms_lift_deep result fuel 1; }\n",
        "if true; then 'packed_terms_append' row 0 1; fi\n",
    ] {
        let error = portable::transpile(source).unwrap_err();
        assert!(
            error.message.contains("native packed arena"),
            "{source}: {error}"
        );
    }
    let text = "printf '%s\\n' 'packed_open'\n";
    assert_eq!(portable::transpile(text).unwrap(), text);
}

#[test]
fn prefix_folding_never_propagates_through_effects_or_mutable_state() {
    for rejected in [
        "const base = 2\necho intervening\nconst twice = base * 2\n",
        "var base: string = \"a\"\nconst suffix = base + \"b\"\n",
        "const a = [1, 2]\nconst bad = a.map(n => command_that_must_not_run(n))\n",
        "const a = [1, 2]\nconst bad = a.filter(n => 1)\n",
    ] {
        assert!(portable::transpile(rejected).is_err(), "{rejected}");
    }
}

#[test]
fn chains_are_not_folded_through_dynamic_scope() {
    for source in [
        "const hosts = [\"web1\"]\nf() {\n  hosts.filter(h => true).each { |h| echo \"$h\" }\n}\nf\n",
        "const hosts = [\"web1\"]\neval 'echo test'\nhosts.filter(h => true).each { |h| echo \"$h\" }\n",
    ] {
        assert!(portable::transpile(source).is_err(), "{source}");
    }
}

#[test]
fn dynamic_text_conditions_require_proven_text_loop_scope() {
    assert!(portable::transpile("if (host.startsWith(\"web\")) { echo hi }\n").is_err());
}
