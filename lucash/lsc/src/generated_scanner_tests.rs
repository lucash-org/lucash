//! Regression tests for the generated-name scanner.

use crate::check;

fn strong(body: &str) -> Vec<String> {
    check("deploy.lsh", &format!("# typed: strong\n{body}"))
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
    let messages = strong("echo \"${foo:-\"a\n# $(__lucash_type local x)\n\"}\"\n");
    assert!(
        messages.contains(&generated_error(3, 5, "__lucash_type")),
        "{messages:?}"
    );
}

#[test]
fn a_generated_name_in_an_unquoted_parameter_expansion_is_an_error() {
    let messages = strong("echo ${foo:-a\n# $(__lucash_type local x)\n}\n");
    assert!(
        messages.contains(&generated_error(3, 5, "__lucash_type")),
        "{messages:?}"
    );
}

#[test]
fn a_generated_name_in_a_backquoted_command_is_an_error() {
    let messages = strong("echo \"`echo \"a\n# $(__lucash_type local x)\nb\"`\"\n");
    assert!(
        messages.contains(&generated_error(3, 5, "__lucash_type")),
        "{messages:?}"
    );
}

#[test]
fn a_generated_name_after_an_esac_pattern_alternative_is_an_error() {
    let messages =
        strong("echo \"$(case x in foo|esac) echo \"a\n# __lucash_type x\nb\";; esac)\"\n");
    assert!(
        messages.contains(&generated_error(3, 3, "__lucash_type")),
        "{messages:?}"
    );
}

#[test]
fn a_generated_name_after_a_parenthesized_esac_pattern_is_an_error() {
    let messages = strong("echo \"$(case x in (esac) echo \"a\n# __lucash_type x\nb\";; esac)\"\n");
    assert!(
        messages.contains(&generated_error(3, 3, "__lucash_type")),
        "{messages:?}"
    );
}

#[test]
fn a_generated_name_after_time_p_case_is_an_error() {
    let messages =
        strong("echo \"$(time -p case a in a) echo \"a\n# __lucash_type x\nb\";; esac)\"\n");
    assert!(
        messages.contains(&generated_error(3, 3, "__lucash_type")),
        "{messages:?}"
    );
}

#[test]
fn a_generated_name_after_coproc_case_is_an_error() {
    let messages =
        strong("echo \"$(coproc case a in a) echo \"a\n# __lucash_type x\nb\";; esac)\"\n");
    assert!(
        messages.contains(&generated_error(3, 3, "__lucash_type")),
        "{messages:?}"
    );
}

#[test]
fn a_comment_after_an_arithmetic_bracket_is_a_comment() {
    for body in [
        "echo $[1 << 2]\n# __lucash_type is not here\n",
        "echo ${x[1<<2]}\n# __lucash_type is not here\n",
    ] {
        let messages = strong(body);
        assert!(
            !messages
                .iter()
                .any(|message| message.contains("__lucash_type")),
            "{body:?}: {messages:?}"
        );
    }
}
