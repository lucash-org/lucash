use crate::check;

fn strong(body: &str) -> Vec<String> {
    check("deploy.lsh", &format!("# typed: strong\n{body}"))
        .iter()
        .map(ToString::to_string)
        .collect()
}

fn split_error(line: usize, column: usize, expansion: &str) -> String {
    format!(
        "deploy.lsh:{line}:{column}: error: `{expansion}` can split into words; put it in double quotes"
    )
}

#[test]
fn a_number_parameter_stays_a_number_when_another_function_has_a_string_parameter_of_that_name() {
    assert_eq!(
        strong(
            "function first(count: number): boolean {\n  echo $count\n}\n\
             function second(count: string): boolean {\n  echo \"$count\"\n}\n"
        ),
        Vec::<String>::new()
    );
}

#[test]
fn a_number_local_stays_a_number_when_another_function_has_a_string_local_of_that_name() {
    assert_eq!(
        strong(
            "function first(): boolean {\n  echo start\n  local count: number = 5\n  echo $count\n}\n\
             function second(): boolean {\n  echo start\n  local count: string = \"a b\"\n  echo $count\n}\n"
        ),
        [split_error(10, 8, "$count")]
    );
}

#[test]
fn a_number_const_in_a_function_stays_a_number_when_the_file_has_a_string_of_that_name() {
    assert_eq!(
        strong(
            "const count: string = \"a b\"\necho \"$count\"\n\
             function first(): boolean {\n  const count: number = 5\n  echo $count\n}\n"
        ),
        Vec::<String>::new()
    );
}

#[test]
fn a_name_that_a_function_does_not_declare_keeps_the_rule_of_the_file() {
    assert_eq!(
        strong(
            "const count: number = 5\n\
             function first(): boolean {\n  echo $count\n}\n\
             function second(): boolean {\n  local count: string = \"a b\"\n  echo \"$count\"\n}\n"
        ),
        [split_error(4, 8, "$count")]
    );
}

#[test]
fn a_loop_in_a_function_makes_its_name_text_in_that_function() {
    assert_eq!(
        strong(
            "function first(count: number): boolean {\n  for count in a b; do\n    echo $count\n  done\n}\n"
        ),
        [split_error(4, 10, "$count")]
    );
}

#[test]
fn a_read_before_the_local_declaration_keeps_the_rule_of_the_file() {
    assert_eq!(
        strong(
            "const count: string = \"a b\"\necho \"$count\"\n\
             function first(): boolean {\n  echo $count\n  local count: number = 5\n  echo $count\n}\n"
        ),
        [split_error(5, 8, "$count")]
    );
}

#[test]
fn a_local_declaration_in_a_branch_keeps_the_rule_of_the_file() {
    assert_eq!(
        strong(
            "const count: string = \"a b\"\necho \"$count\"\n\
             function first(flag: boolean): boolean {\n  if [[ $flag == true ]]; then\n    local count: number = 5\n  fi\n  echo $count\n}\n"
        ),
        [split_error(8, 8, "$count")]
    );
}

#[test]
fn a_local_declaration_in_a_pipeline_keeps_the_rule_of_the_file() {
    assert_eq!(
        strong(
            "const count: string = \"a b\"\necho \"$count\"\n\
             function first(): boolean {\n  local count: number = 5 | cat\n  echo $count\n}\n"
        ),
        [split_error(6, 8, "$count")]
    );
}

#[test]
fn a_read_before_a_local_number_on_the_same_line_keeps_the_rule_of_the_file() {
    assert_eq!(
        strong(
            "const count: string = \"a b\"\necho \"$count\"\n\
             function first(): boolean {\n  echo $count; local count: number = 5\n}\n"
        ),
        [split_error(5, 8, "$count")]
    );
}

#[test]
fn a_read_after_a_local_number_on_the_same_line_is_a_number() {
    assert_eq!(
        strong(
            "const count: string = \"a b\"\necho \"$count\"\n\
             function first(): boolean {\n  local count: number = 5; echo $count\n}\n"
        ),
        Vec::<String>::new()
    );
}

#[test]
fn a_read_in_a_command_substitution_has_the_scope_of_its_function() {
    assert_eq!(
        strong(
            "function first(count: number): boolean {\n  echo $count\n}\n\
             function second(count: string): boolean {\n  echo \"$(\n    echo $count\n  )\"\n}\n"
        ),
        [split_error(6, 8, "$count")]
    );
}

#[test]
fn a_number_read_in_a_command_substitution_of_its_function_is_a_number() {
    assert_eq!(
        strong(
            "const count: string = \"a b\"\necho \"$count\"\n\
             function first(count: number): boolean {\n  echo \"$(echo $count)\"\n}\n"
        ),
        Vec::<String>::new()
    );
}

#[test]
fn a_string_parameter_of_a_nested_function_does_not_change_the_outer_function() {
    assert_eq!(
        strong(
            "function outer(): boolean {\n  local count: number = 5\n\
             \x20 function inner(count: string): boolean {\n    echo \"$count\"\n  }\n  echo $count\n}\n"
        ),
        Vec::<String>::new()
    );
}

#[test]
fn a_quoted_local_string_hides_a_number_of_the_file() {
    assert_eq!(
        strong(
            "const count: number = 5\nfunction bad(): boolean {\n  'local' -r count=\"a b\"\n  echo $count\n}\n"
        ),
        [
            String::from(
                "deploy.lsh:4:3: error: the command name `'local'` is not plain text; use only letters, digits, and `_ . / + : @ % , -`, or a path that starts with `~/`"
            ),
            split_error(5, 8, "$count")
        ]
    );
}

#[test]
fn a_local_string_after_builtin_hides_a_number_of_the_file() {
    assert_eq!(
        strong(
            "const count: number = 5\nfunction bad(): boolean {\n  builtin local count=\"a b\"\n  echo $count\n}\n"
        ),
        [
            String::from(
                "deploy.lsh:4:17: error: `count` has no declared type; add one, as in `local count: string`"
            ),
            split_error(5, 8, "$count")
        ]
    );
}

#[test]
fn a_bash_local_string_on_the_line_of_a_typed_local_in_a_branch_hides_a_number() {
    assert_eq!(
        strong(
            "const count: number = 5\nfunction bad(): boolean {\n  local -r count=\"$(echo a b)\"; if false; then local count: number = 1; fi\n  echo $count\n}\n"
        ),
        [split_error(5, 8, "$count")]
    );
}

#[test]
fn a_local_number_that_always_runs_stays_a_number_with_a_branch_local_on_its_line() {
    assert_eq!(
        strong(
            "const count: string = \"a b\"\necho \"$count\"\n\
             function first(flag: boolean): boolean {\n  local count: number = 5; if [[ $flag == true ]]; then local count: number = 6; fi\n  echo $count\n}\n"
        ),
        Vec::<String>::new()
    );
}

#[test]
fn a_local_string_in_a_command_substitution_hides_a_number_of_the_function() {
    assert_eq!(
        strong(
            "function first(count: number): boolean {\n  echo \"$(f() { local count=\"a b\"; echo $count; }; f)\"\n}\n"
        ),
        [split_error(3, 8, "$count")]
    );
}
