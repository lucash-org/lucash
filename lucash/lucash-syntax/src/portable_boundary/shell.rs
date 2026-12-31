//! Literal shell words, assignments and external command boundaries.

use std::collections::BTreeSet;

use crate::{declaration::single_quoted, expression::Expression, signature::identifier, tokens};
use brush_parser::{
    ParserOptions, Token,
    word::{WordPiece, WordPieceWithSource},
};

/// Decode a literal shell word without evaluating it.
pub fn literal(word: &str) -> Option<String> {
    let parts = brush_parser::word::parse(word, &ParserOptions::default()).ok()?;
    literal_parts(&parts, Quoting::Unquoted, 0)
}

#[derive(Clone, Copy)]
enum Quoting {
    Unquoted,
    Quoted,
}

fn literal_parts(parts: &[WordPieceWithSource], quoting: Quoting, depth: usize) -> Option<String> {
    if depth >= 32 {
        return None;
    }
    parts
        .iter()
        .map(|part| match &part.piece {
            WordPiece::SingleQuotedText(text) => Some(text.clone()),
            WordPiece::Text(text)
                if matches!(quoting, Quoting::Quoted) || text.chars().all(safe_plain) =>
            {
                Some(text.clone())
            }
            WordPiece::DoubleQuotedSequence(inner) => {
                literal_parts(inner, Quoting::Quoted, depth + 1)
            }
            WordPiece::Text(_)
            | WordPiece::AnsiCQuotedText(_)
            | WordPiece::GettextDoubleQuotedSequence(_)
            | WordPiece::TildeExpansion(_)
            | WordPiece::ParameterExpansion(_)
            | WordPiece::CommandSubstitution(_)
            | WordPiece::BackquotedCommandSubstitution(_)
            | WordPiece::EscapeSequence(_)
            | WordPiece::ArithmeticExpression(_) => None,
        })
        .collect()
}

const fn safe_plain(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.' | '/' | ':' | ',' | '%' | '+' | '@')
}

/// Read an exact literal shell assignment without expansion.
pub fn assignment(text: &str) -> Option<(String, Expression)> {
    let (name, raw) = text.split_once('=')?;
    identifier(name)?;
    if let Some(body) = raw.strip_prefix('(').and_then(|raw| raw.strip_suffix(')')) {
        if !matches!(
            tokens::of(text)?.last(),
            Some(Token::Operator(op, _)) if op == ")"
        ) {
            return None;
        }
        let words = tokens::of(body)?;
        let values = words
            .iter()
            .map(|token| {
                let Token::Word(word, _) = token else {
                    return None;
                };
                Some(Expression::Text(literal(word)?))
            })
            .collect::<Option<Vec<_>>>()?;
        return Some((name.to_owned(), Expression::Array(values)));
    }
    let words = tokens::of(raw)?;
    if !matches!(words.as_slice(), [Token::Word(_, _)]) && !raw.is_empty() {
        return None;
    }
    Some((name.to_owned(), Expression::Text(literal(raw)?)))
}

pub(super) fn output_or_external(
    words: &[Token],
    projected: &BTreeSet<String>,
    exported: &BTreeSet<String>,
) -> Option<String> {
    let mut result = String::new();
    let mut start = 0;
    for (index, token) in words.iter().enumerate() {
        if let Token::Operator(operator, _) = token {
            if !matches!(operator.as_str(), "&&" | "||") {
                return None;
            }
            result.push_str(&command(words.get(start..index)?, projected, exported)?);
            result.push(' ');
            result.push_str(operator);
            result.push(' ');
            start = index + 1;
        }
    }
    result.push_str(&command(words.get(start..)?, projected, exported)?);
    Some(result)
}

fn command(
    words: &[Token],
    projected: &BTreeSet<String>,
    exported: &BTreeSet<String>,
) -> Option<String> {
    let [Token::Word(name, _), args @ ..] = words else {
        return None;
    };
    let arguments = args
        .iter()
        .map(|token| {
            let Token::Word(raw, _) = token else {
                return None;
            };
            Some(single_quoted(&literal(raw)?))
        })
        .collect::<Option<Vec<_>>>()?
        .join(" ");
    if matches!(name.as_str(), "echo" | "true" | "false" | ":") {
        return Some(format!("{name} {arguments}"));
    }
    if exported.is_empty()
        || !projected.is_subset(exported)
        || identifier(name).is_none()
        || forbidden_builtin(name)
    {
        return None;
    }
    let word = single_quoted(name);
    Some(format!(
        "case \"$(builtin type -t {word})\" in (file) builtin command {word} {arguments};; (*) builtin printf '%s\\n' 'Bash target: expected an external command' >&2; builtin exit 2;; esac"
    ))
}

const FORBIDDEN_BUILTINS: &[&str] = &[
    "alias",
    "bg",
    "bind",
    "break",
    "builtin",
    "caller",
    "cd",
    "command",
    "compgen",
    "complete",
    "compopt",
    "continue",
    "declare",
    "dirs",
    "disown",
    "enable",
    "eval",
    "exec",
    "exit",
    "export",
    "fc",
    "fg",
    "getopts",
    "hash",
    "help",
    "history",
    "jobs",
    "kill",
    "let",
    "local",
    "logout",
    "mapfile",
    "popd",
    "printf",
    "pushd",
    "pwd",
    "read",
    "readarray",
    "readonly",
    "return",
    "set",
    "shift",
    "shopt",
    "source",
    "suspend",
    "test",
    "times",
    "trap",
    "type",
    "typeset",
    "ulimit",
    "umask",
    "unalias",
    "unset",
    "wait",
];

fn forbidden_builtin(name: &str) -> bool {
    FORBIDDEN_BUILTINS.contains(&name)
}
