//! Type information for one translated scalar declaration.

use crate::Diagnostic;
use lucash_syntax::types::Type;

/// The words of a translated `const` or `var`:
/// `__lucash_declare KIND NAME TYPE EXPRESSION FILE LINE`.
pub struct Declaration<'program> {
    pub kind: String,
    pub name: &'program str,
    pub type_text: String,
    pub expression: String,
    pub line: usize,
    pub(super) column: usize,
}

impl<'program> Declaration<'program> {
    /// Returns the declaration of a `__lucash_declare` command, or `None`
    /// for another command.
    pub fn of(command: &'program brush_parser::ast::SimpleCommand) -> Option<Self> {
        let command_name = command.word_or_name.as_ref()?;
        if command_name.value != "__lucash_declare" {
            return None;
        }
        let mut words = crate::arguments(command);
        let kind = brush_parser::unquote_str(&words.next()?.value);
        let name = words.next()?.value.as_str();
        let type_text = brush_parser::unquote_str(&words.next()?.value);
        let expression = brush_parser::unquote_str(&words.next()?.value);
        let start = &command_name.loc.as_ref()?.start;
        Some(Self {
            kind,
            name,
            type_text,
            expression,
            line: start.line,
            column: start.column,
        })
    }

    /// Returns the type of a name without a type: a `const` keeps its
    /// literal type, and a `var` widens it.
    pub(super) fn untyped(&self, found: &Type) -> Type {
        if self.kind == "var" {
            return crate::integer_types::widen_mutable(found);
        }
        found.clone()
    }

    pub(super) fn error(&self, file: &str, value: &Type, declared: &Type) -> Diagnostic {
        let message = format!(
            "`{}` must be {}, but the value is {}",
            self.name,
            declared.noun(),
            value.noun()
        );
        Diagnostic::at(file, self.line, self.column, message)
    }
}
