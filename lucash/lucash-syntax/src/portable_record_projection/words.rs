//! Prove only quoted, ordinary field and array reads in output words.

use super::decoder::{Fields, field_name};
use crate::{declaration::single_quoted, portable_boundary::shell::literal, tokens};
use brush_parser::{
    ParserOptions, Token,
    word::{Parameter, ParameterExpr, WordPiece, WordPieceWithSource},
};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn argument(word: &str) -> bool {
    literal(word).is_some()
        || brush_parser::word::parse(word, &ParserOptions::default()).is_ok_and(|parts| {
            matches!(parts.as_slice(), [part] if matches!(&part.piece, WordPiece::DoubleQuotedSequence(inner)
                if matches!(inner.as_slice(), [item] if matches!(&item.piece, WordPiece::ParameterExpansion(ParameterExpr::Parameter { parameter: Parameter::Positional(_), indirect: false })))))
        })
}

pub(super) fn template(raw: &str, scalars: &BTreeSet<String>) -> bool {
    if literal(raw).is_some() {
        return true;
    }
    brush_parser::word::parse(raw, &ParserOptions::default()).is_ok_and(|parts| {
        matches!(parts.as_slice(), [part] if matches!(&part.piece, WordPiece::DoubleQuotedSequence(inner)
            if inner.iter().all(|piece| template_piece(piece, scalars))))
    })
}

fn template_piece(part: &WordPieceWithSource, scalars: &BTreeSet<String>) -> bool {
    matches!(
        &part.piece,
        WordPiece::Text(_) | WordPiece::EscapeSequence(_)
    ) || matches!(&part.piece, WordPiece::ParameterExpansion(ParameterExpr::Parameter {
            parameter: Parameter::Named(name), indirect: false
        }) if scalars.contains(name))
}

pub(super) fn output(
    text: &str,
    scalars: &BTreeSet<String>,
    arrays: &BTreeSet<String>,
    records: &BTreeMap<String, Fields>,
) -> Option<String> {
    let list = tokens::of(text)?;
    let [Token::Word(command, _), args @ ..] = list.as_slice() else {
        return None;
    };
    if command != "echo" {
        return None;
    }
    let words = args
        .iter()
        .map(|token| {
            let Token::Word(word, _) = token else {
                return None;
            };
            output_word(word, scalars, arrays, records)
        })
        .collect::<Option<Vec<_>>>()?;
    Some(format!("echo {}", words.join(" ")))
}

fn output_word(
    word: &str,
    scalars: &BTreeSet<String>,
    arrays: &BTreeSet<String>,
    records: &BTreeMap<String, Fields>,
) -> Option<String> {
    if let Some(text) = literal(word) {
        return Some(single_quoted(&text));
    }
    let parsed = brush_parser::word::parse(word, &ParserOptions::default()).ok()?;
    let [part] = parsed.as_slice() else {
        return None;
    };
    let WordPiece::DoubleQuotedSequence(inner) = &part.piece else {
        return None;
    };
    if inner.is_empty() {
        return Some("''".to_owned());
    }
    inner
        .iter()
        .map(|piece| match &piece.piece {
            WordPiece::Text(text) => Some(single_quoted(text)),
            WordPiece::ParameterExpansion(expr) => read(expr, scalars, arrays, records),
            WordPiece::SingleQuotedText(_)
            | WordPiece::AnsiCQuotedText(_)
            | WordPiece::DoubleQuotedSequence(_)
            | WordPiece::GettextDoubleQuotedSequence(_)
            | WordPiece::TildeExpansion(_)
            | WordPiece::CommandSubstitution(_)
            | WordPiece::BackquotedCommandSubstitution(_)
            | WordPiece::EscapeSequence(_)
            | WordPiece::ArithmeticExpression(_) => None,
        })
        .collect()
}

fn read(
    expr: &ParameterExpr,
    scalars: &BTreeSet<String>,
    arrays: &BTreeSet<String>,
    records: &BTreeMap<String, Fields>,
) -> Option<String> {
    if let ParameterExpr::ParameterLength {
        parameter: Parameter::NamedWithAllIndices { name, .. },
        indirect: false,
    } = expr
        && arrays.contains(name)
    {
        return Some(format!("\"${{#{name}[@]}}\""));
    }
    let ParameterExpr::Parameter {
        parameter,
        indirect: false,
    } = expr
    else {
        return None;
    };
    match parameter {
        Parameter::Named(name) if scalars.contains(name) => Some(format!("\"${{{name}}}\"")),
        Parameter::NamedWithIndex { name, index } => indexed(name, index, arrays, records),
        Parameter::Named(_)
        | Parameter::Positional(_)
        | Parameter::Special(_)
        | Parameter::NamedWithAllIndices { .. } => None,
    }
}

fn indexed(
    name: &str,
    index: &str,
    arrays: &BTreeSet<String>,
    records: &BTreeMap<String, Fields>,
) -> Option<String> {
    if let Some(fields) = records.get(name) {
        fields.get(index)?;
        return Some(format!("\"${{{}}}\"", field_name(name, index)));
    }
    if arrays.contains(name)
        && index.len() <= 18
        && index.bytes().all(|byte| byte.is_ascii_digit())
        && (index == "0" || !index.starts_with('0'))
        && !index.is_empty()
    {
        return Some(format!("\"${{{name}[{index}]}}\""));
    }
    None
}
