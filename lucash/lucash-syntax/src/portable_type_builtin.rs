//! Lucash's missing-command diagnostic for a direct literal `type` lookup.
//! Successful results and non-builtin resolution remain ordinary Bash.

use std::io::BufReader;

use brush_parser::{
    Parser, ParserOptions,
    ast::{
        AndOr, AssignmentName, AssignmentValue, Command, CommandPrefixOrSuffixItem,
        CompoundListItem, Pipeline, SeparatorOperator,
    },
};

use crate::{declaration::single_quoted, portable_boundary::shell::literal, tokens};
use brush_parser::Token;

/// Normalize only unredirected top-level one-name lookup commands in erased
/// Bash. Never parse or evaluate the text of a dynamic operand.
pub fn normalize(bash: &str) -> String {
    if !dispatch_safe(bash) {
        return bash.to_owned();
    }
    let Ok(program) =
        Parser::new(BufReader::new(bash.as_bytes()), &ParserOptions::default()).parse_program()
    else {
        return bash.to_owned();
    };
    let mut replacements = Vec::new();
    for list in &program.complete_commands {
        for CompoundListItem(and_or, separator) in &list.0 {
            if matches!(separator, SeparatorOperator::Async) {
                continue;
            }
            let pipelines =
                std::iter::once(&and_or.first).chain(and_or.additional.iter().map(|additional| {
                    let (AndOr::And(pipeline) | AndOr::Or(pipeline)) = additional;
                    pipeline
                }));
            replacements.extend(pipelines.filter_map(lookup));
        }
    }
    let mut result = bash.to_owned();
    for (start, end, replacement) in replacements.into_iter().rev() {
        if result.get(start..end).is_some() {
            result.replace_range(start..end, &replacement);
        }
    }
    result
}

fn lookup(pipeline: &Pipeline) -> Option<(usize, usize, String)> {
    if pipeline.bang || pipeline.timed.is_some() {
        return None;
    }
    let [Command::Simple(command)] = pipeline.seq.as_slice() else {
        return None;
    };
    let command_word = command.word_or_name.as_ref()?;
    if command_word.value != "type" || command.prefix.is_some() {
        return None;
    }
    let [item] = command.suffix.as_ref()?.0.as_slice() else {
        return None;
    };
    let arg = match item {
        CommandPrefixOrSuffixItem::Word(word) => word,
        CommandPrefixOrSuffixItem::AssignmentWord(assignment, word)
            if matches!(assignment.name, AssignmentName::VariableName(_))
                && matches!(assignment.value, AssignmentValue::Scalar(_)) =>
        {
            word
        }
        CommandPrefixOrSuffixItem::AssignmentWord(..)
        | CommandPrefixOrSuffixItem::IoRedirect(_)
        | CommandPrefixOrSuffixItem::ProcessSubstitution(..) => return None,
    };
    let value = operand(&arg.value)?;
    let start = &command_word.loc.as_ref()?.start;
    let end = &arg.loc.as_ref()?.end;
    if start.line != end.line {
        return None;
    }
    let value = single_quoted(&value);
    let code = format!(
        "{{ if builtin test \"$(builtin type -t -- type 2>/dev/null)\" = builtin; then if builtin type -t -- {value} >/dev/null 2>/dev/null; then builtin type -- {value}; else builtin printf 'type: %s: not found\\n' {value} >&2; builtin false; fi; else type {value}; fi; }}"
    );
    Some((start.byte_offset, end.byte_offset, code))
}

fn operand(raw: &str) -> Option<String> {
    let text = literal(raw).or_else(|| {
        raw.chars()
            .all(|ch| {
                ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.' | '/' | ':' | '+' | '=')
            })
            .then(|| raw.to_owned())
    })?;
    (!text.starts_with('-') && !text.chars().any(char::is_control)).then_some(text)
}

/// The wrapper depends on the actual builtin dispatcher, not user-supplied
/// code under that name. Defer scripts that may change that dispatcher.
fn dispatch_safe(bash: &str) -> bool {
    let Some(list) = tokens::of(bash) else {
        return false;
    };
    !list.iter().enumerate().any(|(index, token)| {
        let Token::Word(word, _) = token else { return false };
        let command = tokens::starts_command(tokens::before(&list, index, 1));
        if word == "builtin" {
            return matches!(tokens::before(&list, index, 1), Some(Token::Word(previous, _)) if previous == "function")
                || matches!(list.get(index + 1), Some(Token::Operator(op, _)) if op == "(")
                || matches!(list.get(index + 1), Some(Token::Word(arg, _)) if arg.contains(['$', '`']));
        }
        if word.starts_with("builtin=") {
            return true;
        }
        let unquoted = brush_parser::unquote_str(word);
        if matches!(unquoted.as_str(), "eval" | "source" | "." | "enable" | "alias" | "command") {
            return true;
        }
        command && word.contains(['$', '`'])
    })
}
