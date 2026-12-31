//! GitHub Actions `${{ ... }}` expression injection detection and scrubbing.

use std::collections::BTreeSet;

const IGNORE_PREFIX: &str = "lucash-ignore[gha-script-injection]:";

/// One unsafe `${{ ... }}` expression interpolated into a `run:` script.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct InjectionFinding {
    pub(super) line: usize,
    pub(super) column: usize,
    pub(super) expression: String,
}

/// Result of scanning and scrubbing `${{ ... }}` expressions from a script.
#[derive(Debug, Clone)]
pub(super) struct Scrubbed {
    pub(super) text: String,
    pub(super) lines: BTreeSet<usize>,
    pub(super) findings: Vec<InjectionFinding>,
}

/// Scans `source` for `${{ ... }}` expressions in linear time, flags any outside
/// the strict fail-closed allowlist (plus verified static matrix keys or explicit
/// reasoned inline suppressions), and replaces each expression with a
/// line-preserving placeholder.
pub(super) fn scrub(source: &str, safe_matrix: &BTreeSet<String>) -> Scrubbed {
    let chars: Vec<char> = source.chars().collect();
    let last_close = find_last_close(&chars);
    let suppressed = suppressed_lines(source);
    let mut state = Scanner {
        chars: &chars,
        index: 0,
        line: 1,
        column: 1,
        last_close,
        no_more_expressions: false,
        safe_matrix,
        suppressed: &suppressed,
        output: String::with_capacity(source.len()),
        scrubbed_lines: BTreeSet::new(),
        findings: Vec::new(),
    };
    state.run();
    Scrubbed {
        text: state.output,
        lines: state.scrubbed_lines,
        findings: state.findings,
    }
}

fn find_last_close(chars: &[char]) -> Option<usize> {
    let mut pos = chars.len();
    while pos >= 2 {
        pos -= 1;
        if chars.get(pos) == Some(&'}') && chars.get(pos - 1) == Some(&'}') {
            return Some(pos - 1);
        }
    }
    None
}

fn suppressed_lines(source: &str) -> BTreeSet<usize> {
    let mut lines = BTreeSet::new();
    for (idx, line) in source.split('\n').enumerate() {
        let line_no = idx.saturating_add(1);
        if has_reasoned_ignore(line) {
            lines.insert(line_no);
            if line.trim_start().starts_with('#') {
                lines.insert(line_no.saturating_add(1));
            }
        }
    }
    lines
}

fn has_reasoned_ignore(line: &str) -> bool {
    let Some((_, comment)) = line.split_once('#') else {
        return false;
    };
    comment
        .split_once(IGNORE_PREFIX)
        .is_some_and(|(_, reason)| !reason.trim().is_empty())
}

#[derive(Default)]
struct ExprBuffer {
    text: String,
    newlines: usize,
    quoted: bool,
}

struct Scanner<'src> {
    chars: &'src [char],
    index: usize,
    line: usize,
    column: usize,
    last_close: Option<usize>,
    no_more_expressions: bool,
    safe_matrix: &'src BTreeSet<String>,
    suppressed: &'src BTreeSet<usize>,
    output: String,
    scrubbed_lines: BTreeSet<usize>,
    findings: Vec<InjectionFinding>,
}

impl Scanner<'_> {
    fn run(&mut self) {
        while let Some(ch) = self.peek(0) {
            if !self.no_more_expressions
                && ch == '$'
                && self.peek(1) == Some('{')
                && self.peek(2) == Some('{')
                && self.last_close.is_some_and(|end| self.index + 3 <= end)
            {
                self.scan_expression();
                continue;
            }
            self.advance();
            self.output.push(ch);
        }
    }

    fn scan_expression(&mut self) {
        let start_line = self.line;
        let start_col = self.column;
        let saved_index = self.index;
        self.advance();
        self.advance();
        self.advance();
        let Some((expr, newlines)) = self.read_until_close() else {
            self.index = saved_index;
            self.line = start_line;
            self.column = start_col;
            self.no_more_expressions = true;
            if let Some(ch) = self.advance() {
                self.output.push(ch);
            }
            return;
        };
        let trimmed = expr.trim();
        if !is_safe_expression(trimmed, self.safe_matrix) && !self.suppressed.contains(&start_line)
        {
            self.findings.push(InjectionFinding {
                line: start_line,
                column: start_col,
                expression: sanitize_message(trimmed),
            });
        }
        self.output.push_str("__lucash_gha_expr");
        for offset in 0..=newlines {
            self.scrubbed_lines
                .insert(start_line.saturating_add(offset));
            if offset < newlines {
                self.output.push_str("\\\n");
            }
        }
    }

    fn read_until_close(&mut self) -> Option<(String, usize)> {
        let mut expr = ExprBuffer::default();
        while let Some(ch) = self.peek(0) {
            if expr.quoted {
                self.advance_quoted(ch, &mut expr);
                continue;
            }
            if ch == '}' && self.peek(1) == Some('}') {
                self.advance();
                self.advance();
                return Some((expr.text, expr.newlines));
            }
            self.advance();
            if ch == '\'' {
                expr.quoted = true;
            } else if ch == '\n' {
                expr.newlines = expr.newlines.saturating_add(1);
            }
            expr.text.push(ch);
        }
        None
    }

    fn advance_quoted(&mut self, ch: char, expr: &mut ExprBuffer) {
        self.advance();
        expr.text.push(ch);
        if ch == '\n' {
            expr.newlines = expr.newlines.saturating_add(1);
        } else if ch == '\'' && self.peek(0) == Some('\'') {
            self.advance();
            expr.text.push('\'');
        } else if ch == '\'' {
            expr.quoted = false;
        }
    }

    fn peek(&self, offset: usize) -> Option<char> {
        self.chars.get(self.index.saturating_add(offset)).copied()
    }

    fn advance(&mut self) -> Option<char> {
        let ch = self.chars.get(self.index).copied()?;
        self.index = self.index.saturating_add(1);
        if ch == '\n' {
            self.line = self.line.saturating_add(1);
            self.column = 1;
        } else {
            self.column = self.column.saturating_add(1);
        }
        Some(ch)
    }
}

fn sanitize_message(expr: &str) -> String {
    let mut clean = String::with_capacity(expr.len());
    let mut prev_space = false;
    for ch in expr.chars() {
        if ch.is_control() || ch.is_whitespace() {
            if !prev_space {
                clean.push(' ');
                prev_space = true;
            }
        } else {
            clean.push(ch);
            prev_space = false;
        }
    }
    clean.trim().to_owned()
}

/// Returns `true` only for provably shell-metacharacter-free GitHub contexts,
/// verified static `matrix.<key>` literals, and boolean/numeric literals.
fn is_safe_expression(expr: &str, safe_matrix: &BTreeSet<String>) -> bool {
    let lower = expr.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "github.sha"
            | "github.run_id"
            | "github.run_number"
            | "github.run_attempt"
            | "github.retention_days"
            | "github.repository_id"
            | "github.repository_owner_id"
            | "github.event_name"
            | "runner.os"
            | "runner.arch"
            | "true"
            | "false"
    ) {
        return true;
    }
    if let Some(matrix_key) = lower.strip_prefix("matrix.")
        && safe_matrix.contains(matrix_key)
    {
        return true;
    }
    is_numeric_literal(expr)
}

fn is_numeric_literal(expr: &str) -> bool {
    let body = expr.strip_prefix('-').unwrap_or(expr);
    if body.is_empty() {
        return false;
    }
    let mut parts = body.split('.');
    let first = parts.next().unwrap_or_default();
    let second = parts.next();
    if parts.next().is_some() || first.is_empty() || !first.chars().all(|ch| ch.is_ascii_digit()) {
        return false;
    }
    second.is_none_or(|frac| !frac.is_empty() && frac.chars().all(|ch| ch.is_ascii_digit()))
}
