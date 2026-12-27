//! Each word of a program that bash expands.

use brush_parser::{
    ParserOptions,
    ast::{
        CommandPrefixOrSuffixItem, ExtendedTestExpr, IoFileRedirectTarget, IoRedirect,
        SimpleCommand, Word,
    },
    word::WordPiece,
};

use crate::calls::Found;

/// Returns the text of a word after bash removes its quotes: `'eval'`,
/// `\eval`, and `e"va"l` all give `eval`.
pub fn literal(word: &Word) -> String {
    brush_parser::unquote_str(&word.value)
}

/// Returns the command name and its arguments. After `builtin` or
/// `command`, it is the first word that is not an option. `command -v` and
/// `command -V` only print what a name is, so they run no command. An
/// option with an expansion or with `$'…'` or `$"…"` quotes counts as the
/// command name, because lsc cannot read it, and so does an option with a
/// brace expansion or a pattern.
pub fn invocation(command: &SimpleCommand) -> Option<(&Word, impl Iterator<Item = &Word>)> {
    let mut words = command
        .suffix
        .iter()
        .flat_map(|suffix| suffix.0.iter())
        .filter_map(item_word);
    let mut name = command.word_or_name.as_ref()?;
    loop {
        let wrapper = brush_parser::unquote_str(&name.value);
        if !matches!(wrapper.as_str(), "builtin" | "command") {
            return Some((name, words));
        }
        name = wrapped_command(&wrapper, &mut words)?;
    }
}

/// Returns the command name that `invocation` finds, and each item of the
/// suffix after it, with the assignment words as the parser gives them.
pub fn invocation_items(
    command: &SimpleCommand,
) -> Option<(&Word, Vec<&CommandPrefixOrSuffixItem>)> {
    let (name, _arguments) = invocation(command)?;
    let items = command.suffix.iter().flat_map(|suffix| suffix.0.iter());
    if command
        .word_or_name
        .as_ref()
        .is_some_and(|word| std::ptr::eq(word, name))
    {
        return Some((name, items.collect()));
    }
    let is_name = |item: &&CommandPrefixOrSuffixItem| {
        item_word(item).is_some_and(|word| std::ptr::eq(word, name))
    };
    Some((
        name,
        items.skip_while(|item| !is_name(item)).skip(1).collect(),
    ))
}

/// Returns `true` if a word has `$'…'` or `$"…"` quotes. Bash decodes them
/// when it runs the word, so `ev$'\x61'l` is `eval`.
pub fn has_dollar_quotes(word: &Word) -> bool {
    let Ok(pieces) = brush_parser::word::parse(&word.value, &ParserOptions::default()) else {
        return word.value.contains("$'") || word.value.contains("$\"");
    };
    pieces.iter().any(|piece| {
        matches!(
            piece.piece,
            WordPiece::AnsiCQuotedText(_) | WordPiece::GettextDoubleQuotedSequence(_)
        )
    })
}

/// Returns `true` if bash runs a word as the text that lsc reads: it has
/// no expansion, no `$'…'` or `$"…"` quotes, no brace expansion, and no
/// pattern character outside quotes. `[` alone is the test command.
pub fn is_static(word: &Word) -> bool {
    if word.value == "[" {
        return true;
    }
    !has_dollar_quotes(word)
        && !crate::expansions::has_expansion(&word.value)
        && !crate::word_count::has_brace_expansion(&word.value)
        && brush_parser::word::parse(&word.value, &ParserOptions::default()).is_ok_and(|pieces| {
            pieces.iter().all(|piece| {
                !matches!(&piece.piece, WordPiece::Text(text)
                    if text.contains(crate::word_count::PATTERN_CHARACTERS))
            })
        })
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

fn wrapped_command<'program>(
    wrapper: &str,
    words: &mut impl Iterator<Item = &'program Word>,
) -> Option<&'program Word> {
    loop {
        let word = words.next()?;
        if !is_static(word) {
            return Some(word);
        }
        let literal = brush_parser::unquote_str(&word.value);
        match literal.strip_prefix('-') {
            Some("-") => return words.next(),
            None | Some("") => return Some(word),
            Some(flags) if wrapper == "command" && flags.chars().all(|flag| flag == 'p') => {}
            Some(_) => return None,
        }
    }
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

const fn item_word(item: &CommandPrefixOrSuffixItem) -> Option<&Word> {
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
