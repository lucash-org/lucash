//! Effect-free methods used when folding immutable declaration prefixes.

use crate::{
    expression::Expression,
    portable_eval::{Evaluation, text},
};

pub fn call(
    receiver: Expression,
    method: &str,
    args: &[Expression],
    ctx: &mut Evaluation<'_>,
) -> Option<Expression> {
    match receiver {
        Expression::Text(value) => string(&value, method, args, ctx),
        Expression::Array(values) => array(values, method, args, ctx),
        Expression::Record(entries) if args.is_empty() => record(entries, method),
        Expression::Number(_)
        | Expression::Boolean(_)
        | Expression::Null
        | Expression::Record(_)
        | Expression::Template(_)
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
        | Expression::Binary { .. } => None,
    }
}

fn string(
    value: &str,
    method: &str,
    args: &[Expression],
    ctx: &mut Evaluation<'_>,
) -> Option<Expression> {
    let arg = match args {
        [] => None,
        [arg] => Some(ctx.value(arg)?),
        _ => return None,
    };
    match (method, arg) {
        ("trim", None) => Some(Expression::Text(value.trim().to_owned())),
        ("toUpperCase", None) => Some(Expression::Text(value.to_uppercase())),
        ("toLowerCase", None) => Some(Expression::Text(value.to_lowercase())),
        ("startsWith", Some(Expression::Text(prefix))) => {
            Some(Expression::Boolean(value.starts_with(&prefix)))
        }
        ("endsWith", Some(Expression::Text(suffix))) => {
            Some(Expression::Boolean(value.ends_with(&suffix)))
        }
        ("includes", Some(Expression::Text(part))) => {
            Some(Expression::Boolean(value.contains(&part)))
        }
        ("split", None) => Some(Expression::Array(vec![Expression::Text(value.to_owned())])),
        ("split", Some(Expression::Text(separator))) => {
            let parts: Vec<String> = if separator.is_empty() {
                value.chars().take(1025).map(String::from).collect()
            } else {
                value
                    .split(&separator)
                    .take(1025)
                    .map(str::to_owned)
                    .collect()
            };
            (parts.len() <= 1024)
                .then(|| Expression::Array(parts.into_iter().map(Expression::Text).collect()))
        }
        _ => None,
    }
}

fn record(entries: Vec<(String, Expression)>, method: &str) -> Option<Expression> {
    let values = match method {
        "keys" => entries
            .into_iter()
            .map(|(key, _)| Expression::Text(key))
            .collect(),
        "values" => entries.into_iter().map(|(_, value)| value).collect(),
        _ => return None,
    };
    Some(Expression::Array(values))
}

fn array(
    values: Vec<Expression>,
    method: &str,
    args: &[Expression],
    ctx: &mut Evaluation<'_>,
) -> Option<Expression> {
    match (method, args) {
        ("filter" | "map" | "find" | "some" | "every", [arrow]) => {
            transform(values, method, arrow, ctx)
        }
        ("reduce", [arrow, first]) => reduce(values, arrow, Some(first), ctx),
        ("reduce", [arrow]) if ctx.erased() => reduce(values, arrow, None, ctx),
        ("sort", []) => crate::portable_eval_order::sort(values),
        ("slice", args) => crate::portable_eval_order::slice(values, args, ctx),
        ("join", []) => join(&values, ","),
        ("join", [arg]) => {
            let Expression::Text(separator) = ctx.value(arg)? else {
                return None;
            };
            join(&values, &separator)
        }
        ("includes", [arg]) => includes(&values, &ctx.value(arg)?),
        _ => None,
    }
}

fn reduce(
    values: Vec<Expression>,
    arrow: &Expression,
    first: Option<&Expression>,
    ctx: &mut Evaluation<'_>,
) -> Option<Expression> {
    if !matches!(arrow, Expression::Arrow { .. }) {
        return None;
    }
    let mut items = values.into_iter().enumerate();
    let mut total = match first {
        Some(first) => ctx.value(first)?,
        None => items.next()?.1,
    };
    for (at, value) in items {
        total = apply(
            arrow,
            &[total, value, Expression::Number(at.to_string())],
            ctx,
        )?;
    }
    Some(total)
}

fn includes(values: &[Expression], wanted: &Expression) -> Option<Expression> {
    for value in values {
        let expression = Expression::Binary {
            operator: crate::expression::Operator::Equal,
            left: Box::new(value.clone()),
            right: Box::new(wanted.clone()),
        };
        if crate::portable_constants::fold(&expression, 0)?
            == crate::portable_constants::Constant::Boolean(true)
        {
            return Some(Expression::Boolean(true));
        }
    }
    Some(Expression::Boolean(false))
}

fn join(values: &[Expression], separator: &str) -> Option<Expression> {
    let texts = values.iter().map(text).collect::<Option<Vec<_>>>()?;
    let bytes = texts
        .iter()
        .try_fold(0usize, |total, item| total.checked_add(item.len()))?
        .checked_add(separator.len().checked_mul(texts.len().saturating_sub(1))?)?;
    (bytes <= 1_048_576).then(|| Expression::Text(texts.join(separator)))
}

fn transform(
    values: Vec<Expression>,
    method: &str,
    arrow: &Expression,
    ctx: &mut Evaluation<'_>,
) -> Option<Expression> {
    if !matches!(arrow, Expression::Arrow { .. }) {
        return None;
    }
    let mut out = Vec::new();
    for (at, value) in values.into_iter().enumerate() {
        let evaluated = apply(
            arrow,
            &[value.clone(), Expression::Number(at.to_string())],
            ctx,
        )?;
        if method == "map" {
            out.push(evaluated);
            continue;
        }
        let Expression::Boolean(flag) = evaluated else {
            return None;
        };
        match (method, flag) {
            ("filter", true) => out.push(value),
            ("find", true) => return Some(value),
            ("some", true) => return Some(Expression::Boolean(true)),
            ("every", false) => return Some(Expression::Boolean(false)),
            _ => {}
        }
    }
    match method {
        "find" => Some(Expression::Null),
        "some" => Some(Expression::Boolean(false)),
        "every" => Some(Expression::Boolean(true)),
        "map" | "filter" => Some(Expression::Array(out)),
        _ => None,
    }
}

fn apply(
    arrow: &Expression,
    values: &[Expression],
    ctx: &mut Evaluation<'_>,
) -> Option<Expression> {
    let Expression::Arrow { parameters, body } = arrow else {
        return None;
    };
    if parameters.len() > values.len()
        || parameters
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len()
            != parameters.len()
    {
        return None;
    }
    ctx.arrow(body, parameters, values)
}
