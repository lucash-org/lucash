//! A reader of plain tar archives, for the archives of the module proxy.
//!
//! It writes only regular files and folders. It skips symlinks, hard
//! links, and special files, so an archive cannot point outside its folder,
//! and it rejects a path that is absolute or that has `..`. It reads the
//! ustar name and prefix, a pax `path` record, and a GNU long name. Thus
//! lucash needs no `tar` command to unpack a package.

use std::{fs, path::Path};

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
            b'x' => next_path = pax_path(data).or_else(|| next_path.take()),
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

/// Reads an octal number field: spaces, digits, then a NUL or a space.
fn number(field: Option<&[u8]>) -> Result<usize, String> {
    let not_octal = || String::from("the archive has a number that is not octal");
    let field = field.ok_or_else(not_octal)?;
    let digits: String = field
        .iter()
        .skip_while(|byte| **byte == b' ')
        .take_while(|byte| byte.is_ascii_digit())
        .map(|byte| char::from(*byte))
        .collect();
    if digits.is_empty() {
        return Ok(0);
    }
    usize::from_str_radix(&digits, 8).map_err(|_error| not_octal())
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

/// Returns the `path` of the records of a pax header, such as
/// `30 path=repo/a/long/name.lsh`.
fn pax_path(data: &[u8]) -> Option<String> {
    String::from_utf8_lossy(data)
        .lines()
        .find_map(|record| record.split_once(' ')?.1.strip_prefix("path="))
        .map(str::to_owned)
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
/// top folder. A path that is absolute or that has `..` is an error.
fn relative(path: &str) -> Result<Option<String>, String> {
    let parts: Vec<&str> = path
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    if path.starts_with('/') || parts.contains(&"..") {
        return Err(format!("the archive has a path outside its folder: {path}"));
    }
    let rest = parts.get(1..).unwrap_or_default();
    Ok((!rest.is_empty()).then(|| rest.join("/")))
}

fn write_file(target: &Path, entry: &Entry<'_>) -> Result<(), String> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|error| cannot("write", parent, &error))?;
    }
    fs::write(target, entry.data).map_err(|error| cannot("write", target, &error))?;
    if entry.executable {
        make_executable(target)?;
    }
    Ok(())
}

#[cfg(unix)]
fn make_executable(target: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(target, fs::Permissions::from_mode(0o755))
        .map_err(|error| cannot("write", target, &error))
}

#[cfg(not(unix))]
fn make_executable(_target: &Path) -> Result<(), String> {
    Ok(())
}
