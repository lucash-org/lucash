//! Expansion of arithmetic text.

use super::brackets::unquoted_pairs;
use super::encode::encode_expanded;
use super::names::is_associative;
use super::text::{after, before, last_word};
use crate::{ExecutionParameters, Shell, error, expansion, extensions::ShellExtensions};

/// Expands arithmetic text, and encodes its keys after their expansion. An
/// expansion can give a part of the name of an array, so each name is complete
/// only after the text before its `[` is expanded.
pub(crate) async fn expand(
    shell: &mut Shell<impl ShellExtensions>,
    params: &ExecutionParameters,
    text: &str,
    options: &expansion::ExpanderOptions,
) -> Result<String, error::Error> {
    let mut parser_options = shell.parser_options();
    parser_options.tilde_expansion_at_word_start = false;
    parser_options.tilde_expansion_after_colon = false;
    let (mut expanded, mut keys, mut start) = (String::new(), vec![], 0);
    for (open, close) in unquoted_pairs(text, &parser_options) {
        if open < start {
            continue;
        }
        let word = after(before(text, open), start);
        expanded +=
            &expansion::basic_expand_word_with_options(shell, params, word, options).await?;
        start = open;
        if !is_associative(shell, last_word(&expanded)) {
            continue;
        }
        let word = after(before(text, close), open + 1);
        let key = expansion::basic_expand_word_with_options(shell, params, word, options).await?;
        let at = expanded.len();
        expanded = expanded + "[" + &key;
        keys.push((at, expanded.len()));
        start = close;
    }
    let word = after(text, start);
    expanded += &expansion::basic_expand_word_with_options(shell, params, word, options).await?;
    Ok(encode_expanded(shell, &expanded, &keys))
}
