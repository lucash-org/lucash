//! Pure allowlist, placeholder, and shell-comment ignore rules for `${{ ... }}`.

use std::collections::BTreeSet;

const IGNORE_PREFIX: &str = "lucash-ignore[gha-script-injection]:";

#[derive(Clone, Copy, PartialEq, Eq)]
enum ShellQuote {
    None,
    Single,
    Double,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ExprMode {
    Outside,
    Plain,
    Quoted,
}

struct IgnoreScanner<'src> {
    chars: &'src [char],
    index: usize,
    line_no: usize,
    last_close: Option<usize>,
    expr: ExprMode,
    shell_quote: ShellQuote,
    at_boundary: bool,
    line_has_code: bool,
    lines: BTreeSet<usize>,
}

/// Finds 1-indexed script lines suppressed by a reasoned `# lucash-ignore[...]`
/// directive appearing in an actual shell comment outside quotes and `${{ ... }}`.
pub(super) fn suppressed_lines(source: &str, last_close: Option<usize>) -> BTreeSet<usize> {
    let chars: Vec<char> = source.chars().collect();
    let mut scanner = IgnoreScanner {
        chars: &chars,
        index: 0,
        line_no: 1,
        last_close,
        expr: ExprMode::Outside,
        shell_quote: ShellQuote::None,
        at_boundary: true,
        line_has_code: false,
        lines: BTreeSet::new(),
    };
    scanner.scan();
    scanner.lines
}

impl IgnoreScanner<'_> {
    fn scan(&mut self) {
        while let Some(&ch) = self.chars.get(self.index) {
            if self.expr != ExprMode::Outside {
                self.step_expr(ch);
            } else if self.starts_expr(ch) {
                self.enter_expr();
            } else {
                self.step_shell(ch);
            }
        }
    }

    fn starts_expr(&self, ch: char) -> bool {
        ch == '$'
            && self.chars.get(self.index + 1) == Some(&'{')
            && self.chars.get(self.index + 2) == Some(&'{')
            && self.last_close.is_some_and(|end| self.index + 3 <= end)
    }

    const fn enter_expr(&mut self) {
        self.expr = ExprMode::Plain;
        self.line_has_code = true;
        self.at_boundary = false;
        self.index = self.index.saturating_add(3);
    }

    fn step_expr(&mut self, ch: char) {
        if self.expr == ExprMode::Quoted {
            self.step_expr_quote(ch);
            return;
        }
        if ch == '}' && self.chars.get(self.index + 1) == Some(&'}') {
            self.expr = ExprMode::Outside;
            self.index = self.index.saturating_add(2);
            return;
        }
        if ch == '\'' {
            self.expr = ExprMode::Quoted;
        } else if ch == '\n' {
            self.advance_line();
        }
        self.index = self.index.saturating_add(1);
    }

    fn step_expr_quote(&mut self, ch: char) {
        if ch == '\'' && self.chars.get(self.index + 1) == Some(&'\'') {
            self.index = self.index.saturating_add(2);
            return;
        }
        if ch == '\'' {
            self.expr = ExprMode::Plain;
        } else if ch == '\n' {
            self.advance_line();
        }
        self.index = self.index.saturating_add(1);
    }

    fn step_shell(&mut self, ch: char) {
        if ch == '\n' {
            self.advance_line();
            self.index = self.index.saturating_add(1);
            return;
        }
        match self.shell_quote {
            ShellQuote::Single => {
                if ch == '\'' {
                    self.shell_quote = ShellQuote::None;
                }
                self.line_has_code = true;
                self.at_boundary = false;
                self.index = self.index.saturating_add(1);
            }
            ShellQuote::Double => self.step_double_quote(ch),
            ShellQuote::None => self.step_unquoted(ch),
        }
    }

    fn step_double_quote(&mut self, ch: char) {
        if ch == '\\'
            && self
                .chars
                .get(self.index + 1)
                .is_some_and(|&next| next != '\n')
        {
            self.index = self.index.saturating_add(2);
        } else {
            if ch == '"' {
                self.shell_quote = ShellQuote::None;
            }
            self.index = self.index.saturating_add(1);
        }
        self.line_has_code = true;
        self.at_boundary = false;
    }

    fn step_unquoted(&mut self, ch: char) {
        if ch == '#' && self.at_boundary {
            self.consume_comment();
            return;
        }
        if ch == '\\'
            && self
                .chars
                .get(self.index + 1)
                .is_some_and(|&next| next != '\n')
        {
            self.line_has_code = true;
            self.at_boundary = false;
            self.index = self.index.saturating_add(2);
            return;
        }
        self.update_unquoted_state(ch);
        self.index = self.index.saturating_add(1);
    }

    const fn update_unquoted_state(&mut self, ch: char) {
        match ch {
            '\'' => {
                self.shell_quote = ShellQuote::Single;
                self.line_has_code = true;
                self.at_boundary = false;
            }
            '"' => {
                self.shell_quote = ShellQuote::Double;
                self.line_has_code = true;
                self.at_boundary = false;
            }
            ws if ws.is_whitespace() => self.at_boundary = true,
            ';' | '&' | '|' | '(' => {
                self.line_has_code = true;
                self.at_boundary = true;
            }
            _ => {
                self.line_has_code = true;
                self.at_boundary = false;
            }
        }
    }

    fn consume_comment(&mut self) {
        let mut comment = String::new();
        while let Some(&ch) = self.chars.get(self.index) {
            if ch == '\n' {
                break;
            }
            comment.push(ch);
            self.index = self.index.saturating_add(1);
        }
        if comment
            .split_once(IGNORE_PREFIX)
            .is_some_and(|(_, reason)| !reason.trim().is_empty())
        {
            self.lines.insert(self.line_no);
            if !self.line_has_code {
                self.lines.insert(self.line_no.saturating_add(1));
            }
        }
    }

    const fn advance_line(&mut self) {
        self.line_no = self.line_no.saturating_add(1);
        self.line_has_code = false;
        self.at_boundary = true;
    }
}

/// Returns `true` only for provably shell-metacharacter-free GitHub contexts,
/// verified static `matrix.<key>` literals, and boolean/numeric literals.
pub(super) fn is_safe_expression(expr: &str, safe_matrix: &BTreeSet<String>) -> bool {
    let lower = expr.to_ascii_lowercase();
    if is_numeric_context(&lower)
        || matches!(
            lower.as_str(),
            "github.sha" | "github.event_name" | "runner.os" | "runner.arch" | "true" | "false"
        )
    {
        return true;
    }
    if let Some(matrix_key) = lower.strip_prefix("matrix.")
        && safe_matrix.contains(matrix_key)
    {
        return true;
    }
    is_numeric_literal(expr)
}

/// Chooses the scrubbed placeholder text for an expression.
/// Preserves numeric typing for numeric literals and allowlisted numeric contexts.
pub(super) fn placeholder_for(expr: &str) -> &str {
    let lower = expr.to_ascii_lowercase();
    if is_numeric_literal(expr) {
        expr
    } else if is_numeric_context(&lower) {
        "0"
    } else {
        "__lucash_gha_expr"
    }
}

fn is_numeric_context(lower: &str) -> bool {
    matches!(
        lower,
        "github.run_id"
            | "github.run_number"
            | "github.run_attempt"
            | "github.retention_days"
            | "github.repository_id"
            | "github.repository_owner_id"
    )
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
