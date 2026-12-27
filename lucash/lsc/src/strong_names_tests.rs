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

fn eval_error(column: usize) -> String {
    format!("deploy.lsh:2:{column}: error: `eval` is not allowed in a strong file")
}

#[test]
fn a_strong_eval_in_single_quotes_is_an_error() {
    assert_eq!(strong("'eval' \"echo hello\"\n"), [eval_error(1)]);
}

#[test]
fn a_strong_eval_in_double_quotes_is_an_error() {
    assert_eq!(strong("\"eval\" \"echo hello\"\n"), [eval_error(1)]);
}

#[test]
fn a_strong_eval_after_a_backslash_is_an_error() {
    assert_eq!(strong("\\eval \"echo hello\"\n"), [eval_error(1)]);
}

#[test]
fn a_strong_eval_with_quotes_inside_the_name_is_an_error() {
    assert_eq!(strong("e\"va\"l \"echo hello\"\n"), [eval_error(1)]);
}

#[test]
fn a_strong_eval_in_quotes_after_builtin_is_an_error() {
    assert_eq!(strong("builtin 'eval' \"echo hello\"\n"), [eval_error(9)]);
}

#[test]
fn a_strong_eval_in_quotes_after_a_quoted_command_is_an_error() {
    assert_eq!(
        strong("'command' \"eval\" \"echo hello\"\n"),
        [eval_error(11)]
    );
}

#[test]
fn a_strong_source_in_quotes_is_an_error_that_names_import() {
    assert_eq!(
        strong("'source' ./lib.lsh\n"),
        ["deploy.lsh:2:1: error: `source` is not allowed in a strong file; use import"]
    );
}

#[test]
fn a_strong_dot_in_quotes_is_an_error_that_names_import() {
    assert_eq!(
        strong("\".\" ./lib.lsh\n"),
        ["deploy.lsh:2:1: error: `.` is not allowed in a strong file; use import"]
    );
}

fn nameref_error(column: usize, form: &str) -> String {
    format!("deploy.lsh:2:{column}: error: `{form}` makes an indirect name; use a record")
}

#[test]
fn a_strong_nameref_with_a_quoted_command_name_is_an_error() {
    assert_eq!(
        strong("'declare' -n ref=target\n"),
        [nameref_error(11, "declare -n")]
    );
}

#[test]
fn a_strong_nameref_after_builtin_is_an_error() {
    assert_eq!(
        strong("builtin local -n ref=target\n"),
        [nameref_error(15, "local -n")]
    );
}

#[test]
fn a_strong_nameref_with_quoted_flags_is_an_error() {
    assert_eq!(
        strong("typeset '-rn' ref=target\n"),
        [
            String::from(
                "deploy.lsh:2:9: error: `'-rn'` is not a plain option or name of `typeset`; write it without quotes, expansions, or patterns"
            ),
            nameref_error(9, "typeset -rn")
        ]
    );
}

fn alias_error(column: usize) -> String {
    format!("deploy.lsh:2:{column}: error: `alias` is not allowed in a strong file; use a function")
}

#[test]
fn a_strong_alias_is_an_error_at_the_command_name() {
    assert_eq!(strong("alias run=eval\n"), [alias_error(1)]);
}

#[test]
fn a_strong_alias_in_quotes_is_an_error() {
    assert_eq!(strong("'alias' run=eval\n"), [alias_error(1)]);
}

#[test]
fn a_strict_quoted_local_without_a_type_is_an_error() {
    assert_eq!(
        messages(
            "# typed: strict\nfunction show(): boolean {\n  echo start\n  'local' count=5\n}\n"
        ),
        [
            "deploy.lsh:4:11: error: `count` has no declared type; add one, as in `local count: string`"
        ]
    );
}

#[test]
fn a_strict_file_allows_an_alias() {
    assert_eq!(
        messages("# typed: strict\nalias run=ls\n"),
        Vec::<String>::new()
    );
}

fn dollar_quote_error(column: usize, name: &str) -> String {
    format!(
        "deploy.lsh:2:{column}: error: the command name `{name}` is in `$'…'` or `$\"…\"` quotes; write the name without them"
    )
}

#[test]
fn a_strong_command_name_in_ansi_c_quotes_is_an_error() {
    assert_eq!(
        strong("$'eval' \"echo hello\"\n"),
        [dollar_quote_error(1, "$'eval'")]
    );
}

#[test]
fn a_strong_command_name_with_an_escape_in_ansi_c_quotes_is_an_error() {
    assert_eq!(
        strong("ev$'\\x61'l \"echo hello\"\n"),
        [dollar_quote_error(1, "ev$'\\x61'l")]
    );
}

#[test]
fn a_strong_command_name_in_locale_quotes_is_an_error() {
    assert_eq!(
        strong("$\"source\" ./lib.lsh\n"),
        [dollar_quote_error(1, "$\"source\"")]
    );
}

#[test]
fn a_strong_command_option_in_ansi_c_quotes_is_an_error() {
    assert_eq!(
        strong("command $'-p' eval \"echo hello\"\n"),
        [dollar_quote_error(9, "$'-p'")]
    );
}

fn plain_error(line: usize, column: usize, word: &str, keyword: &str) -> String {
    format!(
        "deploy.lsh:{line}:{column}: error: `{word}` is not a plain option or name of `{keyword}`; write it without quotes, expansions, or patterns"
    )
}

#[test]
fn a_strong_declaration_option_in_ansi_c_quotes_is_an_error() {
    let errors = strong("declare -$'\\x6e' ref=target\n");
    assert!(
        errors.contains(&plain_error(2, 9, "-$'\\x6e'", "declare")),
        "{errors:?}"
    );
}

#[test]
fn a_strong_declaration_option_from_an_expansion_is_an_error() {
    let errors = strong("const flag: string = \"-n\"\ndeclare -r \"$flag\" ref=PATH\n");
    assert!(
        errors.contains(&plain_error(3, 12, "\"$flag\"", "declare")),
        "{errors:?}"
    );
}

#[test]
fn a_strong_declaration_with_a_quoted_name_is_an_error() {
    assert_eq!(
        strong(
            "const count: number = 5\nfunction bad(): boolean {\n  local -r \"count=a b\"\n  echo $count\n}\n"
        ),
        [plain_error(4, 12, "\"count=a b\"", "local")]
    );
}

#[test]
fn a_strong_declaration_with_plain_options_names_and_assignments_is_allowed() {
    assert_eq!(
        strong(
            "function show(): boolean {\n  local -a files\n  declare -A ports=()\n  export PATH\n  readonly -a list=(a b)\n}\n"
        ),
        Vec::<String>::new()
    );
}

#[test]
fn a_strong_command_option_with_ansi_c_quotes_after_a_dash_is_an_error() {
    assert_eq!(
        strong("command -$'p' eval \"echo hello\"\n"),
        [dollar_quote_error(9, "-$'p'")]
    );
    assert_eq!(
        strong("builtin -$'-' eval \"echo hello\"\n"),
        [dollar_quote_error(9, "-$'-'")]
    );
}

#[test]
fn a_strong_command_option_from_an_expansion_is_an_error() {
    assert_eq!(
        strong("const p: string = \"p\"\ncommand \"-$p\" eval \"echo hello\"\n"),
        [
            "deploy.lsh:3:9: error: the command name `\"-$p\"` comes from an expansion; use a fixed name"
        ]
    );
}

#[test]
fn a_strict_quoted_or_wrapped_declaration_declares_its_name() {
    assert_eq!(
        messages(
            "# typed: strict\nfunction show(): boolean {\n  'local' -i count=0\n  count=1\n  local \"PATH=/usr/bin\"\n}\n"
        ),
        Vec::<String>::new()
    );
}

#[test]
fn a_strong_value_in_ansi_c_quotes_is_allowed() {
    assert_eq!(
        strong("local tab: string = $'a\\tb'\nprintf $'%s\\n' \"$tab\"\n"),
        Vec::<String>::new()
    );
}
