//! Spanned YAML DOM types produced by the bounded parser.

use std::rc::Rc;

use saphyr_parser::{ScalarStyle, Span};

/// A YAML node with its source span and logical subtree size.
#[derive(Debug)]
pub(super) struct Node {
    pub(super) kind: Kind,
    pub(super) span: Span,
    pub(super) logical_nodes: usize,
}

/// The payload of a parsed YAML node.
#[derive(Debug)]
pub(super) enum Kind {
    Scalar { value: String, style: ScalarStyle },
    Sequence(Vec<Rc<Node>>),
    Mapping(Vec<(Rc<Node>, Rc<Node>)>),
}

/// A YAML parsing or resource-bound failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ParseError {
    pub(super) line: usize,
    pub(super) column: usize,
    pub(super) message: String,
}

impl Node {
    pub(super) const fn as_str(&self) -> Option<&str> {
        match &self.kind {
            Kind::Scalar { value, .. } => Some(value.as_str()),
            Kind::Sequence(_) | Kind::Mapping(_) => None,
        }
    }

    pub(super) const fn as_scalar(&self) -> Option<(&str, ScalarStyle)> {
        match &self.kind {
            Kind::Scalar { value, style } => Some((value.as_str(), *style)),
            Kind::Sequence(_) | Kind::Mapping(_) => None,
        }
    }

    pub(super) const fn as_seq(&self) -> Option<&[Rc<Self>]> {
        match &self.kind {
            Kind::Sequence(items) => Some(items.as_slice()),
            Kind::Scalar { .. } | Kind::Mapping(_) => None,
        }
    }

    pub(super) const fn as_map(&self) -> Option<&[(Rc<Self>, Rc<Self>)]> {
        match &self.kind {
            Kind::Mapping(entries) => Some(entries.as_slice()),
            Kind::Scalar { .. } | Kind::Sequence(_) => None,
        }
    }

    pub(super) fn get(&self, key: &str) -> Option<&Self> {
        self.as_map()?
            .iter()
            .rev()
            .find_map(|(entry_key, entry_val)| {
                entry_key
                    .as_str()
                    .filter(|name| *name == key)
                    .map(|_| entry_val.as_ref())
            })
    }

    pub(super) fn get_ci(&self, key: &str) -> Option<&Self> {
        self.as_map()?
            .iter()
            .rev()
            .find_map(|(entry_key, entry_val)| {
                entry_key
                    .as_str()
                    .filter(|name| name.eq_ignore_ascii_case(key))
                    .map(|_| entry_val.as_ref())
            })
    }

    pub(super) fn line(&self) -> usize {
        self.span.start.line().max(1)
    }

    pub(super) fn column(&self) -> usize {
        self.span.start.col().saturating_add(1)
    }
}
