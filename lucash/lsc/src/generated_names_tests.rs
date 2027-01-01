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
fn a_generated_name_after_a_comment_that_ends_in_a_backslash_is_an_error() {
    assert!(
        strong("echo ok # a\\\n__lucash_type local count 'number' deploy.lsh 4\n")
            .contains(&generated_error(3, 1, "__lucash_type")),
    );
}

#[test]
fn a_generated_name_in_a_quoted_line_that_starts_with_a_hash_is_an_error() {
    let messages =
        strong("text=\"first\n# $(__lucash_declare var x '' 'y' deploy.lsh 2)\nlast\"\n");
    assert!(
        messages.contains(&generated_error(3, 5, "__lucash_declare")),
        "{messages:?}"
    );
}

#[test]
fn a_generated_name_in_a_heredoc_line_that_starts_with_a_hash_is_an_error() {
    assert!(
        strong("cat <<EOF\n# $(__lucash_declare var x '' 'y' deploy.lsh 2)\nEOF\n")
            .contains(&generated_error(3, 5, "__lucash_declare")),
    );
}

#[test]
fn a_generated_name_in_a_comment_line_is_allowed() {
    assert_eq!(
        strong("# __lucash_type is not here\necho ok\n"),
        Vec::<String>::new()
    );
    assert_eq!(
        strong("cat <<EOF\nhello\nEOF\n# __lucash_type is not here\n"),
        Vec::<String>::new()
    );
}

#[test]
fn a_generated_name_in_a_heredoc_still_counts_after_tabs_and_quotes() {
    assert!(
        strong("cat <<-'EOF'\n\t# $(__lucash_declare var x '' 'y' deploy.lsh 2)\n\tEOF\n")
            .contains(&generated_error(3, 6, "__lucash_declare")),
    );
}

#[test]
fn an_ansi_quote_with_an_escaped_quote_ends_at_its_quote() {
    let messages = strong("const mark: string = $'it\\'s'\n# __lucash_type is not here\n");
    assert!(
        !messages
            .iter()
            .any(|message| message.contains("__lucash_type")),
        "{messages:?}"
    );
}

#[test]
fn a_generated_name_in_a_command_substitution_inside_quotes_is_an_error() {
    let messages =
        strong("echo \"$(echo \"a\n# $(__lucash_declare var x '' 'y' deploy.lsh 2)\nb\")\"\n");
    assert!(
        messages.contains(&generated_error(3, 5, "__lucash_declare")),
        "{messages:?}"
    );
}

#[test]
fn a_generated_name_in_a_heredoc_inside_quotes_is_an_error() {
    let messages = strong(
        "echo \"$(cat <<EOF\nhello\"\n# $(__lucash_declare var x '' 'y' deploy.lsh 2)\nEOF\n)\"\n",
    );
    assert!(
        messages.contains(&generated_error(4, 5, "__lucash_declare")),
        "{messages:?}"
    );
}

#[test]
fn a_generated_name_in_a_heredoc_after_a_continued_delimiter_is_an_error() {
    let messages = strong("cat <<\\\nEOF\n# __lucash_type is not here\nEOF\n");
    assert!(
        messages.contains(&generated_error(4, 3, "__lucash_type")),
        "{messages:?}"
    );
}

#[test]
fn a_continued_delimiter_ends_the_heredoc_before_a_later_comment() {
    let messages = strong("cat <<EO\\\nF\nhello\nEOF\n# __lucash_type is not here\n");
    assert_eq!(messages, Vec::<String>::new());
}

#[test]
fn a_quoted_heredoc_does_not_continue_on_a_backslash() {
    let messages = strong("cat <<'EOF'\nfoo\\\nEOF\n# __lucash_type is not here\n");
    assert_eq!(messages, Vec::<String>::new());
}

#[test]
fn a_shift_in_arithmetic_does_not_start_a_heredoc() {
    let messages = strong("echo $(( 1 << 2 ))\n# __lucash_type is not here\n");
    assert_eq!(messages, Vec::<String>::new());
}

#[test]
fn an_arithmetic_command_does_not_start_a_heredoc() {
    assert_eq!(
        strong("(( 1 << 2 ))\n# __lucash_type is not here\n"),
        Vec::<String>::new()
    );
    assert_eq!(
        strong(
            "for (( i = 1 << 2; i > 0; i-- )); do\n  echo \"$i\"\ndone\n# __lucash_type is not here\n",
        ),
        Vec::<String>::new()
    );
}

#[test]
fn a_quoted_delimiter_with_an_escaped_quote_ends_the_heredoc() {
    assert_eq!(
        strong("cat <<\"a\\\"b\"\nhello\na\"b\n# __lucash_type is not here\n"),
        Vec::<String>::new()
    );
}

#[test]
fn a_quoted_delimiter_with_escaped_backslashes_ends_the_heredoc() {
    assert_eq!(
        strong("cat <<\"a\\\\b\"\nhello\na\\b\n# __lucash_type is not here\n"),
        Vec::<String>::new()
    );
}

#[test]
fn a_single_quoted_delimiter_keeps_a_backslash() {
    assert_eq!(
        strong("cat <<'a\\\"b'\nhello\na\\\"b\n# __lucash_type is not here\n"),
        Vec::<String>::new()
    );
}

#[test]
fn a_hash_line_inside_arithmetic_is_not_a_comment() {
    let messages = strong("echo $(( 1 +\n# __lucash_type is not here\n2 ))\n");
    assert!(
        messages.contains(&generated_error(3, 3, "__lucash_type")),
        "{messages:?}"
    );
}

#[test]
fn an_arithmetic_command_keeps_the_quote_state_of_the_lines_after_it() {
    let messages =
        strong("(( 1 << 2 ))\ntext=\"a\n2\n# $(__lucash_declare var x '' 'y' deploy.lsh 2)\n\"\n");
    assert!(
        messages.contains(&generated_error(5, 5, "__lucash_declare")),
        "{messages:?}"
    );
}

#[test]
fn a_case_pattern_does_not_close_a_quoted_command_substitution() {
    let messages =
        strong("echo \"$(case x in\na) echo hi;;\nesac\n# __lucash_type is not here\n)\"\n");
    assert_eq!(messages, Vec::<String>::new());
}

#[test]
fn a_subshell_in_a_case_branch_does_not_close_a_quoted_command_substitution() {
    let messages =
        strong("echo \"$(case x in\na) (echo hi);;\nesac\n# __lucash_type is not here\n)\"\n");
    assert_eq!(messages, Vec::<String>::new());
}

#[test]
fn a_continued_less_than_starts_a_heredoc() {
    let messages = strong("cat <\\\n<EOF\n# __lucash_type is not here\nEOF\n");
    assert!(
        messages.contains(&generated_error(4, 3, "__lucash_type")),
        "{messages:?}"
    );
}

#[test]
fn a_continued_less_than_ends_the_heredoc_before_a_later_comment() {
    assert_eq!(
        strong("cat <\\\n<EOF\nhello\nEOF\n# __lucash_type is not here\n"),
        Vec::<String>::new()
    );
}

#[test]
fn a_continued_less_than_followed_by_two_less_thans_is_a_here_string() {
    assert_eq!(
        strong("cat <\\\n<<EOF\n# __lucash_type is not here\nEOF\n"),
        Vec::<String>::new()
    );
}

#[test]
fn an_ansi_or_locale_delimiter_ends_at_its_quote() {
    for delimiter in ["$'EOF'", "$\"EOF\""] {
        let letters: Vec<char> = format!("<<{delimiter}").chars().collect();
        let found = crate::generated_heredoc::read_heredoc(&letters, 0);
        let mut matched = false;
        if let Some(crate::generated_heredoc::Found::Complete(heredoc, next)) = found {
            matched = true;
            assert!(heredoc.ends("EOF"));
            assert_eq!(next, letters.len());
        }
        assert!(matched);
    }
}

#[test]
fn a_case_word_in_an_argument_does_not_open_a_case_command() {
    let messages = strong(
        "echo \"$(echo case in)\"\nx=\"\n# $(__lucash_declare var x '' 'y' deploy.lsh 2)\n\"\n",
    );
    assert!(
        messages.contains(&generated_error(4, 5, "__lucash_declare")),
        "{messages:?}"
    );
}

#[test]
fn a_case_pattern_named_case_keeps_a_quoted_command_substitution_open() {
    let messages = strong(
        "echo \"$(case case in\ncase) echo \"x\n# $(__lucash_declare var x '' 'y' deploy.lsh 2)\n\";; esac\n)\"\n",
    );
    assert!(
        messages.contains(&generated_error(4, 5, "__lucash_declare")),
        "{messages:?}"
    );
}

#[test]
fn a_case_command_after_then_keeps_a_quoted_command_substitution_open() {
    assert_eq!(
        strong(
            "echo \"$(if true; then case x in\na) echo hi;;\nesac\n# __lucash_type is not here\nfi\n)\"\n",
        ),
        Vec::<String>::new()
    );
}

#[test]
fn a_quoted_delimiter_continues_after_a_backslash_at_the_line_end() {
    assert_eq!(
        strong("cat <<\"A\\\nB\"\nhello\nAB\n# __lucash_type is not here\n"),
        Vec::<String>::new()
    );
}

#[test]
fn a_generated_name_in_a_heredoc_after_a_continued_quoted_delimiter_is_an_error() {
    let messages = strong("cat <<\"A\\\nB\"\n# __lucash_type is not here\nAB\n");
    assert!(
        messages.contains(&generated_error(4, 3, "__lucash_type")),
        "{messages:?}"
    );
}

#[test]
fn a_delimiter_quote_that_stays_open_takes_the_next_line() {
    let messages = strong("cat <<\"A\nB\"\nhello\nAB\n# __lucash_type is not here\n");
    assert!(
        messages
            .iter()
            .any(|message| message.contains("unterminated here document")),
        "{messages:?}"
    );
}
