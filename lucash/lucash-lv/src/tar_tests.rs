use std::{fs, process::Command};

use crate::tar::unpack;

pub const BLOCK: usize = 512;

pub fn put(block: &mut [u8], at: usize, bytes: &[u8]) {
    block[at..at + bytes.len()].copy_from_slice(bytes);
}

/// A ustar header with a valid checksum.
pub fn header(name: &str, flag: u8, size: usize, mode: &str) -> Vec<u8> {
    let mut block = vec![0_u8; BLOCK];
    put(&mut block, 0, name.as_bytes());
    put(&mut block, 100, format!("{mode}\0").as_bytes());
    put(&mut block, 124, format!("{size:011o}\0").as_bytes());
    put(&mut block, 156, &[flag]);
    put(&mut block, 257, b"ustar\x0000");
    seal(&mut block);
    block
}

/// Writes the checksum of a header.
pub fn seal(block: &mut [u8]) {
    put(block, 148, b"        ");
    let sum: u32 = block.iter().map(|byte| u32::from(*byte)).sum();
    put(block, 148, format!("{sum:06o}\0 ").as_bytes());
}

/// A header and its data, with the data padded to a whole block.
pub fn entry(name: &str, flag: u8, data: &[u8]) -> Vec<u8> {
    let mut bytes = header(name, flag, data.len(), "0000644");
    bytes.extend_from_slice(data);
    bytes.resize(bytes.len().div_ceil(BLOCK) * BLOCK, 0);
    bytes
}

/// An archive of entries, with the two zero blocks at its end.
pub fn archive(entries: &[Vec<u8>]) -> Vec<u8> {
    let mut bytes: Vec<u8> = entries.concat();
    bytes.resize(bytes.len() + 2 * BLOCK, 0);
    bytes
}

pub fn unpacked(bytes: &[u8]) -> (tempfile::TempDir, Result<(), String>) {
    let folder = tempfile::tempdir().unwrap();
    let result = unpack(bytes, &folder.path().join("files"));
    (folder, result)
}

#[test]
fn an_archive_from_the_tar_command_unpacks_without_its_top_folder() {
    let source = tempfile::tempdir().unwrap();
    let top = source.path().join("repo-abc");
    let long = "a-long-folder-name-that-makes-the-path-longer-than-one-hundred-bytes-in-the-archive-of-the-tar-command";
    fs::create_dir_all(top.join(long).join("lib")).unwrap();
    fs::write(top.join("mod.lsh"), "echo module\n").unwrap();
    fs::write(top.join(long).join("lib").join("util.lsh"), "echo util\n").unwrap();
    let file = source.path().join("archive.tar");
    let status = Command::new("tar")
        .env("COPYFILE_DISABLE", "1")
        .arg("-cf")
        .arg(&file)
        .arg("-C")
        .arg(source.path())
        .arg("repo-abc")
        .status()
        .unwrap();
    assert!(status.success());

    let (folder, result) = unpacked(&fs::read(&file).unwrap());

    assert_eq!(result, Ok(()));
    let files = folder.path().join("files");
    assert_eq!(
        fs::read_to_string(files.join("mod.lsh")).unwrap(),
        "echo module\n"
    );
    assert_eq!(
        fs::read_to_string(files.join(long).join("lib").join("util.lsh")).unwrap(),
        "echo util\n"
    );
}

#[test]
fn a_symlink_and_a_hard_link_are_not_written() {
    let bytes = archive(&[
        entry("repo/mod.lsh", b'0', b"echo module\n"),
        entry("repo/link", b'2', b""),
        entry("repo/hard", b'1', b""),
    ]);

    let (folder, result) = unpacked(&bytes);

    assert_eq!(result, Ok(()));
    let files = folder.path().join("files");
    assert!(files.join("mod.lsh").is_file());
    assert!(fs::symlink_metadata(files.join("link")).is_err());
    assert!(fs::symlink_metadata(files.join("hard")).is_err());
}

#[test]
fn a_path_with_two_dots_is_an_error_and_writes_nothing_outside() {
    let bytes = archive(&[entry("repo/../outside.lsh", b'0', b"echo outside\n")]);

    let (folder, result) = unpacked(&bytes);

    assert_eq!(
        result,
        Err(String::from(
            "the archive has a path outside its folder: repo/../outside.lsh"
        ))
    );
    assert!(!folder.path().join("outside.lsh").exists());
}

#[test]
fn a_path_with_a_backslash_is_an_error() {
    let bytes = archive(&[entry("repo/..\\..\\outside.lsh", b'0', b"echo outside\n")]);

    let (_folder, result) = unpacked(&bytes);

    assert_eq!(
        result,
        Err(String::from(
            "the archive has a path outside its folder: repo/..\\..\\outside.lsh"
        ))
    );
}

#[cfg(windows)]
#[test]
fn a_path_with_a_drive_is_an_error() {
    for path in ["repo/C:/outside.lsh", "repo/C:outside.lsh"] {
        let bytes = archive(&[entry(path, b'0', b"echo outside\n")]);

        let (_folder, result) = unpacked(&bytes);

        assert_eq!(
            result,
            Err(format!("the archive has a path outside its folder: {path}"))
        );
    }
}

#[cfg(windows)]
#[test]
fn a_top_folder_with_a_drive_is_an_error() {
    let bytes = archive(&[entry("C:/outside.lsh", b'0', b"echo outside\n")]);

    let (_folder, result) = unpacked(&bytes);

    assert_eq!(
        result,
        Err(String::from(
            "the archive has a path outside its folder: C:/outside.lsh"
        ))
    );
}

#[test]
fn an_absolute_path_is_an_error() {
    let bytes = archive(&[entry("/tmp/outside.lsh", b'0', b"echo outside\n")]);

    let (_folder, result) = unpacked(&bytes);

    assert_eq!(
        result,
        Err(String::from(
            "the archive has a path outside its folder: /tmp/outside.lsh"
        ))
    );
}

#[cfg(unix)]
#[test]
fn an_executable_file_stays_executable() {
    use std::{os::unix::fs::PermissionsExt, path::Path};

    let mut tool = header("repo/bin/tool", b'0', 3, "0000755");
    tool.extend_from_slice(b"run");
    tool.resize(2 * BLOCK, 0);
    let bytes = archive(&[tool, entry("repo/data.txt", b'0', b"data")]);

    let (folder, result) = unpacked(&bytes);

    assert_eq!(result, Ok(()));
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o111;
    let files = folder.path().join("files");
    assert_ne!(mode(&files.join("bin/tool")), 0);
    assert_eq!(mode(&files.join("data.txt")), 0);
}

/// Makes a git repository with a file in a long folder, an executable
/// file, and a symlink, and returns the bytes of its `git archive`.
#[cfg(unix)]
fn git_archive(long: &str) -> Vec<u8> {
    use std::os::unix::fs::{PermissionsExt, symlink};

    let source = tempfile::tempdir().unwrap();
    let repository = source.path().join("retry");
    fs::create_dir_all(repository.join(long)).unwrap();
    fs::write(repository.join("mod.lsh"), "echo module\n").unwrap();
    fs::write(repository.join(long).join("deep.lsh"), "echo deep\n").unwrap();
    fs::write(repository.join("tool"), "echo tool\n").unwrap();
    fs::set_permissions(repository.join("tool"), fs::Permissions::from_mode(0o755)).unwrap();
    symlink("/etc/hosts", repository.join("hosts")).unwrap();
    let git = |arguments: &[&str]| crate::test_mirror::git(&repository, arguments);
    git(&["init", "--quiet"]);
    git(&["add", "."]);
    git(&["commit", "--quiet", "-m", "first"]);
    let file = source.path().join("archive.tar");
    git(&[
        "archive",
        "--prefix=repo-abc/",
        "-o",
        &file.to_string_lossy(),
        "HEAD",
    ]);
    fs::read(&file).unwrap()
}

#[cfg(unix)]
#[test]
fn an_archive_from_git_archive_unpacks_its_regular_files_only() {
    use std::os::unix::fs::PermissionsExt;

    let long = "l".repeat(120);

    let (folder, result) = unpacked(&git_archive(&long));

    assert_eq!(result, Ok(()));
    let files = folder.path().join("files");
    let expected = [
        format!("{long}/deep.lsh"),
        "mod.lsh".to_owned(),
        "tool".to_owned(),
    ];
    assert_eq!(crate::tree::files(&files).unwrap(), expected);
    let mode = fs::metadata(files.join("tool"))
        .unwrap()
        .permissions()
        .mode();
    assert_ne!(mode & 0o111, 0);
    assert!(fs::symlink_metadata(files.join("hosts")).is_err());
}
