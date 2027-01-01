//! Each word of a program that bash expands.

use brush_parser::ast::{
    CommandPrefixOrSuffixItem, ExtendedTestExpr, IoFileRedirectTarget, IoRedirect, SimpleCommand,
    Word,
};

use crate::calls::Found;

pub use crate::wrappers::{WRAPPERS, invocation, invocation_items, walk};

/// Returns the text of a word after bash removes its quotes: `'eval'`,
/// `\eval`, and `e"va"l` all give `eval`.
pub fn literal(word: &Word) -> String {
    brush_parser::unquote_str(&word.value)
}

/// Returns `true` if a word is plain text, so bash runs it as it is:
/// letters, digits, and `_ . / + : @ % , -`, a path that starts with `~/`,
/// or `[` alone.
pub fn is_plain(word: &Word) -> bool {
    let text = word.value.as_str();
    if text == "[" {
        return true;
    }
    let rest = text.strip_prefix("~/").unwrap_or(text);
    !rest.is_empty()
        && rest
            .chars()
            .all(|letter| letter.is_ascii_alphanumeric() || "_./+:@%,-".contains(letter))
}

/// Returns the name that a word of a declaration command declares after
/// bash removes its quotes: `"count=0"` gives `count`. The name must be a
/// part of the text of the word, so `c"ou"nt=0` gives `None`.
pub fn declared_name(word: &Word) -> Option<&str> {
    let text = literal(word);
    let name = text.split('=').next()?;
    let name = name.strip_suffix('+').unwrap_or(name);
    let start = word.value.find(name)?;
    word.value.get(start..start + name.len())
}

/// Returns each word of the commands, the loops, the tests, the `case`
/// commands, and the redirects of a program.
pub fn all_words<'program>(found: &Found<'program>) -> Vec<&'program Word> {
    let commands = found.commands.iter().flat_map(|command| {
        let prefix = command.prefix.iter().flat_map(|prefix| prefix.0.iter());
        let suffix = command.suffix.iter().flat_map(|suffix| suffix.0.iter());
        let items = prefix.chain(suffix).filter_map(item_word);
        command.word_or_name.iter().chain(items)
    });
    let loops = found
        .loops
        .iter()
        .flat_map(|clause| clause.values.iter().flatten());
    let tests = found.tests.iter().flat_map(|test| test_words(&test.expr));
    let cases = found.cases.iter().flat_map(|clause| {
        let patterns = clause.cases.iter().flat_map(|item| item.patterns.iter());
        std::iter::once(&clause.value).chain(patterns)
    });
    let redirects = found
        .redirects
        .iter()
        .filter_map(|redirect| redirect_word(redirect));
    commands
        .chain(loops)
        .chain(tests)
        .chain(cases)
        .chain(redirects)
        .collect()
}

fn test_words(expression: &ExtendedTestExpr) -> Vec<&Word> {
    match expression {
        ExtendedTestExpr::And(left, right) | ExtendedTestExpr::Or(left, right) => {
            let mut words = test_words(left);
            words.extend(test_words(right));
            words
        }
        ExtendedTestExpr::Not(inner) | ExtendedTestExpr::Parenthesized(inner) => test_words(inner),
        ExtendedTestExpr::UnaryTest(_, word) => vec![word],
        ExtendedTestExpr::BinaryTest(_, left, right) => vec![left, right],
    }
}

const fn redirect_word(redirect: &IoRedirect) -> Option<&Word> {
    match redirect {
        IoRedirect::File(
            _,
            _,
            IoFileRedirectTarget::Filename(word) | IoFileRedirectTarget::Duplicate(word),
        )
        | IoRedirect::OutputAndError(word, _)
        | IoRedirect::HereString(_, word) => Some(word),
        IoRedirect::File(
            _,
            _,
            IoFileRedirectTarget::Fd(_) | IoFileRedirectTarget::ProcessSubstitution(..),
        )
        | IoRedirect::HereDocument(..) => None,
    }
}

/// Returns the words of the suffix of a command, with the word of each
/// assignment word, in order.
pub fn suffix_words(command: &SimpleCommand) -> impl Iterator<Item = &Word> {
    command
        .suffix
        .iter()
        .flat_map(|suffix| suffix.0.iter())
        .filter_map(item_word)
}

/// Returns the word of an item, if it has one.
pub const fn item_word(item: &CommandPrefixOrSuffixItem) -> Option<&Word> {
    match item {
        CommandPrefixOrSuffixItem::Word(word)
        | CommandPrefixOrSuffixItem::AssignmentWord(_, word) => Some(word),
        CommandPrefixOrSuffixItem::IoRedirect(_)
        | CommandPrefixOrSuffixItem::ProcessSubstitution(..) => None,
    }
}

/// Returns the plain words after the name of a command.
pub fn arguments(command: &SimpleCommand) -> impl Iterator<Item = &Word> {
    command.suffix.iter().flat_map(|suffix| {
        suffix.0.iter().filter_map(|item| match item {
            CommandPrefixOrSuffixItem::Word(word) => Some(word),
            CommandPrefixOrSuffixItem::IoRedirect(_)
            | CommandPrefixOrSuffixItem::AssignmentWord(..)
            | CommandPrefixOrSuffixItem::ProcessSubstitution(..) => None,
        })
    })
}

/// Returns each argument of a call, in order: the word of a plain word or
/// of a `name=value` word, and `None` for a process substitution. Bash
/// gives a `name=value` word after the command name to the command as an
/// argument. A redirect is not an argument.
pub fn call_arguments(command: &SimpleCommand) -> impl Iterator<Item = Option<&Word>> {
    command
        .suffix
        .iter()
        .flat_map(|suffix| suffix.0.iter())
        .filter_map(|item| match item {
            CommandPrefixOrSuffixItem::Word(word)
            | CommandPrefixOrSuffixItem::AssignmentWord(_, word) => Some(Some(word)),
            CommandPrefixOrSuffixItem::ProcessSubstitution(..) => Some(None),
            CommandPrefixOrSuffixItem::IoRedirect(_) => None,
        })
}
