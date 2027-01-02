//! Regression tests for the generated-name scanner.

use crate::check;

fn strong(body: &str) -> Vec<String> {
    check("deploy.lsh", &format!("# typed: strong\n{body}"))
        .iter()
        .map(ToString::to_string)
        .collect()
}

fn scanner(body: &str) -> Vec<String> {
    crate::generated_names::check("deploy.lsh", &format!("# typed: strong\n{body}"))
        .iter()
        .map(ToString::to_string)
        .collect()
}

fn generated_error(line: usize, column: usize, name: &str) -> String {
    format!(
        "deploy.lsh:{line}:{column}: error: `{name}` belongs to the code that lucash makes; a strict or strong file cannot use it"
    )
}

#[test]
fn a_generated_name_in_a_quoted_parameter_expansion_is_an_error() {
    let messages = scanner("echo \"${foo:-\"a\n# $(__lucash_type local x)\n\"}\"\n");
    assert_eq!(messages, vec![generated_error(3, 5, "__lucash_type")]);
}

#[test]
fn a_generated_name_in_an_unquoted_parameter_expansion_is_an_error() {
    let messages = scanner("echo ${foo:-a\n# $(__lucash_type local x)\n}\n");
    assert_eq!(messages, vec![generated_error(3, 5, "__lucash_type")]);
}

#[test]
fn a_generated_name_in_a_backquoted_command_is_an_error() {
    let messages = scanner("echo \"`echo \"a\n# $(__lucash_type local x)\nb\"`\"\n");
    assert_eq!(messages, vec![generated_error(3, 5, "__lucash_type")]);
}

#[test]
fn a_generated_name_after_an_esac_pattern_alternative_is_an_error() {
    let messages =
        scanner("echo \"$(case x in foo|esac) echo \"a\n# __lucash_type x\nb\";; esac)\"\n");
    assert_eq!(messages, vec![generated_error(3, 3, "__lucash_type")]);
}

#[test]
fn a_generated_name_after_a_parenthesized_esac_pattern_is_an_error() {
    let messages =
        scanner("echo \"$(case x in (esac) echo \"a\n# __lucash_type x\nb\";; esac)\"\n");
    assert_eq!(messages, vec![generated_error(3, 3, "__lucash_type")]);
}

#[test]
fn a_generated_name_after_an_escaped_pattern_alternative_is_an_error() {
    let messages = scanner(
        "echo \"$(case esac in \\a|esac) echo \"\n# $(__lucash_type local x)\";; esac)\"\n",
    );
    assert_eq!(messages, vec![generated_error(3, 5, "__lucash_type")]);
}

#[test]
fn a_generated_name_after_time_p_case_is_an_error() {
    let messages =
        scanner("echo \"$(time -p case a in a) echo \"a\n# __lucash_type x\nb\";; esac)\"\n");
    assert_eq!(messages, vec![generated_error(3, 3, "__lucash_type")]);
}

#[test]
fn a_generated_name_after_coproc_case_is_an_error() {
    let messages =
        scanner("echo \"$(coproc case a in a) echo \"a\n# __lucash_type x\nb\";; esac)\"\n");
    assert_eq!(messages, vec![generated_error(3, 3, "__lucash_type")]);
}

#[test]
fn a_case_pattern_alternative_named_esac_is_clean() {
    assert_eq!(
        strong("echo \"$(case x in foo|esac) echo hi;; esac)\"\n"),
        Vec::<String>::new()
    );
    assert_eq!(
        strong("echo \"$(case x in \\a|esac) echo hi;; esac)\"\n"),
        Vec::<String>::new()
    );
}

#[test]
fn a_comment_after_an_arithmetic_bracket_is_a_comment() {
    for body in [
        "echo $[1 << 2]\n# __lucash_type is not here\n",
        "echo ${x[1<<2]}\n# __lucash_type is not here\n",
        "array=(1 2 3 4 5)\narray[1<<2]=x\n# __lucash_type is not here\n",
        "echo $[a[1]<<2]\n# __lucash_type is not here\n",
    ] {
        assert_eq!(scanner(body), Vec::<String>::new(), "{body:?}");
    }
}
