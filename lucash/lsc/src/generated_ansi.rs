//! The ANSI-C quoted part of a here-document delimiter.

/// Reads an ANSI-C quoted part of a delimiter word from the index of
/// its first letter, decodes its escapes, and returns the index after
/// its closing quote and whether the quote stays open on the next line.
pub fn read_ansi(letters: &[char], mut next: usize, delimiter: &mut String) -> (usize, bool) {
    while let Some(&letter) = letters.get(next) {
        next += 1;
        match letter {
            '\'' => return (next, false),
            '\\' => {
                let Some(after) = read_escape(letters, next, delimiter) else {
                    return (next, true);
                };
                next = after;
            }
            _ => delimiter.push(letter),
        }
    }
    delimiter.push('\n');
    (next, true)
}

/// Pushes the character that the escape after the backslash makes into
/// the delimiter, and returns the index after the escape, or `None`
/// when the backslash stands at the end of the line.
fn read_escape(letters: &[char], next: usize, delimiter: &mut String) -> Option<usize> {
    let &escaped = letters.get(next)?;
    let after = next + 1;
    if let Some(decoded) = simple_escape(escaped) {
        delimiter.push(decoded);
        return Some(after);
    }
    match escaped {
        'x' | 'u' | 'U' => Some(read_hex_escape(letters, after, escaped, delimiter)),
        '0'..='7' => {
            let (decoded, end) = octal_escape(letters, next);
            delimiter.push(decoded);
            Some(end)
        }
        'c' => {
            let &target = letters.get(after)?;
            delimiter.push(control(target));
            Some(after + 1)
        }
        other => {
            delimiter.push('\\');
            delimiter.push(other);
            Some(after)
        }
    }
}

/// Returns the character of an ANSI-C escape that takes one letter.
const fn simple_escape(letter: char) -> Option<char> {
    Some(match letter {
        'a' => '\u{7}',
        'b' => '\u{8}',
        'e' | 'E' => '\u{1b}',
        'f' => '\u{c}',
        'n' => '\n',
        'r' => '\r',
        't' => '\t',
        'v' => '\u{b}',
        '\\' => '\\',
        '\'' => '\'',
        '"' => '"',
        '?' => '?',
        _ => return None,
    })
}

/// Pushes the character of a hexadecimal escape into the delimiter and
/// returns the index after it, keeping the escape as written if it has
/// no hexadecimal digits.
fn read_hex_escape(letters: &[char], start: usize, kind: char, delimiter: &mut String) -> usize {
    let count = match kind {
        'x' => 2,
        'u' => 4,
        _ => 8,
    };
    let (decoded, after) = hex_escape(letters, start, count);
    if let Some(decoded) = decoded {
        delimiter.push(decoded);
    } else {
        delimiter.push('\\');
        delimiter.push(kind);
    }
    after
}

/// Reads up to the count of hexadecimal digits at the index, and
/// returns the character they make, if any, and the index after them.
fn hex_escape(letters: &[char], start: usize, count: usize) -> (Option<char>, usize) {
    let mut value = 0u32;
    let mut read = 0;
    while read < count {
        let Some(digit) = letters
            .get(start + read)
            .and_then(|letter| letter.to_digit(16))
        else {
            break;
        };
        value = value * 16 + digit;
        read += 1;
    }
    let decoded = if read == 0 {
        None
    } else {
        Some(char::from_u32(value).unwrap_or('\u{FFFD}'))
    };
    (decoded, start + read)
}

/// Reads up to three octal digits at the index, and returns the
/// character they make and the index after them.
fn octal_escape(letters: &[char], start: usize) -> (char, usize) {
    let mut value = 0u32;
    let mut read = 0;
    while read < 3 {
        let Some(digit) = letters
            .get(start + read)
            .and_then(|letter| letter.to_digit(8))
        else {
            break;
        };
        value = value * 8 + digit;
        read += 1;
    }
    let decoded = char::from_u32(value & 0xff).unwrap_or('\u{FFFD}');
    (decoded, start + read)
}

/// Returns the control character that `\c` makes with the letter.
fn control(letter: char) -> char {
    if letter == '?' {
        return '\u{7f}';
    }
    let value = u32::from(letter.to_ascii_uppercase()) % 0x20;
    if value == 0 {
        return '\u{1f}';
    }
    char::from_u32(value).unwrap_or('?')
}
