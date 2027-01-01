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
