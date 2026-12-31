//! Unit tests for AST-level static checks in the standalone Bash target.

use crate::portable;

fn assert_rejected(cases: &[(&str, &str)]) {
    for (source, expected) in cases {
        let error = portable::transpile(source).unwrap_err();
        assert!(
            error.message.contains(expected),
            "expected `{expected}` for:\n{source}\ngot: {error}"
        );
    }
}

#[test]
fn local_declarations_cannot_shadow_top_level_or_caller_const() {
    assert_rejected(&[
        (
            "const mode: string = \"prod\"\nfunction deploy() {\n  local mode=$1\n  printf '%s\\n' \"$mode\"\n}\n",
            "local variable cannot shadow a top-level const",
        ),
        (
            "const mode: string = \"prod\"\ndeploy() {\n  local target=$1 mode=$2\n  printf '%s\\n' \"$mode\"\n}\n",
            "local variable cannot shadow a top-level const",
        ),
        (
            "const mode: string = \"prod\"\nfunction deploy(v: string) {\n  local mode: string = \"$v\"\n  printf '%s\\n' \"$mode\"\n}\n",
            "local variable cannot shadow a top-level const",
        ),
        (
            "readonly mode: string = \"prod\"\nfunction deploy(target: string) {\n  local mode=$target\n  printf '%s\\n' \"$mode\"\n}\n",
            "local variable cannot shadow a top-level const",
        ),
        (
            "function init() {\n  readonly region: string = \"us\"\n}\nfunction deploy(r: string) {\n  local region=$r\n  printf '%s\\n' \"$region\"\n}\n",
            "local variable cannot shadow a top-level const",
        ),
        (
            "const region: string = \"us\"\nfunction deploy(target: string) {\n  local region=$target; readonly stamp: string = \"v1\"\n  printf 'deploy %s %s\\n' \"$region\" \"$stamp\"\n}\n",
            "local variable cannot shadow a top-level const",
        ),
        (
            "function inner() {\n  local dir=$1\n  echo \"$dir\"\n}\nfunction outer() {\nconst dir: string = \"/tmp\"\n  inner /other\n}\n",
            "local variable cannot shadow an active caller const",
        ),
    ]);
    assert!(
        portable::transpile("readonly a: string = \"p\"; readonly b: string = \"q\"\n").is_ok()
    );
    assert!(portable::transpile("readonly a: string = \"p\"; declare y=1\n").is_ok());
}

#[test]
fn substitutions_in_loops_case_and_arithmetic_are_checked() {
    let inner = "function inner() {\nconst dir: string = \"/tmp/inner\"\necho 1\n}\n";
    for snippet in [
        "for f in $(inner); do echo \"$f\"; done",
        "for (( i = $(inner); i < 1; i++ )); do :; done",
        "case 1 in $(inner)) :;; esac",
        "(( n = $(inner) ))",
    ] {
        let source = format!(
            "{inner}function outer() {{\nconst dir: string = \"/tmp/outer\"\n{snippet}\n}}\n"
        );
        assert_rejected(&[(&source, "active caller const")]);
    }
    assert_rejected(&[(
        "function walk(n: string) {\nconst x: string = \"$n\"\ncase \"$(walk \"x$x\")\" in ok) echo ok;; esac\n}\n",
        "recursive function",
    )]);
}

#[test]
fn substitutions_in_tests_coproc_redirects_and_subscripts_are_checked() {
    assert_rejected(&[
        (
            "const hosts: string[] = [\"a\", \"b\"]\n[[ -n \"$(export hosts; printenv hosts)\" ]]\n",
            "exporting an array",
        ),
        (
            "const hosts: string[] = [\"a\", \"b\"]\ncoproc echo \"$(export hosts)\"\n",
            "exporting an array",
        ),
        (
            "const hosts: string[] = [\"a\", \"b\"]\necho hi &> \"$(export hosts)\"\n",
            "exporting an array",
        ),
        (
            "const hosts: string[] = [\"a\", \"b\"]\nm[$(export hosts)]=1\n",
            "exporting an array",
        ),
        (
            "var x: string = \"a\"\nfor y in $(x=(1 2); echo \"${x[@]}\"); do :; done\n",
            "assigning an array to a typed string variable",
        ),
    ]);
}

#[test]
fn quoted_commands_and_unparsable_substitutions_are_rejected() {
    assert_rejected(&[
        (
            "const hosts: string[] = [\"a\", \"b\"]\n\\export hosts\n",
            "exporting an array",
        ),
        (
            "const hosts: string[] = [\"a\", \"b\"]\n$'export' hosts\n",
            "exporting an array",
        ),
        (
            "const hosts: string[] = [\"a\", \"b\"]\ncommand \"export\" hosts\n",
            "exporting an array",
        ),
        (
            "function inner() {\nconst dir: string = \"/tmp/inner\"\n}\nfunction outer() {\nconst dir: string = \"/tmp/outer\"\n\"inner\"\n}\n",
            "active caller const",
        ),
        (
            "const hosts: string[] = [\"a\", \"b\"]\nx=$(if true; then export hosts; )\n",
            "command substitution could not be parsed",
        ),
    ]);
    assert!(
        portable::transpile("function g() {\nconst x: string = \"a\"\ncommand -v g\n}\n").is_ok()
    );
}

#[test]
fn typed_string_array_writes_are_rejected() {
    assert_rejected(&[
        (
            "var x: string = \"a\"\nx[1]=b\n",
            "assigning an array element to a typed string variable",
        ),
        (
            "var x: string = \"a\"\nread -ra x <<< \"1 2\"\n",
            "reading an array into a typed string variable",
        ),
        (
            "var x: string = \"a\"\nmapfile -t x < <(printf '1\\n2\\n')\n",
            "reading an array into a typed string variable",
        ),
        (
            "var x: string = \"a\"\nmapfile -dn x < <(printf '1n2n')\n",
            "reading an array into a typed string variable",
        ),
        (
            "var x: string = \"a\"\nprintf -v 'x[1]' b\n",
            "reading an array into a typed string variable",
        ),
    ]);
    assert!(portable::transpile("var x: string = \"a\"\nread -da x <<< \"1a2\"\n").is_ok());
}
