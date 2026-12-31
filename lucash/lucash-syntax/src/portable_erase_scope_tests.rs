//! Scope and dominance regressions for erased dynamic conditions.

use crate::portable;

#[test]
fn unrelated_and_later_annotations_do_not_type_a_condition() {
    for source in [
        "function f(n: number) { :; }\nif (n > 1) { echo no; }\n",
        "if (n > 1) { echo no; }\nvar n: number = 2\n",
        "function f(n: number) { :; }\ng() {\n local n=2\n if (n > 1) { echo no; }\n}\n",
        "if true; then\n var n: number = 2\nfi\nif (n > 1) { echo no; }\n",
    ] {
        assert!(portable::transpile_erased(source).is_err(), "{source}");
    }
}

#[test]
fn conditional_redeclarations_and_opaque_shell_scope_block_primitive_lowering() {
    for source in [
        "var n: number = 2\nif true; then\n declare n=2\nfi\nif (n > 1) { echo no; }\n",
        "function f(n: number) {\n while (n > 1) {\n  local n=2\n  break\n }\n}\n",
        "var n: number = 2\nunset n\nn=3\nif (n > 1) { echo no; }\n",
        "var n: number = 2\nf() { declare -g n=2; }\nf\nif (n > 1) { echo no; }\n",
        "var n: number = 2\nlocal \"$name\"\nif (n > 1) { echo no; }\n",
    ] {
        assert!(portable::transpile_erased(source).is_err(), "{source}");
    }
}

#[test]
fn independent_function_parameters_and_sequential_declarations_are_supported() {
    let source = "function f(n: number) {\n if (n > 1) { echo yes; }\n}\nfunction g(n: boolean) {\n if (n) { echo yes; }\n}\nf 2\ng true\n";
    assert!(portable::transpile(source).is_err());
    assert!(portable::transpile_erased(source).is_ok());
}

#[test]
fn only_initial_non_redefined_aliases_can_lower_primitive_values() {
    let source = "type Count = integer\nconst value: Count = 42\nfunction f(n: Count) { echo \"$n\"; }\nf \"$value\"\n";
    assert!(portable::transpile_erased(source).is_ok());
    assert!(portable::transpile(source).is_err());
    for rejected in [
        "echo first\ntype Count = integer\nconst n: Count = 42\n",
        "type Count = integer\ntype Count = string\nconst n: Count = 42\n",
        "type Count = integer\n$cmd 'type Count = string'\nconst n: Count = 42\n",
    ] {
        assert!(portable::transpile_erased(rejected).is_err(), "{rejected}");
    }
}

#[test]
fn text_loop_hints_follow_dominating_readonly_array_declarations() {
    let source = "echo first\nconst hosts = [\"web1\", \"web2\"]\nhosts.each { |h|\n if (h == \"web2\") { echo yes; }\n}\n";
    assert!(portable::transpile_erased(source).is_ok());
    assert!(portable::transpile(source).is_err());
    for rejected in [
        "echo before\nvar hosts = [\"web1\"]\nhosts.each { |h|\n if (h == \"web1\") { echo yes; }\n}\n",
        "echo before\nconst hosts = [1, 2]\nhosts.each { |h|\n if (h == \"1\") { echo bad; }\n}\n",
        "echo before\nconst hosts = [\"web1\"]\nhosts.each { |h|\n local h: number = 1\n if (h == \"web1\") { echo bad; }\n}\n",
        "echo before\nconst hosts = [\"web1\"]\nhosts.each { |h|\n if (h == \"web1\") { echo yes; }\n}\nif (h == \"web1\") { echo bad; }\n",
    ] {
        assert!(portable::transpile_erased(rejected).is_err(), "{rejected}");
    }
}
