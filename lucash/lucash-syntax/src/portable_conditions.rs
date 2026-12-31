//! Lower conditions whose truth value is independent of the shell.

use crate::{condition, declaration::single_quoted, expression, portable_constants};

/// Replace only the condition calls derived from parsed original syntax.
/// Reject a line containing any other unsupported Lucash runtime call.
pub fn lower(input: &str, translated: &str) -> Option<String> {
    let sites = condition::conditions(input);
    if sites.is_empty() {
        return None;
    }
    let mut result = translated.trim_end_matches('\n').to_owned();
    for site in sites {
        let expression = expression::parse(&site.expression).ok()?;
        let replacement = portable_constants::test(&expression)?;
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
