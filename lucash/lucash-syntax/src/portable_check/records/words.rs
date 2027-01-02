//! Word-level checks reject indirect and arithmetic expansion paths.

use super::{Checker, decimal_index, record_error};

#[derive(Clone, Copy, PartialEq, Eq)]
enum AccessKind {
    Value,
    Length,
}
use crate::{portable::Error, signature::identifier};
use brush_parser::{
    ParserOptions,
    word::{Parameter, ParameterExpr, WordPiece, WordPieceWithSource},
};

/// The exact form of a folded loop word is shell-quoted literal text.
pub(super) fn literal_loop_word(word: &str) -> bool {
    word.starts_with('\'')
        && brush_parser::word::parse(word, &ParserOptions::default()).is_ok_and(|pieces| {
            pieces.iter().all(|piece| {
                matches!(
                    piece.piece,
                    WordPiece::SingleQuotedText(_) | WordPiece::EscapeSequence(_)
                )
            })
        })
}

impl Checker<'_> {
    pub(in crate::portable_check) fn check_record_word(
        &self,
        word: &str,
        line: usize,
    ) -> Result<(), Error> {
        if self.meta.record_lines.is_empty() || !word.contains(['$', '`']) {
            return Ok(());
        }
        if word.contains("$[") {
            return Err(record_error(line, "legacy arithmetic expansion"));
        }
        let pieces = brush_parser::word::parse(word, &ParserOptions::default())
            .map_err(|_| record_error(line, "unanalyzable word"))?;
        if self.record_pieces(&pieces, line, 0) {
            Ok(())
        } else {
            Err(record_error(line, "unsafe word expansion"))
        }
    }

    fn record_pieces(&self, pieces: &[WordPieceWithSource], line: usize, depth: usize) -> bool {
        depth < 64
            && pieces.iter().all(|piece| match &piece.piece {
                WordPiece::Text(_)
                | WordPiece::SingleQuotedText(_)
                | WordPiece::AnsiCQuotedText(_)
                | WordPiece::EscapeSequence(_)
                | WordPiece::TildeExpansion(_)
                | WordPiece::CommandSubstitution(_)
                | WordPiece::BackquotedCommandSubstitution(_) => true,
                WordPiece::DoubleQuotedSequence(words)
                | WordPiece::GettextDoubleQuotedSequence(words) => {
                    self.record_pieces(words, line, depth + 1)
                }
                WordPiece::ParameterExpansion(expr) => self.record_parameter_expr(expr, line),
                WordPiece::ArithmeticExpression(_) => false,
            })
    }

    fn record_parameter_expr(&self, expr: &ParameterExpr, line: usize) -> bool {
        match expr {
            ParameterExpr::Parameter {
                parameter,
                indirect: false,
            } => self.record_parameter(parameter, line, AccessKind::Value),
            ParameterExpr::ParameterLength {
                parameter,
                indirect: false,
            } => self.record_parameter(parameter, line, AccessKind::Length),
            ParameterExpr::Parameter { .. }
            | ParameterExpr::ParameterLength { .. }
            | ParameterExpr::UseDefaultValues { .. }
            | ParameterExpr::AssignDefaultValues { .. }
            | ParameterExpr::IndicateErrorIfNullOrUnset { .. }
            | ParameterExpr::UseAlternativeValue { .. }
            | ParameterExpr::RemoveSmallestSuffixPattern { .. }
            | ParameterExpr::RemoveLargestSuffixPattern { .. }
            | ParameterExpr::RemoveSmallestPrefixPattern { .. }
            | ParameterExpr::RemoveLargestPrefixPattern { .. }
            | ParameterExpr::Substring { .. }
            | ParameterExpr::Transform { .. }
            | ParameterExpr::UppercaseFirstChar { .. }
            | ParameterExpr::UppercasePattern { .. }
            | ParameterExpr::LowercaseFirstChar { .. }
            | ParameterExpr::LowercasePattern { .. }
            | ParameterExpr::ToggleCaseFirstChar { .. }
            | ParameterExpr::ToggleCasePattern { .. }
            | ParameterExpr::ReplaceSubstring { .. }
            | ParameterExpr::FunctionSubstitution { .. }
            | ParameterExpr::MemberKeys { .. }
            | ParameterExpr::VariableNames { .. } => false,
        }
    }

    fn record_parameter(&self, parameter: &Parameter, line: usize, access: AccessKind) -> bool {
        match parameter {
            Parameter::Named(name) => self
                .meta
                .record_lines
                .get(name)
                .is_none_or(|declared| line > *declared),
            Parameter::NamedWithIndex { name, index } => {
                self.meta.record_lines.get(name).map_or_else(
                    || decimal_index(index),
                    |declared| {
                        line > *declared
                            && (identifier(index).is_some()
                                || index.strip_prefix('$').and_then(identifier).is_some())
                    },
                )
            }
            Parameter::NamedWithAllIndices { name, .. } => self
                .meta
                .record_lines
                .get(name)
                .is_none_or(|declared| line > *declared && access == AccessKind::Length),
            Parameter::Special(_) | Parameter::Positional(_) => true,
        }
    }
}
