//! Lower conditions whose truth value is independent of the shell.

use crate::{
    condition, declaration::single_quoted, expression, portable_constants, portable_text_predicates,
};
use std::collections::BTreeSet;

/// Replace only the condition calls derived from parsed original syntax.
/// Reject a line containing any other unsupported Lucash runtime call.
pub fn lower(
    input: &str,
    translated: &str,
    names: Option<&BTreeSet<String>>,
    hints: Option<&crate::portable_erase_conditions::Hints>,
) -> Option<String> {
    let sites = condition::conditions(input);
    if sites.is_empty() {
        return None;
    }
    let filtered = names.map(|names| {
        names
            .iter()
            .filter(|name| hints.is_none_or(|hints| !hints.non_loop_text(name)))
            .cloned()
            .collect::<BTreeSet<_>>()
    });
    let mut result = translated.trim_end_matches('\n').to_owned();
    for site in sites {
        let expression = expression::parse(&site.expression).ok()?;
        let replacement = portable_constants::test(&expression)
            .or_else(|| portable_text_predicates::lower(&expression, filtered.as_ref()?, 0))
            .or_else(|| portable_text_predicates::lower(&expression, &hints?.text_names(), 0))
            .or_else(|| crate::portable_erase_conditions::lower(&expression, hints?, 0))?;
        let call = format!(
            "__lucash_condition {} \"${{BASH_SOURCE[0]:-$0}}\" \"$LINENO\"",
            single_quoted(&site.expression)
        );
        if !result.contains(&call) {
            return None;
        }
        result = result.replacen(&call, &replacement, 1);
    }
    (!result.contains("__lucash_")).then_some(result)
}
