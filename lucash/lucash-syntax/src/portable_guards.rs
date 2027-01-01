//! Runtime preconditions supported by strict standalone Bash.

use crate::{
    contract::{ClauseKind, Contract},
    declaration::single_quoted,
    expression::{self, Expression, Operator},
    portable::Error,
    portable_constants,
    portable_values::literal_text,
};
use std::collections::BTreeMap;

/// Lower strict supported contract guards on their original lines.
pub fn guards(contracts: &[Contract]) -> Result<BTreeMap<usize, String>, Error> {
    let mut guards = BTreeMap::new();
    for contract in contracts {
        for clause in &contract.clauses {
            if clause.kind == ClauseKind::Ensures {
                return Err(Error::at(
                    clause.line,
                    "ensures requires the Lucash runtime",
                ));
            }
            let expression = expression::parse(&clause.expression)
                .map_err(|_| Error::at(clause.line, "invalid contract expression"))?;
            let test = portable_constants::test(&expression)
                .or_else(|| string_test(&expression, contract))
                .ok_or_else(|| {
                    Error::at(
                        clause.line,
                        "only string equality preconditions are supported by the Bash target",
                    )
                })?;
            let message = single_quoted(&format!(
                "{}: requires {}",
                contract.name, clause.expression
            ));
            guards.insert(
                clause.line,
                format!("  {test} || {{ builtin printf '%s\\n' {message} >&2; builtin exit 2; }}"),
            );
        }
    }
    Ok(guards)
}

fn string_test(expression: &Expression, contract: &Contract) -> Option<String> {
    let Expression::Binary {
        operator,
        left,
        right,
    } = expression
    else {
        return None;
    };
    let op = if *operator == Operator::Equal {
        "="
    } else if *operator == Operator::NotEqual {
        "!="
    } else {
        return None;
    };
    let left = string_word(left, contract)?;
    let right = string_word(right, contract)?;
    Some(format!("builtin test {left} {op} {right}"))
}

fn string_word(expression: &Expression, contract: &Contract) -> Option<String> {
    if let Some(text) = literal_text(expression) {
        return Some(text);
    }
    let Expression::Name(name) = expression else {
        return None;
    };
    contract
        .parameters
        .iter()
        .any(|parameter| {
            parameter.name == *name && parameter.type_name == "string" && !parameter.rest
        })
        .then(|| format!("\"${{{name}}}\""))
}
