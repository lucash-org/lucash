//! Remapping of embedded script line and column positions back to YAML source.

use std::collections::BTreeSet;

use saphyr_parser::{ScalarStyle, Span};

use crate::Diagnostic;

/// Maps 1-based script line numbers back to 1-based YAML line numbers and optional
/// 0-based column offsets.
#[derive(Debug, Clone)]
pub(super) struct LineMap {
    pub(super) lines: Vec<usize>,
    pub(super) column_offsets: Vec<Option<usize>>,
}

impl LineMap {
    /// Splits YAML source text once into CR-stripped lines for reuse across steps.
    pub(super) fn split_yaml_lines(yaml_source: &str) -> Vec<&str> {
        yaml_source
            .split('\n')
            .map(|line| line.strip_suffix('\r').unwrap_or(line))
            .collect()
    }

    /// Builds a line map for a YAML scalar holding an embedded script.
    pub(super) fn build(yaml_lines: &[&str], value: &str, style: ScalarStyle, span: Span) -> Self {
        let script_lines = split_script_lines(value);
        match style {
            ScalarStyle::Literal => build_literal(yaml_lines, &script_lines, span),
            ScalarStyle::Plain
                if span.start.line() == span.end.line() && script_lines.len() == 1 =>
            {
                Self {
                    lines: vec![span.start.line().max(1)],
                    column_offsets: vec![Some(span.start.col())],
                }
            }
            ScalarStyle::SingleQuoted | ScalarStyle::DoubleQuoted
                if span.start.line() == span.end.line() && script_lines.len() == 1 =>
            {
                let offset = single_line_quoted_offset(yaml_lines, value, span);
                Self {
                    lines: vec![span.start.line().max(1)],
                    column_offsets: vec![offset],
                }
            }
            ScalarStyle::Folded
            | ScalarStyle::Plain
            | ScalarStyle::SingleQuoted
            | ScalarStyle::DoubleQuoted => {
                build_approximate(yaml_lines, &script_lines, style, span)
            }
        }
    }

    pub(super) fn first_line(&self) -> usize {
        self.lines.first().copied().unwrap_or(1)
    }

    /// Maps a script-local 1-based `(line, column)` to YAML `(line, column)`.
    pub(super) fn map_position(
        &self,
        script_line: usize,
        script_column: usize,
        scrubbed_lines: &BTreeSet<usize>,
    ) -> (usize, usize) {
        let index = script_line.saturating_sub(1);
        let yaml_line = self
            .lines
            .get(index)
            .copied()
            .unwrap_or_else(|| self.first_line());
        if scrubbed_lines.contains(&script_line) {
            return (yaml_line, 1);
        }
        let yaml_col = self
            .column_offsets
            .get(index)
            .copied()
            .flatten()
            .map_or(1, |offset| script_column.saturating_add(offset));
        (yaml_line, yaml_col)
    }

    /// Relocates a diagnostic for `file` from script coordinates to YAML coordinates.
    pub(super) fn remap(
        &self,
        file: &str,
        diagnostic: Diagnostic,
        scrubbed_lines: &BTreeSet<usize>,
    ) -> Diagnostic {
        if diagnostic.file() != file {
            return diagnostic;
        }
        match diagnostic.position() {
            Some((script_line, script_col)) => {
                let (yaml_line, yaml_col) =
                    self.map_position(script_line, script_col, scrubbed_lines);
                diagnostic.moved_to(yaml_line, yaml_col)
            }
            None => diagnostic.moved_to(self.first_line(), 1),
        }
    }
}

fn split_script_lines(value: &str) -> Vec<&str> {
    let trimmed = value.strip_suffix('\n').unwrap_or(value);
    if trimmed.is_empty() {
        return vec![""];
    }
    trimmed
        .split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .collect()
}

fn build_literal(yaml_lines: &[&str], script_lines: &[&str], span: Span) -> LineMap {
    let start_line = span.start.line().saturating_add(1);
    let mut lines = Vec::with_capacity(script_lines.len());
    let mut column_offsets = Vec::with_capacity(script_lines.len());
    for (index, script_line) in script_lines.iter().enumerate() {
        let yaml_line = start_line.saturating_add(index);
        let offset = yaml_lines
            .get(yaml_line.saturating_sub(1))
            .and_then(|raw| literal_indent(raw, script_line));
        lines.push(yaml_line);
        column_offsets.push(offset);
    }
    LineMap {
        lines,
        column_offsets,
    }
}

fn literal_indent(raw_yaml_line: &str, script_line: &str) -> Option<usize> {
    if script_line.is_empty() {
        return None;
    }
    raw_yaml_line
        .strip_suffix(script_line)
        .map(|prefix| prefix.chars().count())
}

fn single_line_quoted_offset(yaml_lines: &[&str], value: &str, span: Span) -> Option<usize> {
    let raw_line = yaml_lines.get(span.start.line().saturating_sub(1))?;
    let inner_start = span.start.col().saturating_add(1);
    let inner_end = span.end.col().saturating_sub(1);
    if inner_end < inner_start {
        return None;
    }
    let raw_inner: String = raw_line
        .chars()
        .skip(inner_start)
        .take(inner_end.saturating_sub(inner_start))
        .collect();
    (raw_inner == value).then_some(inner_start)
}

fn build_approximate(
    yaml_lines: &[&str],
    script_lines: &[&str],
    style: ScalarStyle,
    span: Span,
) -> LineMap {
    let base_line = if matches!(style, ScalarStyle::Folded) && span.end.line() > span.start.line() {
        span.start.line().saturating_add(1)
    } else {
        span.start.line().max(1)
    };
    let end_line = span.end.line().max(base_line);
    let mut cursor = base_line;
    let mut budget = MAX_APPROX_SCAN_BYTES;
    let mut lines = Vec::with_capacity(script_lines.len());
    for script_line in script_lines {
        let matched = find_matching_line(yaml_lines, (cursor, end_line), script_line, &mut budget);
        let chosen = matched.unwrap_or(cursor);
        cursor = if matched.is_some() {
            chosen.saturating_add(1).min(end_line)
        } else {
            chosen
        };
        lines.push(chosen);
    }
    let column_offsets = vec![None; lines.len()];
    LineMap {
        lines,
        column_offsets,
    }
}

const MAX_MATCH_LOOKAHEAD: usize = 64;
const MAX_APPROX_SCAN_BYTES: usize = 262_144;

fn find_matching_line(
    yaml_lines: &[&str],
    (start, end): (usize, usize),
    script_line: &str,
    budget: &mut usize,
) -> Option<usize> {
    if *budget == 0 {
        return None;
    }
    let needle = script_line.trim();
    if needle.is_empty() {
        return None;
    }
    let prefix: String = needle.chars().take(24).collect();
    let limit = end.min(start.saturating_add(MAX_MATCH_LOOKAHEAD));
    for line_no in start..=limit {
        let Some(raw) = yaml_lines.get(line_no.saturating_sub(1)) else {
            continue;
        };
        if raw.len() > *budget {
            *budget = 0;
            return None;
        }
        *budget = budget.saturating_sub(raw.len());
        if raw.contains(prefix.as_str()) {
            return Some(line_no);
        }
    }
    None
}
