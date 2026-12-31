//! Heredoc stripping, comment-aware segmentation, and tokenization for trigger scanning.

#[derive(Clone, Copy, PartialEq, Eq)]
enum Quote {
    None,
    Single,
    Double,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HeredocStrip {
    Exact,
    Tabs,
}

/// Strips heredoc bodies and shell comments, joins line continuations, and splits
/// a script into lowercased executable command segments.
pub(super) fn executable_segments(text: &str) -> Vec<String> {
    let cleaned = strip_heredocs_and_continuations(text);
    let lower = cleaned.to_ascii_lowercase();
    split_shell_segments(&lower)
}

fn strip_heredocs_and_continuations(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut active: Option<(String, HeredocStrip)> = None;
    for raw_line in text.split('\n') {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if let Some((ref delim, strip)) = active {
            let candidate = match strip {
                HeredocStrip::Tabs => line.trim_start_matches('\t'),
                HeredocStrip::Exact => line,
            };
            if candidate == delim.as_str() {
                active = None;
            }
            continue;
        }
        if let Some(delim) = find_heredoc_delim(line) {
            active = Some(delim);
        }
        if let Some(prefix) = line.strip_suffix('\\') {
            out.push_str(prefix);
            out.push(' ');
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

fn find_heredoc_delim(line: &str) -> Option<(String, HeredocStrip)> {
    let chars: Vec<char> = line.chars().collect();
    let mut quote = Quote::None;
    let mut idx = 0usize;
    while let Some(&ch) = chars.get(idx) {
        if quote == Quote::None
            && ch == '#'
            && (idx == 0 || chars.get(idx - 1).is_some_and(|prev| prev.is_whitespace()))
        {
            return None;
        }
        if quote == Quote::None && ch == '<' && chars.get(idx + 1) == Some(&'<') {
            if chars.get(idx + 2) == Some(&'<') {
                idx = idx.saturating_add(3);
                continue;
            }
            return parse_heredoc_word(&chars, idx + 2);
        }
        quote = next_quote(quote, ch);
        idx = idx.saturating_add(1);
    }
    None
}

fn parse_heredoc_word(chars: &[char], mut idx: usize) -> Option<(String, HeredocStrip)> {
    let strip = if chars.get(idx) == Some(&'-') {
        idx = idx.saturating_add(1);
        HeredocStrip::Tabs
    } else {
        HeredocStrip::Exact
    };
    while chars.get(idx).is_some_and(|ch| ch.is_whitespace()) {
        idx = idx.saturating_add(1);
    }
    let mut delim = String::new();
    while let Some(&ch) = chars.get(idx) {
        if ch.is_whitespace() || matches!(ch, ';' | '&' | '|' | ')') {
            break;
        }
        if ch != '\'' && ch != '"' && ch != '\\' {
            delim.push(ch);
        }
        idx = idx.saturating_add(1);
    }
    (!delim.is_empty()).then_some((delim, strip))
}

const fn next_quote(current: Quote, ch: char) -> Quote {
    match (current, ch) {
        (Quote::None, '\'') => Quote::Single,
        (Quote::None, '"') => Quote::Double,
        (Quote::Single, '\'') | (Quote::Double, '"') => Quote::None,
        _ => current,
    }
}

struct SegmentSplitter<'src> {
    chars: &'src [char],
    idx: usize,
    in_expr: bool,
    quote: Quote,
    at_boundary: bool,
    current: String,
    segments: Vec<String>,
}

fn split_shell_segments(lower: &str) -> Vec<String> {
    let chars: Vec<char> = lower.chars().collect();
    let mut splitter = SegmentSplitter {
        chars: &chars,
        idx: 0,
        in_expr: false,
        quote: Quote::None,
        at_boundary: true,
        current: String::new(),
        segments: Vec::new(),
    };
    splitter.run();
    splitter.segments
}

impl SegmentSplitter<'_> {
    fn run(&mut self) {
        while let Some(&ch) = self.chars.get(self.idx) {
            if self.step_expr(ch) {
                continue;
            }
            if self.quote == Quote::None && self.step_unquoted(ch) {
                continue;
            }
            self.step_char(ch);
        }
        self.flush();
    }

    fn step_expr(&mut self, ch: char) -> bool {
        if !self.in_expr
            && ch == '$'
            && self.chars.get(self.idx + 1) == Some(&'{')
            && self.chars.get(self.idx + 2) == Some(&'{')
        {
            self.in_expr = true;
            self.at_boundary = false;
            self.current.push_str("${{");
            self.idx = self.idx.saturating_add(3);
            return true;
        }
        if self.in_expr && ch == '}' && self.chars.get(self.idx + 1) == Some(&'}') {
            self.in_expr = false;
            self.current.push_str("}}");
            self.idx = self.idx.saturating_add(2);
            return true;
        }
        false
    }

    fn step_unquoted(&mut self, ch: char) -> bool {
        if self.in_expr {
            return false;
        }
        if ch == '#' && self.at_boundary {
            while self.chars.get(self.idx).is_some_and(|&cur| cur != '\n') {
                self.idx = self.idx.saturating_add(1);
            }
            return true;
        }
        if matches!(ch, '\n' | ';' | '|')
            || (ch == '&' && self.chars.get(self.idx + 1) == Some(&'&'))
        {
            self.flush();
            self.idx = self.idx.saturating_add(if ch == '&' { 2 } else { 1 });
            self.at_boundary = true;
            return true;
        }
        false
    }

    fn step_char(&mut self, ch: char) {
        if !self.in_expr
            && ch == '\\'
            && self.quote != Quote::Single
            && let Some(&next) = self.chars.get(self.idx + 1)
        {
            self.current.push(ch);
            self.current.push(next);
            self.idx = self.idx.saturating_add(2);
            self.at_boundary = false;
            return;
        }
        if !self.in_expr {
            self.quote = next_quote(self.quote, ch);
            self.at_boundary = self.quote == Quote::None && ch.is_whitespace();
        }
        self.current.push(ch);
        self.idx = self.idx.saturating_add(1);
    }

    fn flush(&mut self) {
        let trimmed = self.current.trim();
        if !trimmed.is_empty() {
            self.segments.push(trimmed.to_owned());
        }
        self.current.clear();
    }
}

/// Splits a shell command segment into words without breaking inside quotes or `${{ ... }}`.
pub(super) fn tokenize_words(segment: &str) -> Vec<String> {
    let chars: Vec<char> = segment.chars().collect();
    let mut words = Vec::new();
    let mut current = String::new();
    let mut quote = Quote::None;
    let mut in_expr = false;
    let mut idx = 0usize;
    while let Some(&ch) = chars.get(idx) {
        if !in_expr
            && ch == '$'
            && chars.get(idx + 1) == Some(&'{')
            && chars.get(idx + 2) == Some(&'{')
        {
            in_expr = true;
            current.push_str("${{");
            idx = idx.saturating_add(3);
            continue;
        }
        if in_expr && ch == '}' && chars.get(idx + 1) == Some(&'}') {
            in_expr = false;
            current.push_str("}}");
            idx = idx.saturating_add(2);
            continue;
        }
        if !in_expr && quote == Quote::None && ch.is_whitespace() {
            if !current.is_empty() {
                words.push(std::mem::take(&mut current));
            }
            idx = idx.saturating_add(1);
            continue;
        }
        if !in_expr {
            quote = next_quote(quote, ch);
        }
        current.push(ch);
        idx = idx.saturating_add(1);
    }
    if !current.is_empty() {
        words.push(current);
    }
    words
}

/// Advances past leading shell keywords, command wrappers, and `VAR=val` prefixes.
pub(super) fn command_slice(tokens: &[String]) -> &[String] {
    const SKIP: &[&str] = &[
        "", "if", "then", "elif", "else", "do", "while", "until", "time", "{", "command", "exec",
        "env", "sudo",
    ];
    let mut pos = 0usize;
    while let Some(word) = tokens.get(pos) {
        let bare = brush_parser::unquote_str(word.trim_start_matches(['(', '!']));
        if SKIP.contains(&bare.as_str()) || is_env_assignment(word) {
            pos = pos.saturating_add(1);
            continue;
        }
        break;
    }
    tokens.get(pos..).unwrap_or_default()
}

fn is_env_assignment(word: &str) -> bool {
    let Some((lhs, _)) = word.split_once('=') else {
        return false;
    };
    !lhs.is_empty()
        && lhs
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}
