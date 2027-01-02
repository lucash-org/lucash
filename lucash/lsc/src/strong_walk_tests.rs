//! Tests of the walk through `builtin`, `command`, and `exec`, and of the
//! generated name check at line ends.

use crate::check;

fn messages(source: &str) -> Vec<String> {
    check("deploy.lsh", source)
        .iter()
        .map(ToString::to_string)
        .collect()
}

fn strong(body: &str) -> Vec<String> {
    messages(&format!("# typed: strong\n{body}"))
}

fn expansion_error(line: usize, column: usize, name: &str) -> String {
    format!(
        "deploy.lsh:{line}:{column}: error: the command name `{name}` comes from an expansion; use a fixed name"
    )
}

fn generated_error(line: usize, column: usize, name: &str) -> String {
    format!(
        "deploy.lsh:{line}:{column}: error: `{name}` belongs to the code that lucash makes; a strict or strong file cannot use it"
    )
}

#[test]
fn a_strong_exec_with_an_attached_name_still_finds_its_command() {
    assert_eq!(
        strong("const cmd: string = \"sh\"\nexec -afoo \"$cmd\" -c \"echo hello\"\n"),
        [expansion_error(3, 12, "\"$cmd\"")]
    );
    assert_eq!(
        strong("const cmd: string = \"sh\"\nexec -ac \"$cmd\"\n"),
        [expansion_error(3, 10, "\"$cmd\"")]
    );
}

#[test]
fn a_strong_exec_name_from_an_expansion_is_allowed() {
    assert_eq!(
        strong("const name: string = \"worker\"\nexec -a \"$name\" /bin/echo hi\n"),
        Vec::<String>::new()
    );
}

#[test]
fn a_strong_quoted_option_after_nested_wrappers_is_an_error() {
    assert_eq!(
        strong("builtin command '-v' eval\n"),
        [
            "deploy.lsh:2:17: error: the command name `'-v'` is not plain text; use only letters, digits, and `_ . / + : @ % , -`, or a path that starts with `~/`"
        ]
    );
}

#[test]
fn an_even_number_of_backslashes_at_a_line_end_does_not_join_the_lines() {
    assert!(
        messages("# typed: strict\n: a\\\\\n__lucash_type x\n").contains(&generated_error(
            3,
            1,
            "__lucash_type"
        )),
    );
}

#[test]
fn a_strong_function_after_a_signature_in_a_heredoc_has_its_own_signature() {
    assert!(
        strong(
            ": <<'EOS'\nfunction f(cmd: block, x: string): boolean {\nEOS\nfunction f(cmd: string, x: string): boolean {\n  \"$cmd\" \"$x\"\n}\n"
        )
        .contains(&expansion_error(6, 3, "\"$cmd\"")),
    );
}
