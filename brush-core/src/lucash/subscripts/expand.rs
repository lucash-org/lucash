//! Expansion of arithmetic text.

use super::brackets::unquoted_pairs;
use super::encode::encode_expanded;
use super::names::is_associative;
use super::text::{after, before, last_word};
use crate::{ExecutionParameters, Shell, error, expansion, extensions::ShellExtensions};

/// Expands arithmetic text, and encodes its keys after their expansion.
pub(crate) async fn expand(
    shell: &mut Shell<impl ShellExtensions>,
    params: &ExecutionParameters,
    text: &str,
    options: &expansion::ExpanderOptions,
) -> Result<String, error::Error> {
    expand_with_key_errors(shell, params, text, options, true).await
}

/// As [`expand`], but an error in a key is not fatal: the arithmetic evaluator reports it and
/// fails the expression alone.
pub(crate) async fn expand_with_keys_nonfatal(
    shell: &mut Shell<impl ShellExtensions>,
    params: &ExecutionParameters,
    text: &str,
    options: &expansion::ExpanderOptions,
) -> Result<String, error::Error> {
    expand_with_key_errors(shell, params, text, options, false).await
}

async fn expand_with_key_errors(
    shell: &mut Shell<impl ShellExtensions>,
    params: &ExecutionParameters,
    text: &str,
    options: &expansion::ExpanderOptions,
    fatal_keys: bool,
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
        let key = expansion::basic_expand_word_with_options(shell, params, word, options)
            .await
            .map_err(|err| {
                if fatal_keys || (err.is_fatal() && !is_assignment_target(text, close)) {
                    err
                } else {
                    err.into_nonfatal()
                }
            })?;
        let at = expanded.len();
        expanded = expanded + "[" + &key;
        keys.push((at, expanded.len()));
        start = close;
    }
    let word = after(text, start);
    expanded += &expansion::basic_expand_word_with_options(shell, params, word, options).await?;
    Ok(encode_expanded(shell, &expanded, &keys))
}

fn is_assignment_target(text: &str, close: usize) -> bool {
    let rest = text.get(close + 1..).unwrap_or_default();
    let rest = rest.trim_start_matches([']', ' ', '\t', '\r', '\n']);
    let first = rest.as_bytes().first();
    let assignment = first == Some(&b'=') && !rest.starts_with("==");
    let compound =
        first.is_some_and(|b| b"+-*/%&^|".contains(b)) && rest.as_bytes().get(1) == Some(&b'=');
    assignment || compound || rest.starts_with("<<=") || rest.starts_with(">>=")
}
