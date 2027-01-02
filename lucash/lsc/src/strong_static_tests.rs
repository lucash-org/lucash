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

fn pattern_error(line: usize, column: usize, name: &str) -> String {
    plain_name_error(line, column, name)
}

#[test]
fn a_strong_command_name_with_a_brace_expansion_is_an_error() {
    assert_eq!(
        strong("ev{a..a}l \"echo hello\"\n"),
        [pattern_error(2, 1, "ev{a..a}l")]
    );
    assert_eq!(
        strong("{eval,\"echo hello\"}\n"),
        [pattern_error(2, 1, "{eval,\"echo hello\"}")]
    );
}

#[test]
fn a_strong_command_name_with_a_pattern_is_an_error() {
    assert_eq!(
        strong("e?al \"echo hello\"\n"),
        [pattern_error(2, 1, "e?al")]
    );
}

#[test]
fn a_strong_command_option_with_a_brace_expansion_is_an_error() {
    assert_eq!(
        strong("command -{p..p} eval \"echo hello\"\n"),
        [pattern_error(2, 9, "-{p..p}")]
    );
}

#[test]
fn a_strong_declaration_keyword_with_a_brace_expansion_is_an_error() {
    assert_eq!(
        strong("function bad(): boolean {\n  l{o..o}cal -r count=\"a b\"\n}\n"),
        [pattern_error(3, 3, "l{o..o}cal")]
    );
}

#[test]
fn a_strong_test_command_and_a_command_in_the_home_folder_are_allowed() {
    assert_eq!(
        strong("[ -f deploy.lsh ] && echo found\n~/bin/tool --help\n"),
        Vec::<String>::new()
    );
}

#[test]
fn a_strong_block_after_builtin_is_an_error() {
    assert_eq!(
        strong("function run(body: block): boolean {\n  builtin \"$body\" \"echo hello\"\n}\n"),
        [
            "deploy.lsh:3:11: error: the command name `\"$body\"` comes from an expansion; use a fixed name"
        ]
    );
}

#[test]
fn a_strong_block_after_exec_is_an_error() {
    assert_eq!(
        strong("function run(body: block): boolean {\n  exec \"$body\" \"echo hello\"\n}\n"),
        [
            "deploy.lsh:3:8: error: the command name `\"$body\"` comes from an expansion; use a fixed name"
        ]
    );
}

fn generated_error(line: usize, column: usize, name: &str) -> String {
    format!(
        "deploy.lsh:{line}:{column}: error: `{name}` belongs to the code that lucash makes; a strict or strong file cannot use it"
    )
}

#[test]
fn a_strong_file_cannot_call_a_generated_name() {
    assert!(
        strong("if false; then __lucash_type local count 'number' deploy.lsh 4; fi\n")
            .contains(&generated_error(2, 16, "__lucash_type")),
    );
}

#[test]
fn a_strict_file_cannot_set_a_generated_value_name() {
    assert!(
        messages("# typed: strict\n__lucash_value_count=5 echo ok\n").contains(&generated_error(
            2,
            1,
            "__lucash_value_count"
        )),
    );
}

#[test]
fn a_strict_declaration_with_a_quoted_name_declares_the_name() {
    assert_eq!(
        messages(
            "# typed: strict\nfunction show(): boolean {\n  local -i \"count=0\"\n  count=1\n}\nexport \"API_TOKEN=dev\"\necho \"$API_TOKEN\"\n"
        ),
        Vec::<String>::new()
    );
}

fn plain_name_error(line: usize, column: usize, name: &str) -> String {
    format!(
        "deploy.lsh:{line}:{column}: error: the command name `{name}` is not plain text; use only letters, digits, and `_ . / + : @ % , -`, or a path that starts with `~/`"
    )
}

#[test]
fn a_strong_command_name_from_a_tilde_is_an_error() {
    assert_eq!(
        strong("HOME=eval\n~ \"echo hello\"\n"),
        [plain_name_error(3, 1, "~")]
    );
    assert_eq!(
        strong("HOME=-p\ncommand ~ eval \"echo hello\"\n"),
        [plain_name_error(3, 9, "~")]
    );
}

#[test]
fn a_strong_command_path_in_the_home_folder_is_allowed() {
    assert_eq!(strong("~/bin/tool --help\n"), Vec::<String>::new());
}

#[test]
fn a_strong_declaration_with_brackets_in_a_word_is_an_error() {
    assert!(
        strong("function bad(): boolean {\n  local -a count[=]\n}\n").contains(&String::from(
            "deploy.lsh:3:12: error: `count[=]` is not a plain option or name of `local`; write it without quotes, expansions, or patterns"
        ))
    );
}

#[test]
fn a_generated_name_in_split_quotes_or_after_a_line_continuation_is_an_error() {
    assert!(
        messages("# typed: strict\n'__lucash_'declare var x '' 'y' deploy.lsh 2\n")
            .contains(&generated_error(2, 2, "__lucash_declare")),
    );
    assert!(
        strong("if false; then __lucash_\\\ntype local count 'number' deploy.lsh 4; fi\n")
            .contains(&generated_error(2, 16, "__lucash_type")),
    );
}

#[test]
fn a_strong_function_defined_again_uses_its_own_signature() {
    assert_eq!(
        strong(
            "function f(count: number): boolean {\n  echo $count\n}\nfunction f(count: string): boolean {\n  echo $count\n}\n"
        ),
        ["deploy.lsh:6:8: error: `$count` can split into words; put it in double quotes"]
    );
}

#[test]
fn a_strict_function_without_parameters_defined_again_checks_its_first_line() {
    assert_eq!(
        messages(
            "# typed: strict\nfunction show(x: number): boolean {\n  echo \"$x\"\n}\nfunction show(): boolean {\n  local count=5\n  echo \"$count\"\n}\n"
        ),
        [
            "deploy.lsh:6:9: error: `count` has no declared type; add one, as in `local count: string`"
        ]
    );
}

#[test]
fn a_strong_eval_after_exec_is_an_error() {
    assert_eq!(
        strong("(exec eval \"echo hello\")\n"),
        ["deploy.lsh:2:7: error: `eval` is not allowed in a strong file"]
    );
    assert_eq!(
        strong("const cmd: string = \"sh\"\nexec -a worker \"$cmd\" -c \"echo hello\"\n"),
        [
            "deploy.lsh:3:16: error: the command name `\"$cmd\"` comes from an expansion; use a fixed name"
        ]
    );
}

#[test]
fn a_strong_exec_with_only_redirects_is_allowed() {
    assert_eq!(strong("exec 3>&1\n"), Vec::<String>::new());
}

#[test]
fn a_strong_exec_name_that_can_give_several_words_is_an_error() {
    assert_eq!(
        strong("(exec -a {a,eval} echo hi)\n"),
        [plain_name_error(2, 10, "{a,eval}")]
    );
    assert_eq!(
        strong("(exec -a * echo hi)\n"),
        [plain_name_error(2, 10, "*")]
    );
    assert_eq!(
        strong("(exec -a \"$@\" echo hi)\n"),
        [
            "deploy.lsh:2:10: error: the command name `\"$@\"` comes from an expansion; use a fixed name"
        ]
    );
}

#[test]
fn a_strong_function_with_a_contract_defined_again_uses_its_own_signature() {
    assert_eq!(
        strong(
            "function f(count: number): boolean {\n  echo $count\n}\nfunction f(count: string): boolean\n  ensures status == 0\n{\n  echo $count\n}\n"
        ),
        ["deploy.lsh:8:8: error: `$count` can split into words; put it in double quotes"]
    );
}

#[test]
fn a_strict_function_with_a_contract_and_no_parameters_defined_again_checks_its_first_line() {
    assert_eq!(
        messages(
            "# typed: strict\nfunction show(x: number): boolean {\n  echo \"$x\"\n}\nfunction show(): boolean\n  ensures status == 0\n{\n  local count=5\n  echo \"$count\"\n}\n"
        ),
        [
            "deploy.lsh:8:9: error: `count` has no declared type; add one, as in `local count: string`"
        ]
    );
}

#[test]
fn a_generated_name_counts_when_the_source_does_not_split_into_bash_words() {
    assert!(
        messages(
            "# typed: strict\ntype T = 'a\\'b'\nif false; then __lucash_\\\ntype local count 'number' deploy.lsh 4; fi\n"
        )
        .contains(&generated_error(3, 16, "__lucash_type")),
    );
}

#[test]
fn a_generated_name_in_quotes_inside_a_command_substitution_is_an_error() {
    assert!(
        messages("# typed: strict\necho \"$( '__lucash_'declare var x '' 'y' deploy.lsh 2 )\"\n")
            .contains(&generated_error(2, 11, "__lucash_declare")),
    );
}

#[test]
fn a_strong_process_substitution_as_the_command_name_is_an_error() {
    assert_eq!(
        strong("command <(echo hi) echo ok\n"),
        [
            "deploy.lsh:2:1: error: `command` gets a process substitution as its command name; use a fixed name"
        ]
    );
}

#[test]
fn a_strong_assignment_word_as_the_command_name_is_an_error_at_its_place() {
    assert_eq!(
        strong("const arg: string = \"hi\"\ncommand a=1 \"$arg\"\n"),
        [plain_name_error(3, 9, "a=1")]
    );
}

#[test]
fn a_strong_quoted_option_of_command_v_is_an_error() {
    assert_eq!(
        strong("command '-v' eval\n"),
        [plain_name_error(2, 9, "'-v'")]
    );
}
