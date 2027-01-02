//! Audit unmodified Bash without translation or type-level diagnostics.

mod scope;

use std::collections::BTreeSet;

use brush_parser::ast::{SimpleCommand, Word};

use crate::{
    Diagnostic, calls, expansions, parse,
    strong::at_word,
    words::{all_words, invocation},
};

pub fn check(file: &str, source: &str) -> Vec<Diagnostic> {
    check_with_scope(file, source, None)
}

/// Audit the production lowering, recognizing generated declarations only.
pub fn check_lowered(file: &str, source: &str, lowered: &str) -> Vec<Diagnostic> {
    let raw = raw_helper_lines(source);
    let changed = source
        .lines()
        .zip(lowered.lines())
        .enumerate()
        .filter_map(|(index, (before, after))| (before != after).then_some(index + 1))
        .filter(|line| !raw.contains(line))
        .collect::<BTreeSet<_>>();
    check_with_scope(file, lowered, Some(&changed))
}

/// Raw helper commands must not acquire generated-declaration provenance.
/// A mention inside a string or comment is not a command. If original typed
/// syntax cannot be parsed as Bash, conservatively inspect its raw tokens.
fn raw_helper_lines(source: &str) -> BTreeSet<usize> {
    if let Ok(program) = parse(source) {
        return calls::walk(&program)
            .commands
            .iter()
            .filter_map(|command| command.word_or_name.as_ref())
            .filter(|word| helper(&word.value))
            .filter_map(|word| word.loc.as_ref().map(|span| span.start.line))
            .collect();
    }
    source
        .lines()
        .enumerate()
        .filter_map(|(index, line)| {
            let raw = brush_parser::tokenize_str(line).map_or_else(
                |_| line.contains("__lucash_declare") || line.contains("__lucash_type"),
                |tokens| {
                    tokens.iter().any(
                        |token| matches!(token, brush_parser::Token::Word(word, _) if helper(word)),
                    )
                },
            );
            raw.then_some(index + 1)
        })
        .collect()
}

fn helper(word: &str) -> bool {
    matches!(word, "__lucash_declare" | "__lucash_type")
}

fn check_with_scope(
    file: &str,
    source: &str,
    generated: Option<&BTreeSet<usize>>,
) -> Vec<Diagnostic> {
    let program = match parse(source) {
        Ok(program) => program,
        Err(error) => return vec![Diagnostic::in_file(file, error.to_string())],
    };
    let mut errors = scope::check(file, &program, generated);
    let found = calls::walk(&program);
    for command in &found.commands {
        errors.extend(command_errors(file, command));
    }
    for word in all_words(&found) {
        errors.extend(word_errors(file, word, &word.value, generated));
    }
    errors.sort();
    errors.dedup();
    errors
}

fn command_errors(file: &str, command: &SimpleCommand) -> Vec<Diagnostic> {
    let Some((name, arguments)) = invocation(command) else {
        return Vec::new();
    };
    let literal = brush_parser::unquote_str(&name.value);
    if literal == "eval" {
        return dynamic(file, name, "`eval` runs its arguments as shell code")
            .into_iter()
            .collect();
    }
    if expansions::has_unquoted_substitution(&name.value) {
        return dynamic(
            file,
            name,
            "unquoted command substitution chooses the command to run",
        )
        .into_iter()
        .collect();
    }
    let tool = literal.rsplit('/').next().unwrap_or_default();
    if !matches!(tool, "rm" | "mv" | "cp" | "cd" | "chmod" | "curl" | "ssh") {
        return Vec::new();
    }
    arguments
        .flat_map(|word| split_errors(file, tool, word))
        .collect()
}

fn split_errors(file: &str, tool: &str, word: &Word) -> Vec<Diagnostic> {
    expansions::splitting(&word.value, &BTreeSet::new())
        .into_iter()
        .filter_map(|text| {
            let message = format!("[unsafe-split] `{text}` can split into multiple arguments to `{tool}`. Put it in double quotes");
            at_word(file, word, message)
        })
        .collect()
}

fn word_errors(
    file: &str,
    word: &Word,
    source: &str,
    generated: Option<&BTreeSet<usize>>,
) -> Vec<Diagnostic> {
    let Some(start) = word.loc.as_ref().map(|span| &span.start) else {
        return Vec::new();
    };
    let indirect = expansions::indirect(source)
        .into_iter()
        .filter_map(|text| dynamic(file, word, &format!("`{text}` reads a variable by name")));
    let nested = expansions::substitutions(source)
        .into_iter()
        .flat_map(|text| nested_errors(file, &text, generated))
        .map(|error| error.moved_to(start.line, start.column));
    let conditional = expansions::conditional_words(source)
        .into_iter()
        .flat_map(|value| word_errors(file, word, &value, generated));
    indirect.chain(nested).chain(conditional).collect()
}

/// The raw Bash audit handles nested words itself. CI delegates nested source
/// to the shared Bash/Lucash expression traversal with type and proof checks.
fn nested_errors(file: &str, text: &str, generated: Option<&BTreeSet<usize>>) -> Vec<Diagnostic> {
    if generated.is_none() {
        return check(file, text);
    }
    Vec::new()
}

fn dynamic(file: &str, word: &Word, message: &str) -> Option<Diagnostic> {
    at_word(file, word, format!("[dynamic-exec] {message}"))
}
