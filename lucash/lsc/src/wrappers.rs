//! The command name of a command that `builtin`, `command`, or `exec` wraps.

use brush_parser::{
    ParserOptions,
    ast::{CommandPrefixOrSuffixItem, SimpleCommand, Word},
    word::WordPiece,
};

use crate::words::{item_word, suffix_words};

/// The commands that run the command after their options: `builtin`,
/// `command`, and `exec`. In a subshell, `exec` can run a builtin.
pub const WRAPPERS: [&str; 3] = ["builtin", "command", "exec"];

/// The words of a command up to its name.
pub struct Walk<'program> {
    /// The first word, each word of `builtin`, `command`, or `exec` and of
    /// their options, and the command name. The value of `exec -a` is not
    /// one of them, unless it can give zero words or more than one word:
    /// then it is the command name.
    pub words: Vec<&'program Word>,
    /// The command name, or `None` if lsc finds none, as for `command -v`.
    pub name: Option<&'program Word>,
    /// The words after the command name.
    pub arguments: Vec<&'program Word>,
}

/// Returns the words of a command up to its name. After `builtin`,
/// `command`, or `exec`, the name is the first word that is not an option.
/// `command -v` and `command -V` only print what a name is, so they run no
/// command. An option that lsc cannot read counts as the command name.
pub fn walk(command: &SimpleCommand) -> Option<Walk<'_>> {
    let first = command.word_or_name.as_ref()?;
    let mut rest = suffix_words(command);
    let mut walk = Walk {
        words: vec![first],
        name: None,
        arguments: Vec::new(),
    };
    let mut current = first;
    loop {
        let wrapper = brush_parser::unquote_str(&current.value);
        if !WRAPPERS.contains(&wrapper.as_str()) {
            walk.name = Some(current);
            walk.arguments = rest.collect();
            return Some(walk);
        }
        let Some(next) = wrapped_command(&wrapper, &mut rest, &mut walk.words) else {
            return Some(walk);
        };
        walk.words.push(next);
        current = next;
    }
}

/// Returns the command name and its arguments (see [`walk`]).
pub fn invocation(command: &SimpleCommand) -> Option<(&Word, impl Iterator<Item = &Word>)> {
    let walk = walk(command)?;
    Some((walk.name?, walk.arguments.into_iter()))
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

/// Returns `true` if lsc reads a word as bash runs it, after quote
/// removal: it has no expansion, no `$'…'` or `$"…"` quotes, no brace
/// expansion, no pattern character outside quotes, and no `~`.
fn is_readable(word: &Word) -> bool {
    !crate::expansions::has_expansion(&word.value)
        && !crate::word_count::has_brace_expansion(&word.value)
        && brush_parser::word::parse(&word.value, &ParserOptions::default()).is_ok_and(|pieces| {
            pieces.iter().all(|piece| match &piece.piece {
                WordPiece::Text(text) => !text.contains(crate::word_count::PATTERN_CHARACTERS),
                WordPiece::SingleQuotedText(_)
                | WordPiece::DoubleQuotedSequence(_)
                | WordPiece::EscapeSequence(_) => true,
                WordPiece::AnsiCQuotedText(_)
                | WordPiece::GettextDoubleQuotedSequence(_)
                | WordPiece::TildeExpansion(_)
                | WordPiece::ParameterExpansion(_)
                | WordPiece::CommandSubstitution(_)
                | WordPiece::BackquotedCommandSubstitution(_)
                | WordPiece::ArithmeticExpression(_) => false,
            })
        })
}

/// Reads the options of a wrapper into `options`, and returns the word
/// after them. Returns `None` for an option that does not run a command.
fn wrapped_command<'program>(
    wrapper: &str,
    words: &mut impl Iterator<Item = &'program Word>,
    options: &mut Vec<&'program Word>,
) -> Option<&'program Word> {
    loop {
        let word = words.next()?;
        if !is_readable(word) {
            return Some(word);
        }
        let literal = brush_parser::unquote_str(&word.value);
        let Some(flags) = literal.strip_prefix('-').filter(|flags| !flags.is_empty()) else {
            return Some(word);
        };
        options.push(word);
        if flags == "-" {
            return words.next();
        }
        match read_flags(wrapper, flags, words) {
            Flags::Next => {}
            Flags::NoCommand => return None,
            Flags::Name(name) => return Some(name),
        }
    }
}

/// What reading a group of wrapper flags found.
enum Flags<'program> {
    /// The flags take no command name, and the next word is read as an
    /// option or the command name.
    Next,
    /// The flags do not run a command, as for `command -v`.
    NoCommand,
    /// The value of `exec -a` can give zero words or more than one word,
    /// so the command name is that value word.
    Name(&'program Word),
}

/// Reads one group of flags of a wrapper. `command -p` and `exec -c` or
/// `-l` take nothing. `exec -a NAME` takes a value, in the same word after
/// `a` or in the next word; a value that can give zero words or more than
/// one word, such as `{a,eval}`, `*`, or `"$@"`, is the command name.
/// Returns `Flags::NoCommand` for each other flag.
fn read_flags<'program>(
    wrapper: &str,
    flags: &str,
    words: &mut impl Iterator<Item = &'program Word>,
) -> Flags<'program> {
    if wrapper == "command" {
        return if flags.chars().all(|flag| flag == 'p') {
            Flags::Next
        } else {
            Flags::NoCommand
        };
    }
    if wrapper != "exec" {
        return Flags::NoCommand;
    }
    for (index, flag) in flags.char_indices() {
        match flag {
            'c' | 'l' => {}
            'a' if index + 1 == flags.len() => {
                let Some(value) = words.next() else {
                    return Flags::NoCommand;
                };
                if !crate::word_count::gives_one_word(&value.value) {
                    return Flags::Name(value);
                }
            }
            'a' => return Flags::Next,
            _ => return Flags::NoCommand,
        }
    }
    Flags::Next
}
