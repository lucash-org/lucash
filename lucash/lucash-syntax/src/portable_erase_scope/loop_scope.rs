//! Dominating readonly text arrays and per-iteration iterator facts.

use brush_parser::ast::{CommandPrefixOrSuffixItem, ForClauseCommand, SimpleCommand};

use super::{Hints, Walker};
use crate::{
    declaration::Declaration, expression::Expression, signature, signature::identifier, typed_local,
};

impl Walker<'_> {
    pub(super) fn for_loop(&mut self, clause: &ForClauseCommand, scope: &mut Hints) {
        let receiver = text_receiver(clause);
        scope.invalidate(&clause.variable_name);
        let mut eligible = receiver.is_some_and(|name| scope.text_array(name));
        for _ in 0..2 {
            let mut path = scope.clone();
            if eligible {
                path.bind_loop_text(&clause.variable_name);
            }
            self.list(&clause.body.list, &mut path);
            eligible &= path.loop_text(&clause.variable_name)
                && receiver.is_some_and(|name| path.text_array(name));
            scope.retain_shared(&path);
        }
    }
}

fn text_receiver(clause: &ForClauseCommand) -> Option<&str> {
    let [word] = clause.values.as_deref()? else {
        return None;
    };
    identifier(word.value.strip_prefix("\"${")?.strip_suffix("[@]}\"")?)
}

/// Only a literal homogeneous text array with an immutable binding supplies
/// iterator facts; computed or mutable arrays are not assumed stable.
pub(super) fn closed_text_array(decl: &Declaration<'_>) -> bool {
    decl.is_const()
        && matches!(decl.type_text(), "" | "string[]")
        && matches!(decl.expression(), Some(Expression::Array(items)) if items.iter().all(|item| matches!(item, Expression::Text(_))))
}

pub(super) fn standalone_local(text: &str) -> Option<typed_local::TypedLocal<'_>> {
    let edits = typed_local::edits(text);
    let [edit] = edits.as_slice() else {
        return None;
    };
    let form = text.trim();
    if text.get(edit.start..edit.end)? == form {
        typed_local::parse(form)
    } else {
        None
    }
}

pub(super) fn has_printf_v(command: &SimpleCommand, start: usize) -> bool {
    for item in command
        .suffix
        .iter()
        .flat_map(|suffix| suffix.0.iter())
        .skip(start)
    {
        let CommandPrefixOrSuffixItem::Word(word) = item else {
            continue;
        };
        if word.value.contains(['$', '`']) {
            return true;
        }
        let unquoted = brush_parser::unquote_str(&word.value);
        if unquoted == "--" || !unquoted.starts_with('-') {
            return false;
        }
        if unquoted.starts_with("-v") {
            return true;
        }
    }
    false
}

pub(super) fn parameter_binding(text: &str, column: usize) -> bool {
    signature::parse(text).is_some_and(|sig| {
        let lowered = sig.to_bash();
        lowered
            .find("{ local ")
            .and_then(|offset| lowered.get(..offset + 2))
            .is_some_and(|before| before.chars().count() + 1 == column)
    })
}
