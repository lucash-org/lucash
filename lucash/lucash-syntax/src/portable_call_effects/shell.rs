//! Shell words and commands with no hidden effects in the sealed subset.

use crate::{declaration::single_quoted, portable_boundary::shell::literal, tokens};
use brush_parser::{
    ParserOptions, Token,
    word::{Parameter, ParameterExpr, WordPiece},
};
use std::collections::BTreeSet;

pub(super) fn word(raw: &str, names: &BTreeSet<String>) -> bool {
    if literal(raw).is_some() {
        return true;
    }
    brush_parser::word::parse(raw, &ParserOptions::default()).is_ok_and(|parts| {
        matches!(parts.as_slice(), [part] if matches!(&part.piece, WordPiece::DoubleQuotedSequence(inner)
            if inner.iter().all(|piece| matches!(&piece.piece, WordPiece::Text(_) | WordPiece::EscapeSequence(_))
                || matches!(&piece.piece, WordPiece::ParameterExpansion(ParameterExpr::Parameter {
                    parameter: Parameter::Named(name), indirect: false
                }) if names.contains(name)))))
    })
}

pub(super) fn echo(text: &str, names: &BTreeSet<String>) -> Option<String> {
    let list = tokens::of(text)?;
    echo_tokens(&list, names)
}

pub(super) fn echo_tokens(list: &[Token], names: &BTreeSet<String>) -> Option<String> {
    let [Token::Word(command, _), args @ ..] = list else {
        return None;
    };
    if command != "echo" {
        return None;
    }
    let words = args
        .iter()
        .map(|token| {
            let Token::Word(raw, _) = token else {
                return None;
            };
            word(raw, names).then_some(raw.as_str())
        })
        .collect::<Option<Vec<_>>>()?;
    Some(words.join(" "))
}

pub(super) fn known_variable(raw: &str, names: &BTreeSet<String>) -> Option<String> {
    let raw = raw.strip_prefix('$')?;
    let name = if let Some(inner) = raw.strip_prefix('{') {
        inner.strip_suffix('}')?
    } else {
        raw
    };
    crate::signature::identifier(name)?;
    names.contains(name).then(|| format!("\"${{{name}}}\""))
}

pub(super) fn case_echo(text: &str, names: &BTreeSet<String>) -> Option<String> {
    let list = tokens::of(text)?;
    let [
        Token::Word(case_word, _),
        Token::Word(raw, _),
        Token::Word(in_word, _),
        tail @ ..,
        Token::Word(end, _),
    ] = list.as_slice()
    else {
        return None;
    };
    if case_word != "case" || in_word != "in" || end != "esac" {
        return None;
    }
    let value = known_variable(raw, names)?;
    let mut result = Vec::new();
    let mut remaining = tail;
    while !remaining.is_empty() {
        let (branch, rest) = case_branch(remaining, names)?;
        result.push(branch);
        remaining = rest;
    }
    if result.is_empty() {
        return None;
    }
    Some(format!("case {value} in {} esac", result.join(" ")))
}

fn case_branch<'tokens>(
    remaining: &'tokens [Token],
    names: &BTreeSet<String>,
) -> Option<(String, &'tokens [Token])> {
    let [
        Token::Word(pattern, _),
        Token::Operator(close, _),
        after @ ..,
    ] = remaining
    else {
        return None;
    };
    if close != ")" {
        return None;
    }
    let separator = after
        .iter()
        .position(|token| matches!(token, Token::Operator(op, _) if op == ";;"))?;
    let args = echo_tokens(after.get(..separator)?, names)?;
    let pattern = if pattern == "*" {
        "*".to_owned()
    } else if pattern == "esac" {
        return None;
    } else {
        single_quoted(&literal(pattern)?)
    };
    let branch = format!("{pattern}) {}=\"$(builtin echo {args})\";;", super::CAPTURE);
    Some((branch, after.get(separator + 1..)?))
}

pub(super) fn boolean_test(text: &str, names: &BTreeSet<String>) -> Option<String> {
    let list = tokens::of(text)?;
    let [
        Token::Word(open, _),
        Token::Word(raw, _),
        Token::Word(op, _),
        Token::Word(pattern, _),
        Token::Word(close, _),
    ] = list.as_slice()
    else {
        return None;
    };
    if open != "[[" || op != "==" || close != "]]" {
        return None;
    }
    let value = known_variable(raw, names)?;
    if !pattern
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.' | '*' | '?'))
    {
        return None;
    }
    Some(format!("[[ {value} == {pattern} ]]"))
}
