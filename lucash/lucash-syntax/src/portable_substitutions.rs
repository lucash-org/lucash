//! Extracts and checks command substitutions at any nesting depth.
//!
//! `translate` does not rewrite text inside `$( … )` or backticks; the Lucash
//! runtime translates that text when it runs the substitution. Plain Bash
//! does not, so the portable target inspects every substitution (including
//! inside unquoted heredocs, double-quoted parameter expansions, and array
//! subscripts) using the outer program's declared names and fails closed if
//! any substitution contains Lucash syntax or cannot be parsed.

use brush_parser::{
    ParserOptions, Token,
    word::{Parameter, ParameterExpr, WordPiece, WordPieceWithSource},
};

use crate::{portable::Error, tokens, translator::Translator};

const MAX_DEPTH: usize = 32;

#[derive(Clone, Copy)]
enum QuoteMode {
    Unquoted,
    DoubleQuoted,
}

#[derive(Clone, Copy)]
enum HeredocKind {
    None,
    Quoted,
    Unquoted,
}

/// Rejects command substitutions containing Lucash syntax or reserved runtime
/// syntax at any nesting depth, using `outer` so outer declared names (such as
/// `.each` receivers) are recognized inside substitutions.
pub fn check(source: &str, outer: &Translator) -> Result<(), Error> {
    check_text(source, None, 0, outer)
}

/// Extracts all direct command substitution bodies from one shell word
/// (including double-quoted parameter expansions, array subscripts, and
/// arithmetic expressions).
pub fn extract_from_word(word: &str, line: usize) -> Result<Vec<String>, Error> {
    let mut found = Vec::new();
    collect_word(word, QuoteMode::Unquoted, line, &mut found)?;
    Ok(found)
}

/// Extracts all direct command substitution bodies from an unquoted heredoc.
pub fn extract_from_heredoc(body: &str, line: usize) -> Result<Vec<String>, Error> {
    let mut found = Vec::new();
    collect_word(body, QuoteMode::DoubleQuoted, line, &mut found)?;
    Ok(found)
}

fn check_text(
    text: &str,
    outer_line: Option<usize>,
    depth: usize,
    outer: &Translator,
) -> Result<(), Error> {
    if depth >= MAX_DEPTH {
        return Err(Error::at(
            outer_line.unwrap_or(1),
            "command substitution nesting is too deep for the Bash target",
        ));
    }
    let Some(list) = tokens::of(text) else {
        if let Some(line) = outer_line {
            return Err(Error::at(
                line,
                "command substitution could not be tokenized for the Bash target",
            ));
        }
        return Ok(());
    };
    for (index, token) in list.iter().enumerate() {
        let Token::Word(word, span) = token else {
            continue;
        };
        let mode = match heredoc_kind(&list, index) {
            HeredocKind::Quoted => continue,
            HeredocKind::Unquoted => QuoteMode::DoubleQuoted,
            HeredocKind::None => QuoteMode::Unquoted,
        };
        let line = outer_line.unwrap_or(span.start.line);
        let mut substitutions = Vec::new();
        collect_word(word, mode, line, &mut substitutions)?;
        for inner in substitutions {
            check_substitution(&inner, line, depth, outer)?;
        }
    }
    Ok(())
}

fn heredoc_kind(list: &[Token], index: usize) -> HeredocKind {
    let is_heredoc = matches!(
        tokens::before(list, index, 2),
        Some(Token::Operator(operator, _)) if operator == "<<" || operator == "<<-"
    );
    if !is_heredoc {
        return HeredocKind::None;
    }
    match tokens::before(list, index, 1) {
        Some(Token::Word(delimiter, _)) if delimiter.contains(['\'', '"', '\\']) => {
            HeredocKind::Quoted
        }
        _ => HeredocKind::Unquoted,
    }
}

fn check_substitution(
    inner: &str,
    line: usize,
    depth: usize,
    outer: &Translator,
) -> Result<(), Error> {
    crate::portable_reserved::check_reserved_at(inner, line)?;
    if outer.translate_nested(inner) != inner {
        return Err(Error::at(
            line,
            "Lucash syntax inside command substitution is not supported by the Bash target",
        ));
    }
    check_text(inner, Some(line), depth + 1, outer)
}

fn collect_word(
    word: &str,
    mode: QuoteMode,
    line: usize,
    found: &mut Vec<String>,
) -> Result<(), Error> {
    if !word.contains(['$', '`']) {
        return Ok(());
    }
    let options = ParserOptions::default();
    let parsed = match mode {
        QuoteMode::Unquoted => brush_parser::word::parse(word, &options),
        QuoteMode::DoubleQuoted => brush_parser::word::parse_heredoc(word, &options),
    };
    let pieces = parsed.map_err(|_| {
        Error::at(
            line,
            "word expansion could not be analyzed for the Bash target",
        )
    })?;
    collect_pieces(&pieces, mode, line, found)
}

fn collect_pieces(
    pieces: &[WordPieceWithSource],
    mode: QuoteMode,
    line: usize,
    found: &mut Vec<String>,
) -> Result<(), Error> {
    for piece in pieces {
        match &piece.piece {
            WordPiece::CommandSubstitution(inner)
            | WordPiece::BackquotedCommandSubstitution(inner) => {
                found.push(inner.clone());
            }
            WordPiece::DoubleQuotedSequence(inner)
            | WordPiece::GettextDoubleQuotedSequence(inner) => {
                collect_pieces(inner, QuoteMode::DoubleQuoted, line, found)?;
            }
            WordPiece::ArithmeticExpression(expression) => {
                collect_word(&expression.value, QuoteMode::DoubleQuoted, line, found)?;
            }
            WordPiece::ParameterExpansion(expression) => {
                collect_parameter(expression, mode, line, found)?;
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

fn collect_parameter(
    expression: &ParameterExpr,
    mode: QuoteMode,
    line: usize,
    found: &mut Vec<String>,
) -> Result<(), Error> {
    if let Some(index) = parameter_index(expression) {
        collect_word(index, mode, line, found)?;
    }
    for word in parameter_words(expression) {
        collect_word(word, mode, line, found)?;
    }
    Ok(())
}

fn parameter_index(expression: &ParameterExpr) -> Option<&str> {
    let parameter = match expression {
        ParameterExpr::Parameter { parameter, .. }
        | ParameterExpr::UseDefaultValues { parameter, .. }
        | ParameterExpr::AssignDefaultValues { parameter, .. }
        | ParameterExpr::IndicateErrorIfNullOrUnset { parameter, .. }
        | ParameterExpr::UseAlternativeValue { parameter, .. }
        | ParameterExpr::ParameterLength { parameter, .. }
        | ParameterExpr::RemoveSmallestSuffixPattern { parameter, .. }
        | ParameterExpr::RemoveLargestSuffixPattern { parameter, .. }
        | ParameterExpr::RemoveSmallestPrefixPattern { parameter, .. }
        | ParameterExpr::RemoveLargestPrefixPattern { parameter, .. }
        | ParameterExpr::Substring { parameter, .. }
        | ParameterExpr::Transform { parameter, .. }
        | ParameterExpr::UppercaseFirstChar { parameter, .. }
        | ParameterExpr::UppercasePattern { parameter, .. }
        | ParameterExpr::LowercaseFirstChar { parameter, .. }
        | ParameterExpr::LowercasePattern { parameter, .. }
        | ParameterExpr::ToggleCaseFirstChar { parameter, .. }
        | ParameterExpr::ToggleCasePattern { parameter, .. }
        | ParameterExpr::ReplaceSubstring { parameter, .. } => Some(parameter),
        ParameterExpr::VariableNames { .. }
        | ParameterExpr::FunctionSubstitution { .. }
        | ParameterExpr::MemberKeys { .. } => None,
    };
    match parameter? {
        Parameter::NamedWithIndex { index, .. } => Some(index.as_str()),
        Parameter::Positional(_)
        | Parameter::Special(_)
        | Parameter::Named(_)
        | Parameter::NamedWithAllIndices { .. } => None,
    }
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
        | ParameterExpr::LowercasePattern { .. }
        | ParameterExpr::ToggleCaseFirstChar { .. }
        | ParameterExpr::ToggleCasePattern { .. } => {
            single_parameter_word(expression).into_iter().collect()
        }
        ParameterExpr::FunctionSubstitution { command, .. } => vec![command.as_str()],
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
        | ParameterExpr::LowercasePattern { pattern, .. }
        | ParameterExpr::ToggleCaseFirstChar { pattern, .. }
        | ParameterExpr::ToggleCasePattern { pattern, .. } => pattern.as_deref(),
        ParameterExpr::Parameter { .. }
        | ParameterExpr::ParameterLength { .. }
        | ParameterExpr::Substring { .. }
        | ParameterExpr::Transform { .. }
        | ParameterExpr::ReplaceSubstring { .. }
        | ParameterExpr::FunctionSubstitution { .. }
        | ParameterExpr::VariableNames { .. }
        | ParameterExpr::MemberKeys { .. } => None,
    }
}
