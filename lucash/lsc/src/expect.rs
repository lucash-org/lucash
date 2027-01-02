//! The `# lsc-expect-error` comment: it allows each type error on the next
//! line. A comment without an error on the next line is itself an error, so
//! an old comment cannot stay after a fix.

use crate::Diagnostic;

const COMMENT: &str = "# lsc-expect-error";

const FORBIDDEN: &str = "`# lsc-expect-error` is not allowed in this project \
                         (`allow-expect-error = false`); fix the error on the next line";

/// What the comments of a project can do: `allow-expect-error` in the
/// `[types]` table of `lucash.toml`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Comments {
    /// Each comment allows the type errors on the next line.
    Allowed,
    /// Each comment is an error, and it allows no error.
    Forbidden,
}

/// Removes each error that a comment allows, and adds an error for each
/// comment that allows no error. In a project that forbids the comment,
/// each comment is an error and each error stays.
pub fn apply(
    file: &str,
    source: &str,
    diagnostics: Vec<Diagnostic>,
    rule: Comments,
) -> Vec<Diagnostic> {
    if rule == Comments::Forbidden {
        let mut kept = diagnostics;
        kept.extend(comments(source).iter().map(|comment| {
            Diagnostic::at(file, comment.line, comment.column, FORBIDDEN.to_owned())
        }));
        return kept;
    }
    let comments = comments(source);
    let (allowed, mut kept): (Vec<Diagnostic>, Vec<Diagnostic>) =
        diagnostics.into_iter().partition(|diagnostic| {
            diagnostic.is_error()
                && diagnostic
                    .line()
                    .is_some_and(|line| comments.iter().any(|comment| comment.line + 1 == line))
        });
    kept.extend(
        comments
            .iter()
            .filter(|comment| {
                !allowed
                    .iter()
                    .any(|diagnostic| diagnostic.line() == Some(comment.line + 1))
            })
            .map(|comment| {
                let message =
                    format!("`{COMMENT}` has no type error on the next line; remove the comment");
                Diagnostic::at(file, comment.line, comment.column, message)
            }),
    );
    kept
}

/// Returns `true` if an error has no comment that allows it.
pub fn has_unexpected(source: &str, diagnostics: &[Diagnostic], rule: Comments) -> bool {
    if rule == Comments::Forbidden {
        return !diagnostics.is_empty();
    }
    let comments = comments(source);
    diagnostics.iter().any(|diagnostic| {
        !comments
            .iter()
            .any(|comment| diagnostic.line() == Some(comment.line + 1))
    })
}

struct Comment {
    line: usize,
    column: usize,
}

fn comments(source: &str) -> Vec<Comment> {
    source
        .lines()
        .zip(1..)
        .filter_map(|(text, line)| {
            let comment = text.trim_start();
            let rest = comment.strip_prefix(COMMENT)?;
            if !rest.is_empty() && !rest.starts_with([':', ' ']) {
                return None;
            }
            let column = text.chars().count() - comment.chars().count() + 1;
            Some(Comment { line, column })
        })
        .collect()
}
