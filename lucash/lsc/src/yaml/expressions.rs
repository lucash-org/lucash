//! GitHub Actions `${{ ... }}` expression injection detection and scrubbing.

use std::collections::BTreeSet;

use super::expr_rules;

/// One unsafe `${{ ... }}` expression interpolated into a `run:` script.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct InjectionFinding {
    pub(super) line: usize,
    pub(super) column: usize,
    pub(super) expression: String,
}

/// One scrubbed placeholder span in the generated output script (1-indexed columns).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ScrubSpan {
    pub(super) line: usize,
    pub(super) start_col: usize,
    pub(super) end_col: usize,
}

/// Result of scanning and scrubbing `${{ ... }}` expressions from a script.
#[derive(Debug, Clone)]
pub(super) struct Scrubbed {
    pub(super) text: String,
    pub(super) lines: BTreeSet<usize>,
    pub(super) spans: Vec<ScrubSpan>,
    pub(super) findings: Vec<InjectionFinding>,
}

/// Scans `source` for `${{ ... }}` expressions in linear time, flags any outside
/// the strict fail-closed allowlist (plus verified static matrix keys or explicit
/// reasoned inline suppressions), and replaces each expression with a
/// line-preserving placeholder.
pub(super) fn scrub(source: &str, safe_matrix: &BTreeSet<String>) -> Scrubbed {
    let chars: Vec<char> = source.chars().collect();
    let last_close = find_last_close(&chars);
    let suppressed = expr_rules::suppressed_lines(source, last_close);
    let mut state = Scanner {
        chars: &chars,
        index: 0,
        line: 1,
        column: 1,
        out_col: 1,
        last_close,
        no_more_expressions: false,
        safe_matrix,
        suppressed: &suppressed,
        output: String::with_capacity(source.len()),
        scrubbed_lines: BTreeSet::new(),
        spans: Vec::new(),
        findings: Vec::new(),
    };
    state.run();
    Scrubbed {
        text: state.output,
        lines: state.scrubbed_lines,
        spans: state.spans,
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
    out_col: usize,
    last_close: Option<usize>,
    no_more_expressions: bool,
    safe_matrix: &'src BTreeSet<String>,
    suppressed: &'src BTreeSet<usize>,
    output: String,
    scrubbed_lines: BTreeSet<usize>,
    spans: Vec<ScrubSpan>,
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
            self.push_output_char(ch);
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
                self.push_output_char(ch);
            }
            return;
        };
        let trimmed = expr.trim();
        if !expr_rules::is_safe_expression(trimmed, self.safe_matrix)
            && !self.suppressed.contains(&start_line)
        {
            self.findings.push(InjectionFinding {
                line: start_line,
                column: start_col,
                expression: sanitize_message(trimmed),
            });
        }
        self.emit_placeholder(expr_rules::placeholder_for(trimmed), start_line, newlines);
    }

    fn emit_placeholder(&mut self, placeholder: &str, start_line: usize, newlines: usize) {
        let span_start = self.out_col;
        self.output.push_str(placeholder);
        self.out_col = self.out_col.saturating_add(placeholder.len());
        self.spans.push(ScrubSpan {
            line: start_line,
            start_col: span_start,
            end_col: self.out_col,
        });
        for offset in 0..=newlines {
            let line = start_line.saturating_add(offset);
            self.scrubbed_lines.insert(line);
            if offset < newlines {
                self.output.push_str("\\\n");
                self.out_col = 1;
            }
        }
    }

    fn push_output_char(&mut self, ch: char) {
        self.output.push(ch);
        if ch == '\n' {
            self.out_col = 1;
        } else {
            self.out_col = self.out_col.saturating_add(1);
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
