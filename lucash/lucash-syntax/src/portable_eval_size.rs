//! Tracks the maximum size of a folded literal tree.

use crate::expression::Expression;

/// Returns its bounded byte size.
pub fn size(value: &Expression) -> Option<usize> {
    let size = match value {
        Expression::Text(text) | Expression::Number(text) => text.len(),
        Expression::Boolean(_) | Expression::Null => 1,
        Expression::Array(items) => items
            .iter()
            .try_fold(0usize, |total, item| total.checked_add(size(item)?))?,
        Expression::Record(items) => items.iter().try_fold(0usize, |total, (key, item)| {
            total.checked_add(key.len())?.checked_add(size(item)?)
        })?,
        Expression::Template(_)
        | Expression::Name(_)
        | Expression::Member { .. }
        | Expression::Index { .. }
        | Expression::Optional(_)
        | Expression::Call { .. }
        | Expression::FunctionCall { .. }
        | Expression::Arrow { .. }
        | Expression::Not(_)
        | Expression::Negate(_)
        | Expression::TypeOf(_)
        | Expression::Conditional { .. }
        | Expression::Binary { .. } => return None,
    };
    let bytes = size.checked_add(1)?;
    (bytes <= 1_048_576).then_some(bytes)
}
