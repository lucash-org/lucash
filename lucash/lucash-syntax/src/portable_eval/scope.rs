//! Borrowed lexical scope frames for bounded arrow evaluation.

use crate::expression::Expression;

use super::Bindings;

pub(super) enum Scope<'a> {
    Root(&'a Bindings),
    Frame {
        parent: &'a Self,
        entries: &'a [(String, Expression)],
    },
}

impl Scope<'_> {
    pub(super) fn get(&self, name: &str) -> Option<&Expression> {
        match self {
            Self::Root(bindings) => bindings.get(name),
            Self::Frame { parent, entries } => entries
                .iter()
                .rev()
                .find_map(|(key, value)| (key == name).then_some(value))
                .or_else(|| parent.get(name)),
        }
    }
}
