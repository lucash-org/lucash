//! Bounded, span-preserving YAML 1.2 loader built on `saphyr-parser`.

use std::{collections::BTreeMap, rc::Rc};

use saphyr_parser::{Event, Marker, Parser, ScalarStyle, Span};

pub(super) use super::node::{Kind, Node, ParseError};

const MAX_DEPTH: usize = 64;
const MAX_EVENTS: usize = 200_000;
const MAX_LOGICAL_NODES: usize = 65_536;
const MAX_ALIAS_EXPANSIONS: usize = 512;
const MAX_FLOW_RETRIES: usize = 64;
const MAX_INDENT_PER_LINE: usize = 16;

enum Frame {
    Sequence {
        anchor: usize,
        start: Marker,
        items: Vec<Rc<Node>>,
        logical_nodes: usize,
    },
    Mapping {
        anchor: usize,
        start: Marker,
        entries: Vec<(Rc<Node>, Rc<Node>)>,
        pending_key: Option<Rc<Node>>,
        logical_nodes: usize,
    },
}

#[derive(Default)]
struct Loader {
    frames: Vec<Frame>,
    anchors: BTreeMap<usize, Rc<Node>>,
    documents: Vec<Rc<Node>>,
    events: usize,
    logical_nodes: usize,
    alias_expansions: usize,
}

/// Parses a single-document YAML file within strict depth, event, and alias bounds.
///
/// Tolerates GitHub Actions YAML 1.1 flow closers (`]` / `}`) indented at their
/// parent key column by indenting only the offending closer line without shifting
/// line numbers.
pub(super) fn parse(source: &str) -> Result<Option<Rc<Node>>, ParseError> {
    let first = parse_once(source);
    let Err(initial_error) = first else {
        return first;
    };
    if !is_flow_indent_error(&initial_error) {
        return Err(initial_error);
    }
    let mut patched = source.to_owned();
    let mut retried: BTreeMap<usize, usize> = BTreeMap::new();
    let mut current_error = initial_error;
    for _ in 0..MAX_FLOW_RETRIES {
        let count = retried.entry(current_error.line).or_insert(0);
        if *count >= MAX_INDENT_PER_LINE || !indent_flow_closer(&mut patched, current_error.line) {
            return Err(current_error);
        }
        *count = count.saturating_add(1);
        match parse_once(&patched) {
            Ok(node) => return Ok(node),
            Err(next_error) if is_flow_indent_error(&next_error) => current_error = next_error,
            Err(next_error) => return Err(next_error),
        }
    }
    Err(current_error)
}

fn is_flow_indent_error(error: &ParseError) -> bool {
    error.message == "invalid YAML: invalid indentation"
}

fn indent_flow_closer(source: &mut String, line_no: usize) -> bool {
    let mut lines: Vec<&str> = source.split('\n').collect();
    let Some(target) = lines.get(line_no.saturating_sub(1)).copied() else {
        return false;
    };
    let trimmed = target.trim_start();
    if !trimmed.starts_with(']') && !trimmed.starts_with('}') {
        return false;
    }
    let indented = format!(" {target}");
    if let Some(slot) = lines.get_mut(line_no.saturating_sub(1)) {
        *slot = indented.as_str();
        *source = lines.join("\n");
        return true;
    }
    false
}

fn parse_once(source: &str) -> Result<Option<Rc<Node>>, ParseError> {
    let mut loader = Loader::default();
    for item in Parser::new_from_str(source) {
        let (event, span) = item.map_err(|error| ParseError {
            line: error.marker().line().max(1),
            column: error.marker().col().saturating_add(1),
            message: format!("invalid YAML: {}", error.info()),
        })?;
        loader.handle(event, span)?;
    }
    if loader.documents.len() > 1 {
        let extra = loader.documents.get(1);
        return Err(ParseError {
            line: extra.map_or(1, |node| node.line()),
            column: extra.map_or(1, |node| node.column()),
            message: "YAML file contains multiple documents".to_owned(),
        });
    }
    Ok(loader.documents.into_iter().next())
}

impl Loader {
    fn handle(&mut self, event: Event<'_>, span: Span) -> Result<(), ParseError> {
        self.events = self.events.saturating_add(1);
        if self.events > MAX_EVENTS {
            return Err(error_at(span, "YAML event count exceeds limit"));
        }
        match event {
            Event::Nothing
            | Event::StreamStart
            | Event::StreamEnd
            | Event::DocumentStart(_)
            | Event::DocumentEnd => Ok(()),
            Event::Scalar(value, style, anchor, _) => {
                self.push_scalar((value.into_owned(), style), anchor, span)
            }
            Event::SequenceStart(anchor, _) => self.start_sequence(anchor, span),
            Event::SequenceEnd => self.finish_sequence(span),
            Event::MappingStart(anchor, _) => self.start_mapping(anchor, span),
            Event::MappingEnd => self.finish_mapping(span),
            Event::Alias(anchor) => self.push_alias(anchor, span),
        }
    }

    fn push_scalar(
        &mut self,
        (value, style): (String, ScalarStyle),
        anchor: usize,
        span: Span,
    ) -> Result<(), ParseError> {
        self.count_logical(1, span)?;
        let node = Rc::new(Node {
            kind: Kind::Scalar { value, style },
            span,
            logical_nodes: 1,
        });
        self.record_anchor(anchor, &node);
        self.attach(node);
        Ok(())
    }

    fn start_sequence(&mut self, anchor: usize, span: Span) -> Result<(), ParseError> {
        self.check_depth(span)?;
        self.frames.push(Frame::Sequence {
            anchor,
            start: span.start,
            items: Vec::new(),
            logical_nodes: 1,
        });
        Ok(())
    }

    fn finish_sequence(&mut self, span: Span) -> Result<(), ParseError> {
        let Some(Frame::Sequence {
            anchor,
            start,
            items,
            logical_nodes,
        }) = self.frames.pop()
        else {
            return Err(error_at(span, "invalid YAML: unexpected sequence end"));
        };
        self.count_logical(1, span)?;
        let node = Rc::new(Node {
            kind: Kind::Sequence(items),
            span: Span::new(start, span.end),
            logical_nodes,
        });
        self.record_anchor(anchor, &node);
        self.attach(node);
        Ok(())
    }

    fn start_mapping(&mut self, anchor: usize, span: Span) -> Result<(), ParseError> {
        self.check_depth(span)?;
        self.frames.push(Frame::Mapping {
            anchor,
            start: span.start,
            entries: Vec::new(),
            pending_key: None,
            logical_nodes: 1,
        });
        Ok(())
    }

    fn finish_mapping(&mut self, span: Span) -> Result<(), ParseError> {
        let Some(Frame::Mapping {
            anchor,
            start,
            entries,
            pending_key,
            logical_nodes,
        }) = self.frames.pop()
        else {
            return Err(error_at(span, "invalid YAML: unexpected mapping end"));
        };
        if pending_key.is_some() {
            return Err(error_at(span, "invalid YAML: mapping key without value"));
        }
        self.count_logical(1, span)?;
        let node = Rc::new(Node {
            kind: Kind::Mapping(entries),
            span: Span::new(start, span.end),
            logical_nodes,
        });
        self.record_anchor(anchor, &node);
        self.attach(node);
        Ok(())
    }

    fn push_alias(&mut self, anchor: usize, span: Span) -> Result<(), ParseError> {
        self.alias_expansions = self.alias_expansions.saturating_add(1);
        if self.alias_expansions > MAX_ALIAS_EXPANSIONS {
            return Err(error_at(span, "YAML alias expansion exceeds limit"));
        }
        let Some(target) = self.anchors.get(&anchor).map(Rc::clone) else {
            return Err(error_at(span, "invalid YAML: unknown alias anchor"));
        };
        self.count_logical(target.logical_nodes, span)?;
        self.attach(target);
        Ok(())
    }

    fn check_depth(&self, span: Span) -> Result<(), ParseError> {
        if self.frames.len() >= MAX_DEPTH {
            return Err(error_at(span, "YAML nesting exceeds 64 levels"));
        }
        Ok(())
    }

    fn count_logical(&mut self, added: usize, span: Span) -> Result<(), ParseError> {
        self.logical_nodes = self.logical_nodes.saturating_add(added);
        if self.logical_nodes > MAX_LOGICAL_NODES {
            return Err(error_at(span, "YAML node count exceeds limit"));
        }
        Ok(())
    }

    fn record_anchor(&mut self, anchor: usize, node: &Rc<Node>) {
        if anchor > 0 {
            self.anchors.insert(anchor, Rc::clone(node));
        }
    }

    fn attach(&mut self, node: Rc<Node>) {
        let added = node.logical_nodes;
        match self.frames.last_mut() {
            None => self.documents.push(node),
            Some(Frame::Sequence {
                items,
                logical_nodes,
                ..
            }) => {
                *logical_nodes = logical_nodes.saturating_add(added);
                items.push(node);
            }
            Some(Frame::Mapping {
                entries,
                pending_key,
                logical_nodes,
                ..
            }) => {
                *logical_nodes = logical_nodes.saturating_add(added);
                if let Some(key) = pending_key.take() {
                    entries.push((key, node));
                } else {
                    *pending_key = Some(node);
                }
            }
        }
    }
}

fn error_at(span: Span, message: &str) -> ParseError {
    ParseError {
        line: span.start.line().max(1),
        column: span.start.col().saturating_add(1),
        message: message.to_owned(),
    }
}
