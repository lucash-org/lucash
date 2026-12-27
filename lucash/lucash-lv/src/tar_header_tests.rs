//! Tests of the header fields of tar archives: names, numbers, checksums,
//! and pax records.

use std::fs;

use crate::tar_tests::{BLOCK, archive, entry, header, put, seal, unpacked};

#[test]
fn a_pax_path_and_a_gnu_long_name_give_the_name_of_the_next_entry() {
    let pax_path = format!("repo/{}/pax.lsh", "p".repeat(120));
    let pax_record = format!("path={pax_path}\n");
    let record = format!("{} {pax_record}", pax_record.len() + 4);
    let gnu_path = format!("repo/{}/gnu.lsh", "g".repeat(120));
    let bytes = archive(&[
        entry(
            "pax_global_header",
            b'g',
            b"52 comment=0123456789012345678901234567890123456789\n",
        ),
        entry("PaxHeaders/pax.lsh", b'x', record.as_bytes()),
        entry("repo/short-pax.lsh", b'0', b"echo pax\n"),
        entry("././@LongLink", b'L', format!("{gnu_path}\0").as_bytes()),
        entry("repo/short-gnu.lsh", b'0', b"echo gnu\n"),
    ]);

    let (folder, result) = unpacked(&bytes);

    assert_eq!(result, Ok(()));
    let files = folder.path().join("files");
    let read = |path: &str| fs::read_to_string(files.join(path.trim_start_matches("repo/")));
    assert_eq!(read(&pax_path).unwrap(), "echo pax\n");
    assert_eq!(read(&gnu_path).unwrap(), "echo gnu\n");
    assert!(!files.join("short-pax.lsh").exists());
    assert!(!files.join("pax_global_header").exists());
}

#[test]
fn text_that_is_not_an_archive_is_an_error() {
    let (_folder, result) = unpacked(b"not a tar archive");

    assert_eq!(
        result,
        Err(String::from("the archive ends inside a header"))
    );
}

#[test]
fn a_header_with_a_wrong_checksum_is_an_error() {
    let mut bytes = archive(&[entry("repo/mod.lsh", b'0', b"echo module\n")]);
    bytes[0] = b'x';

    let (_folder, result) = unpacked(&bytes);

    assert_eq!(
        result,
        Err(String::from(
            "the archive has a header with a wrong checksum"
        ))
    );
}

#[test]
fn a_file_that_the_archive_cuts_off_is_an_error() {
    let mut bytes = header("repo/mod.lsh", b'0', 4096, "0000644");
    bytes.extend_from_slice(b"echo");

    let (_folder, result) = unpacked(&bytes);

    assert_eq!(result, Err(String::from("the archive ends inside a file")));
}

#[test]
fn a_number_with_a_letter_or_in_base_256_is_an_error() {
    for size in [b"0000000001x\0".as_slice(), b"\x80\0\0\0\0\0\0\0\0\0\0\x09"] {
        let mut bytes = archive(&[entry("repo/mod.lsh", b'0', b"echo module\n")]);
        put(&mut bytes, 124, size);
        seal(bytes.get_mut(..BLOCK).unwrap());

        let (_folder, result) = unpacked(&bytes);

        assert_eq!(
            result,
            Err(String::from("the archive has a number that is not octal"))
        );
    }
}

/// A pax record: its length in bytes, a space, the key, `=`, the value,
/// and a newline. The length counts its own digits.
fn pax_record(key: &str, value: &str) -> String {
    let body = format!(" {key}={value}\n");
    let mut length = body.len() + 1;
    while length.to_string().len() + body.len() != length {
        length += 1;
    }
    format!("{length}{body}")
}

#[test]
fn a_pax_header_reads_each_record_by_its_length() {
    let records = pax_record("comment", "a note\n20 path=repo/fake.lsh")
        + &pax_record("path", "repo/real.lsh");
    let bytes = archive(&[
        entry("PaxHeaders/mod.lsh", b'x', records.as_bytes()),
        entry("repo/short.lsh", b'0', b"echo real\n"),
    ]);

    let (folder, result) = unpacked(&bytes);

    assert_eq!(result, Ok(()));
    let files = folder.path().join("files");
    assert_eq!(
        fs::read_to_string(files.join("real.lsh")).unwrap(),
        "echo real\n"
    );
    assert!(!files.join("fake.lsh").exists());
}

#[test]
fn a_pax_header_with_a_wrong_length_is_an_error() {
    let bytes = archive(&[
        entry("PaxHeaders/mod.lsh", b'x', b"99 path=repo/real.lsh\n"),
        entry("repo/short.lsh", b'0', b"echo real\n"),
    ]);

    let (_folder, result) = unpacked(&bytes);

    assert_eq!(
        result,
        Err(String::from(
            "the archive has a pax header that is not valid"
        ))
    );
}
