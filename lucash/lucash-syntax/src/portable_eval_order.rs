//! Closed array ordering and slicing. Numeric sorting is limited to exact
//! integer values so no floating-point ordering can change the result.

use crate::{expression::Expression, portable_eval::Evaluation};

/// Stable natural order for closed homogeneous text or exact-integer arrays.
pub fn sort(values: Vec<Expression>) -> Option<Expression> {
    if values.len() < 2 {
        return Some(Expression::Array(values));
    }
    if values
        .iter()
        .all(|item| matches!(item, Expression::Text(_)))
    {
        let mut texts = values
            .into_iter()
            .map(|item| {
                if let Expression::Text(text) = item {
                    Some(text)
                } else {
                    None
                }
            })
            .collect::<Option<Vec<_>>>()?;
        texts.sort();
        return Some(Expression::Array(
            texts.into_iter().map(Expression::Text).collect(),
        ));
    }
    let mut numbers = values
        .into_iter()
        .map(|item| {
            if let Expression::Number(number) = item {
                Some((number.parse::<i128>().ok()?, number))
            } else {
                None
            }
        })
        .collect::<Option<Vec<_>>>()?;
    numbers.sort_by_key(|(number, _)| *number);
    Some(Expression::Array(
        numbers
            .into_iter()
            .map(|(_, text)| Expression::Number(text))
            .collect(),
    ))
}

/// Slice with the same negative-index/clamp rules as the native runtime.
pub fn slice(
    values: Vec<Expression>,
    args: &[Expression],
    ctx: &mut Evaluation<'_>,
) -> Option<Expression> {
    let length = values.len();
    let (start, end) = match args {
        [] => (0, length),
        [start] => (position(ctx.value(start)?, length)?, length),
        [start, end] => (
            position(ctx.value(start)?, length)?,
            position(ctx.value(end)?, length)?,
        ),
        _ => return None,
    };
    Some(Expression::Array(
        values.into_iter().take(end).skip(start).collect(),
    ))
}

fn position(value: Expression, length: usize) -> Option<usize> {
    let Expression::Number(text) = value else {
        return None;
    };
    let number = text.parse::<i128>().ok()?;
    let length = i128::try_from(length).ok()?;
    let from_start = if number < 0 {
        length.checked_add(number)?
    } else {
        number
    };
    usize::try_from(from_start.clamp(0, length)).ok()
}
