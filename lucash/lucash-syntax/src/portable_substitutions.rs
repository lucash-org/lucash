//! Rejects Lucash syntax hidden inside command substitutions.
//!
//! `translate` does not rewrite text inside `$( … )` or backticks; the Lucash
//! runtime translates that text when it runs the substitution. Plain Bash
//! does not, so the portable target must inspect every substitution at any
//! depth and fail closed if any would translate.

use brush_parser::{
    ParserOptions, Token,
    word::{ParameterExpr, WordPiece, WordPieceWithSource},
};

use crate::{portable::Error, tokens};

const MAX_DEPTH: usize = 32;

/// Rejects command substitutions containing Lucash syntax or reserved runtime
/// syntax at any nesting depth.
pub fn check(source: &str) -> Result<(), Error> {
    check_text(source, None, 0)
}

fn check_text(text: &str, outer_line: Option<usize>, depth: usize) -> Result<(), Error> {
    if depth >= MAX_DEPTH {
        return Err(Error::at(
            outer_line.unwrap_or(1),
            "command substitution nesting is too deep for the Bash target",
        ));
    }
    let Some(list) = tokens::of(text) else {
        return Ok(());
    };
    for (index, token) in list.iter().enumerate() {
        let Token::Word(word, span) = token else {
            continue;
        };
        if is_quoted_heredoc(&list, index) {
            continue;
        }
        let line = outer_line.unwrap_or(span.start.line);
        check_word(word, line, depth)?;
    }
    Ok(())
}

fn is_quoted_heredoc(list: &[Token], index: usize) -> bool {
    let is_heredoc = matches!(
        tokens::before(list, index, 2),
        Some(Token::Operator(operator, _)) if operator == "<<" || operator == "<<-"
    );
    if !is_heredoc {
        return false;
    }
    matches!(
        tokens::before(list, index, 1),
        Some(Token::Word(delimiter, _)) if delimiter.contains(['\'', '"', '\\'])
    )
}

fn check_word(word: &str, line: usize, depth: usize) -> Result<(), Error> {
    if !word.contains(['$', '`']) {
        return Ok(());
    }
    let Ok(pieces) = brush_parser::word::parse(word, &ParserOptions::default()) else {
        return Ok(());
    };
    check_pieces(&pieces, line, depth)
}

fn check_pieces(pieces: &[WordPieceWithSource], line: usize, depth: usize) -> Result<(), Error> {
    for piece in pieces {
        match &piece.piece {
            WordPiece::CommandSubstitution(inner)
            | WordPiece::BackquotedCommandSubstitution(inner) => {
                check_substitution(inner, line, depth)?;
            }
            WordPiece::DoubleQuotedSequence(inner)
            | WordPiece::GettextDoubleQuotedSequence(inner) => {
                check_pieces(inner, line, depth)?;
            }
            WordPiece::ArithmeticExpression(expression) => {
                check_word(&expression.value, line, depth)?;
            }
            WordPiece::ParameterExpansion(expression) => {
                check_parameter(expression, line, depth)?;
            }
            WordPiece::Text(_)
            | WordPiece::SingleQuotedText(_)
            | WordPiece::AnsiCQuotedText(_)
            | WordPiece::TildeExpansion(_)
            | WordPiece::EscapeSequence(_) => {}
        }
    }
    Ok(())
}

fn check_substitution(inner: &str, line: usize, depth: usize) -> Result<(), Error> {
    crate::portable::check_reserved_at(inner, line)?;
    if crate::translate(inner) != inner {
        return Err(Error::at(
            line,
            "Lucash syntax inside command substitution is not supported by the Bash target",
        ));
    }
    check_text(inner, Some(line), depth + 1)
}

fn check_parameter(expression: &ParameterExpr, line: usize, depth: usize) -> Result<(), Error> {
    for word in parameter_words(expression) {
        check_word(word, line, depth)?;
    }
    Ok(())
}

fn parameter_words(expression: &ParameterExpr) -> Vec<&str> {
    match expression {
        ParameterExpr::Substring { offset, length, .. } => std::iter::once(offset.value.as_str())
            .chain(length.as_ref().map(|item| item.value.as_str()))
            .collect(),
        ParameterExpr::ReplaceSubstring {
            pattern,
            replacement,
            ..
        } => std::iter::once(pattern.as_str())
            .chain(replacement.as_deref())
            .collect(),
        ParameterExpr::UseDefaultValues { .. }
        | ParameterExpr::AssignDefaultValues { .. }
        | ParameterExpr::IndicateErrorIfNullOrUnset { .. }
        | ParameterExpr::UseAlternativeValue { .. }
        | ParameterExpr::RemoveSmallestSuffixPattern { .. }
        | ParameterExpr::RemoveLargestSuffixPattern { .. }
        | ParameterExpr::RemoveSmallestPrefixPattern { .. }
        | ParameterExpr::RemoveLargestPrefixPattern { .. }
        | ParameterExpr::UppercaseFirstChar { .. }
        | ParameterExpr::UppercasePattern { .. }
        | ParameterExpr::LowercaseFirstChar { .. }
        | ParameterExpr::LowercasePattern { .. } => {
            single_parameter_word(expression).into_iter().collect()
        }
        ParameterExpr::Parameter { .. }
        | ParameterExpr::ParameterLength { .. }
        | ParameterExpr::Transform { .. }
        | ParameterExpr::VariableNames { .. }
        | ParameterExpr::MemberKeys { .. } => Vec::new(),
    }
}

fn single_parameter_word(expression: &ParameterExpr) -> Option<&str> {
    match expression {
        ParameterExpr::UseDefaultValues { default_value, .. }
        | ParameterExpr::AssignDefaultValues { default_value, .. } => default_value.as_deref(),
        ParameterExpr::IndicateErrorIfNullOrUnset { error_message, .. } => error_message.as_deref(),
        ParameterExpr::UseAlternativeValue {
            alternative_value, ..
        } => alternative_value.as_deref(),
        ParameterExpr::RemoveSmallestSuffixPattern { pattern, .. }
        | ParameterExpr::RemoveLargestSuffixPattern { pattern, .. }
        | ParameterExpr::RemoveSmallestPrefixPattern { pattern, .. }
        | ParameterExpr::RemoveLargestPrefixPattern { pattern, .. }
        | ParameterExpr::UppercaseFirstChar { pattern, .. }
        | ParameterExpr::UppercasePattern { pattern, .. }
        | ParameterExpr::LowercaseFirstChar { pattern, .. }
        | ParameterExpr::LowercasePattern { pattern, .. } => pattern.as_deref(),
        ParameterExpr::Parameter { .. }
        | ParameterExpr::ParameterLength { .. }
        | ParameterExpr::Substring { .. }
        | ParameterExpr::Transform { .. }
        | ParameterExpr::ReplaceSubstring { .. }
        | ParameterExpr::VariableNames { .. }
        | ParameterExpr::MemberKeys { .. } => None,
    }
}
