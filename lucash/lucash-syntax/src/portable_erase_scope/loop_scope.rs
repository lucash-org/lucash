//! Dominating readonly text arrays and per-iteration iterator facts.

use brush_parser::ast::ForClauseCommand;

use super::{Hints, Walker};
use crate::{declaration::Declaration, expression::Expression, signature::identifier};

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
