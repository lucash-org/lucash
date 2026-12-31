//! Command substitutions in parsed Bash words and Lucash declaration expressions.

use crate::{Diagnostic, calls::Found, expansions, words};
use brush_parser::ast::SimpleCommand;
use lucash_syntax::expression::{self, Expression, TemplatePart};

pub(super) struct Source {
    pub(super) text: String,
    pub(super) line: usize,
    pub(super) column: usize,
}

impl Source {
    pub(super) fn relocate(&self, file: &str, error: Diagnostic) -> Diagnostic {
        if error.file() == file {
            error.moved_to(self.line, self.column)
        } else {
            error
        }
    }
}

pub(super) fn substitutions(found: &Found<'_>) -> Vec<Source> {
    let mut sources = Vec::new();
    for word in words::all_words(found) {
        let Some(span) = word.loc.as_ref() else {
            continue;
        };
        sources.extend(
            word_substitutions(&word.value)
                .into_iter()
                .map(|text| Source {
                    text,
                    line: span.start.line,
                    column: span.start.column,
                }),
        );
    }
    for command in &found.commands {
        let Some((expression, line, column)) = declaration_expression(command) else {
            continue;
        };
        sources.extend(
            expression_substitutions(&expression)
                .into_iter()
                .map(|text| Source { text, line, column }),
        );
    }
    sources
}

fn word_substitutions(word: &str) -> Vec<String> {
    let mut texts = Vec::new();
    let mut pending = vec![word.to_owned()];
    while let Some(value) = pending.pop() {
        pending.extend(expansions::conditional_words(&value));
        texts.extend(expansions::substitutions(&value));
    }
    texts
}

fn declaration_expression(command: &SimpleCommand) -> Option<(Expression, usize, usize)> {
    let keyword = command.word_or_name.as_ref()?;
    if keyword.value != "__lucash_declare" {
        return None;
    }
    let span = keyword.loc.as_ref()?;
    let expression = crate::arguments(command).nth(3)?;
    let expression = expression::parse(&brush_parser::unquote_str(&expression.value)).ok()?;
    Some((expression, span.start.line, span.start.column))
}

fn expression_substitutions(expression: &Expression) -> Vec<String> {
    let mut texts = Vec::new();
    let mut pending = vec![expression];
    while let Some(item) = pending.pop() {
        if let Expression::Template(parts) = item {
            texts.extend(parts.iter().filter_map(|part| match part {
                TemplatePart::Command(text) => Some(text.clone()),
                TemplatePart::Name(_) | TemplatePart::Text(_) | TemplatePart::Expression(_) => None,
            }));
        }
        pending.extend(item.children());
    }
    texts
}
