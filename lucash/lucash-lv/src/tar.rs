//! A reader of plain tar archives, for the archives of the module proxy.
//!
//! It writes only regular files and folders. It skips symlinks, hard
//! links, and special files, so an archive cannot point outside its folder,
//! and it rejects a path that is absolute or that has `..`. It reads the
//! ustar name and prefix, a pax `path` record, and a GNU long name. Thus
//! lucash needs no `tar` command to unpack a package.

use std::{
    fs,
    path::{Component, Path},
};

use crate::tree::cannot;

const BLOCK: usize = 512;

/// The kind of an entry.
enum Kind {
    File,
    Folder,
    Other,
}

/// One entry of an archive.
struct Entry<'archive> {
    path: String,
    kind: Kind,
    executable: bool,
    data: &'archive [u8],
}

/// Unpacks a tar archive with one top folder into a folder, without the
/// top folder.
pub fn unpack(archive: &[u8], into: &Path) -> Result<(), String> {
    let entries = entries(archive)?;
    fs::create_dir_all(into).map_err(|error| cannot("write", into, &error))?;
    for entry in &entries {
        write(entry, into)?;
    }
    Ok(())
}

fn entries(archive: &[u8]) -> Result<Vec<Entry<'_>>, String> {
    let mut entries = Vec::new();
    let mut next_path: Option<String> = None;
    let mut offset = 0;
    while let Some(header) = header_at(archive, offset)? {
        let size = number(header.get(124..136))?;
        let start = offset + BLOCK;
        let data = start
            .checked_add(size)
            .and_then(|end| archive.get(start..end))
            .ok_or_else(|| String::from("the archive ends inside a file"))?;
        offset = start + size.div_ceil(BLOCK) * BLOCK;
        match header.get(156).copied().unwrap_or(0) {
            b'x' => next_path = pax_path(data)?.or_else(|| next_path.take()),
            b'L' => next_path = Some(text(data)),
            b'g' | b'K' => {}
            flag => entries.push(Entry {
                path: next_path.take().unwrap_or_else(|| name(header)),
                kind: kind(flag),
                executable: number(header.get(100..108))? & 0o111 != 0,
                data,
            }),
        }
    }
    Ok(entries)
}

/// Returns the header at an offset, or `None` at the zero block that ends
/// the archive.
fn header_at(archive: &[u8], offset: usize) -> Result<Option<&[u8]>, String> {
    let header = archive
        .get(offset..offset + BLOCK)
        .ok_or_else(|| String::from("the archive ends inside a header"))?;
    if header.iter().all(|byte| *byte == 0) {
        return Ok(None);
    }
    let wrong = || String::from("the archive has a header with a wrong checksum");
    let stored = number(header.get(148..156)).map_err(|_error| wrong())?;
    let sum: usize = (0..)
        .zip(header)
        .map(|(at, byte)| {
            let counted = if (148..156).contains(&at) {
                b' '
            } else {
                *byte
            };
            usize::from(counted)
        })
        .sum();
    (sum == stored).then_some(Some(header)).ok_or_else(wrong)
}

/// Reads an octal number field: spaces, octal digits, then NULs or
/// spaces. Each other byte, such as a base-256 number, is an error.
fn number(field: Option<&[u8]>) -> Result<usize, String> {
    let not_octal = || String::from("the archive has a number that is not octal");
    let field = field.ok_or_else(not_octal)?;
    let start = field
        .iter()
        .position(|byte| *byte != b' ')
        .unwrap_or(field.len());
    let rest = field.get(start..).unwrap_or_default();
    let end = rest
        .iter()
        .position(|byte| matches!(byte, 0 | b' '))
        .unwrap_or(rest.len());
    let (digits, after) = rest.split_at(end);
    let octal = digits.iter().all(|byte| (b'0'..=b'7').contains(byte));
    if !octal || after.iter().any(|byte| !matches!(byte, 0 | b' ')) {
        return Err(not_octal());
    }
    let text: String = digits.iter().map(|byte| char::from(*byte)).collect();
    if text.is_empty() {
        return Ok(0);
    }
    usize::from_str_radix(&text, 8).map_err(|_error| not_octal())
}

/// Returns the ustar path of a header: the prefix of a POSIX header, a
/// `/`, and the name.
fn name(header: &[u8]) -> String {
    let name = text(header.get(..100).unwrap_or_default());
    let posix = header.get(257..263) == Some(b"ustar\0".as_slice());
    let prefix = if posix {
        text(header.get(345..500).unwrap_or_default())
    } else {
        String::new()
    };
    if prefix.is_empty() {
        name
    } else {
        format!("{prefix}/{name}")
    }
}

/// Returns the last `path` of the records of a pax header, such as
/// `30 path=repo/a/long/name.lsh`. Each record starts with its length in
/// bytes, so a value can hold a newline.
fn pax_path(data: &[u8]) -> Result<Option<String>, String> {
    let not_valid = || String::from("the archive has a pax header that is not valid");
    let mut rest = data;
    let mut path = None;
    while !rest.is_empty() {
        let (record, after) = pax_record(rest).ok_or_else(not_valid)?;
        if let Some(value) = record.strip_prefix(b"path=") {
            path = Some(String::from_utf8_lossy(value).into_owned());
        }
        rest = after;
    }
    Ok(path)
}

/// Splits the first record of pax data into its `key=value` text and the
/// data after it.
fn pax_record(data: &[u8]) -> Option<(&[u8], &[u8])> {
    let space = data.iter().position(|byte| *byte == b' ')?;
    let length: usize = std::str::from_utf8(data.get(..space)?).ok()?.parse().ok()?;
    let record = data.get(space + 1..length)?.strip_suffix(b"\n")?;
    Some((record, data.get(length..)?))
}

/// Returns the text of a field up to its first NUL.
fn text(bytes: &[u8]) -> String {
    let end = bytes
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(bytes.len());
    String::from_utf8_lossy(bytes.get(..end).unwrap_or_default()).into_owned()
}

const fn kind(flag: u8) -> Kind {
    match flag {
        b'0' | b'7' | 0 => Kind::File,
        b'5' => Kind::Folder,
        _ => Kind::Other,
    }
}

fn write(entry: &Entry<'_>, into: &Path) -> Result<(), String> {
    let Some(relative) = relative(&entry.path)? else {
        return Ok(());
    };
    let target = into.join(relative);
    match entry.kind {
        Kind::Folder => {
            fs::create_dir_all(&target).map_err(|error| cannot("write", &target, &error))
        }
        Kind::File => write_file(&target, entry),
        Kind::Other => Ok(()),
    }
}

/// Returns the path of an entry without its top folder, or `None` for the
/// top folder. A path that is absolute, that has `..` or a backslash, or
/// that this system reads as more than plain names, such as `C:` on
/// Windows, is an error, also in the top folder. Each part is one plain
/// name, because Windows reads a drive such as `C:` only at the start of a
/// path.
fn relative(path: &str) -> Result<Option<String>, String> {
    let outside = || format!("the archive has a path outside its folder: {path}");
    let parts: Vec<&str> = path
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    if path.starts_with('/') || path.contains('\\') || parts.contains(&"..") {
        return Err(outside());
    }
    let plain = parts.iter().all(|part| {
        let mut components = Path::new(part).components();
        matches!(
            (components.next(), components.next()),
            (Some(Component::Normal(_)), None)
        )
    });
    if !plain {
        return Err(outside());
    }
    let rest = parts.get(1..).unwrap_or_default().join("/");
    Ok((!rest.is_empty()).then_some(rest))
}

fn write_file(target: &Path, entry: &Entry<'_>) -> Result<(), String> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|error| cannot("write", parent, &error))?;
    }
    fs::write(target, entry.data).map_err(|error| cannot("write", target, &error))?;
    if entry.executable {
        crate::tool::make_executable(target)?;
    }
    Ok(())
}
