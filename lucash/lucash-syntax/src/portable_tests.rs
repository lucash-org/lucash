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
    let bash = portable::transpile(source).unwrap();
    assert_eq!(bash, source);
}

#[test]
fn declarations_and_constants_handle_limits_and_status_vars() {
    let alias = portable::transpile("type Name = string\n").unwrap();
    assert_eq!(alias, ":\n");

    let underscore_var = portable::transpile("var x: string = \"$_ok-${_also}\"\n").unwrap();
    assert!(underscore_var.contains("declare x=\"${_ok-}\"'-'\"${_also-}\""));

    for rejected in [
        "local s: string = \"${?:-0}\"\n",
        "local s: string = \"$_\"\n",
        "local s: string = \"${_}\"\n",
        "var s: string = \"$_\"\n",
        "function f(a: string = ${?:-0}) {\n  echo \"$a\"\n}\n",
        "function f(a: string = $_) {\n  echo \"$a\"\n}\n",
        "const bad: integer = 7 / 2\n",
        "const deep: number = 1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1\n",
        "const cmp: boolean = 1 < 2\n",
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
