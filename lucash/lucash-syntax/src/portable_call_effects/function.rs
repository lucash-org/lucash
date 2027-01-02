//! Restrict captured functions to scalar updates and one proven final output
//! operation, or a boolean test. Never capture an effectful function itself.

use super::{CAPTURE, evaluate::Kind, shell};
use crate::portable_record_projection::increment::{self, Scope};
use std::collections::BTreeSet;

pub(super) struct Function {
    pub(super) kind: Kind,
    pub(super) arity: usize,
}

pub(super) struct Active {
    name: String,
    kind: Kind,
    params: BTreeSet<String>,
    terminal: bool,
}

impl Active {
    pub(super) fn new(name: &str, kind: Kind, params: BTreeSet<String>) -> Self {
        Self {
            name: name.to_owned(),
            kind,
            params,
            terminal: false,
        }
    }

    pub(super) fn finish(self) -> Option<(String, Function)> {
        self.terminal.then_some({
            (
                self.name,
                Function {
                    kind: self.kind,
                    arity: self.params.len(),
                },
            )
        })
    }

    pub(super) fn line(&mut self, text: &str, globals: &BTreeSet<String>) -> Option<String> {
        if self.terminal {
            return None;
        }
        let names = globals
            .union(&self.params)
            .cloned()
            .collect::<BTreeSet<_>>();
        if let Some((name, raw)) = text.split_once('=')
            && globals.contains(name)
            && !self.params.contains(name)
        {
            if increment::is_successor(name, raw) {
                return Some(increment::successor(name, Scope::ExistingWithLocalScratch));
            }
            if shell::word(raw, &names) {
                return Some(text.to_owned());
            }
            return None;
        }
        let output = match self.kind {
            Kind::Boolean => shell::boolean_test(text, &names)?,
            Kind::Text | Kind::Number => {
                if let Some(args) = shell::echo(text, &names) {
                    format!("{CAPTURE}=\"$(builtin echo {args})\"")
                } else {
                    shell::case_echo(text, &names)?
                }
            }
        };
        self.terminal = true;
        Some(output)
    }
}
