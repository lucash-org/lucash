//! Fail-closed shell checks when the output includes associative records.
//! Only ordinary output operations and statically safe assignments are in
//! this subset. Arbitrary commands can reinterpret data as arithmetic or
//! erase an associative binding, so they are not implicitly portable.

mod words;

use brush_parser::ast::{
    Assignment, AssignmentName, AssignmentValue, CommandPrefixOrSuffixItem, ForClauseCommand,
    SimpleCommand,
};

use super::Checker;
use crate::{portable::Error, portable_records, signature::identifier};

type Item = CommandPrefixOrSuffixItem;

impl Checker<'_> {
    pub(super) fn no_record_context(&self, context: &str, line: usize) -> Result<(), Error> {
        if self.meta.record_lines.is_empty() {
            Ok(())
        } else {
            Err(record_error(line, context))
        }
    }

    pub(super) fn check_record_loop(&self, clause: &ForClauseCommand) -> Result<(), Error> {
        if self.meta.record_lines.is_empty() {
            return Ok(());
        }
        let line = self.line_of(clause.loc.start.line);
        if self.outer_line.is_none()
            && self.meta.folded_loops.get(&line) == Some(&clause.variable_name)
            && !self.meta.record_lines.contains_key(&clause.variable_name)
            && !self
                .meta
                .const_lines
                .values()
                .any(|names| names.contains(&clause.variable_name))
            && !portable_records::special(&clause.variable_name)
            && clause.values.as_ref().is_some_and(|values| {
                values
                    .iter()
                    .all(|word| words::literal_loop_word(&word.value))
            })
        {
            Ok(())
        } else {
            Err(record_error(line, "for loop"))
        }
    }

    pub(super) fn check_record_command(
        &self,
        command: &SimpleCommand,
        (name, start): (&str, usize),
        line: usize,
    ) -> Result<(), Error> {
        if self.meta.record_lines.is_empty() {
            return Ok(());
        }
        let initial = command
            .word_or_name
            .as_ref()
            .map(|word| word.value.as_str());
        if !is_direct_builtin(command, initial, (name, start)) && initial != Some(name) {
            return Err(record_error(line, "dynamic or wrapped command"));
        }
        let args = command
            .suffix
            .iter()
            .flat_map(|suffix| suffix.0.iter())
            .skip(start)
            .filter(|item| !matches!(item, Item::IoRedirect(_)))
            .collect::<Vec<_>>();
        let safe = match name {
            "echo" | ":" | "true" | "false" | "exit" => true,
            "printf" => match args.first() {
                Some(Item::Word(word)) => printf_format(&word.value),
                _ => false,
            },
            "declare" | "typeset" => self.record_declaration_args(&args, line),
            "readonly" => {
                matches!(args.as_slice(), [Item::Word(record)] if initial == Some("builtin")
                && self.outer_line.is_none() && self.meta.record_lines.get(&record.value) == Some(&line)
                && self.meta.const_lines.get(&line).is_some_and(|names| names.contains(&record.value)))
            }
            _ => false,
        };
        if safe {
            Ok(())
        } else {
            Err(record_error(line, name))
        }
    }

    fn record_declaration_args(&self, args: &[&Item], line: usize) -> bool {
        if let [Item::Word(flag), Item::Word(name)] = args
            && flag.value == "-p"
        {
            return self.outer_line.is_some()
                && identifier(&name.value).is_some()
                && self
                    .meta
                    .record_lines
                    .get(&name.value)
                    .is_none_or(|declared| *declared == line);
        }
        if let [Item::Word(flag), Item::Word(name)] = args
            && flag.value == "-A"
        {
            return self.outer_line.is_none()
                && self.meta.record_lines.get(&name.value) == Some(&line);
        }
        let (flag, assignment) = match args {
            [Item::AssignmentWord(assignment, _)] => ("", assignment),
            [Item::Word(flag), Item::AssignmentWord(assignment, _)] => {
                (flag.value.as_str(), assignment)
            }
            _ => return false,
        };
        let AssignmentName::VariableName(name) = &assignment.name else {
            return false;
        };
        if self.meta.record_lines.contains_key(name) {
            return false;
        }
        matches!(flag, "" | "-a" | "-ar" | "-r") && !portable_records::special(name)
    }

    pub(super) fn check_record_assignment(
        &self,
        assignment: &Assignment,
        line: usize,
    ) -> Result<(), Error> {
        if self.meta.record_lines.is_empty() {
            return Ok(());
        }
        let safe = match &assignment.name {
            AssignmentName::VariableName(name) => {
                self.record_whole_assignment(name, &assignment.value, line)
            }
            AssignmentName::ArrayElementName(name, key) => {
                !portable_records::special(name)
                    && self.meta.record_lines.get(name).map_or_else(
                        || decimal_index(key),
                        |declared| line > *declared && identifier(key).is_some(),
                    )
            }
        };
        if safe {
            Ok(())
        } else {
            Err(record_error(line, "unsafe assignment or record rebinding"))
        }
    }

    fn record_whole_assignment(&self, name: &str, value: &AssignmentValue, line: usize) -> bool {
        if portable_records::special(name) {
            return false;
        }
        if let Some(declared) = self.meta.record_lines.get(name) {
            return self.outer_line.is_none()
                && line == *declared
                && matches!(value, AssignmentValue::Array(items) if items.iter().all(|(key, _)| key.as_ref().is_some_and(|key| identifier(&key.value).is_some())));
        }
        match value {
            AssignmentValue::Scalar(_) => true,
            AssignmentValue::Array(items) => items
                .iter()
                .all(|(key, _)| key.as_ref().is_none_or(|key| decimal_index(&key.value))),
        }
    }
}

fn is_direct_builtin(
    command: &SimpleCommand,
    initial: Option<&str>,
    (name, start): (&str, usize),
) -> bool {
    initial == Some("builtin")
        && start == 1
        && matches!(
            command.suffix.as_ref().and_then(|suffix| suffix.0.first()),
            Some(Item::Word(word)) if word.value == name
        )
}

fn printf_format(word: &str) -> bool {
    let Ok(pieces) = brush_parser::word::parse(word, &brush_parser::ParserOptions::default())
    else {
        return false;
    };
    let [piece] = pieces.as_slice() else {
        return false;
    };
    let brush_parser::word::WordPiece::SingleQuotedText(format) = &piece.piece else {
        return false;
    };
    if format.starts_with('-') {
        return false;
    }
    let mut chars = format.chars();
    while let Some(ch) = chars.next() {
        if ch == '%' && !matches!(chars.next(), Some('s' | '%')) {
            return false;
        }
        if ch == '\\' && !matches!(chars.next(), Some('n' | 't' | '\\')) {
            return false;
        }
    }
    true
}

fn decimal_index(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 18
        && text.bytes().all(|ch| ch.is_ascii_digit())
        && (text == "0" || !text.starts_with('0'))
}

fn record_error(line: usize, context: &str) -> Error {
    Error::at(
        line,
        &format!("associative record Bash subset does not support {context}"),
    )
}
