//! Expansion of arithmetic text.

use super::brackets::unquoted_pairs;
use super::encode::{encode_expanded, is_associative};
use super::key;
use super::text::{after, before, last_word};
use crate::{ExecutionParameters, Shell, error, expansion, extensions::ShellExtensions};

/// Expands arithmetic text, and encodes each key after its own expansion. An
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
    let (mut expanded, mut start) = (String::new(), 0);
    for (open, close) in unquoted_pairs(text, &parser_options) {
        if open < start {
            continue;
        }
        let word = after(before(text, open), start);
        let value = expansion::basic_expand_word_with_options(shell, params, word, options).await?;
        expanded.push_str(&encode_expanded(shell, value));
        start = open;
        if !is_associative(shell, last_word(&expanded)) {
            continue;
        }
        let word = after(before(text, close), open + 1);
        let value = expansion::basic_expand_word_with_options(shell, params, word, options).await?;
        expanded.push('[');
        expanded.push_str(&key::encode(&value));
        start = close;
    }
    let word = after(text, start);
    let value = expansion::basic_expand_word_with_options(shell, params, word, options).await?;
    expanded.push_str(&encode_expanded(shell, value));
    Ok(expanded)
}
