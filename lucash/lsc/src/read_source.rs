//! Bounded reads for static-analysis source and declaration dependencies.

use std::{
    fs::File,
    io::{self, Read},
    path::Path,
};

const MAX_SOURCE_BYTES: u64 = 16 * 1024 * 1024;

/// Read a regular UTF-8 source file within the static-analysis size budget.
/// A symlink to a device or FIFO must not be opened as a source dependency.
pub fn regular(path: impl AsRef<Path>) -> io::Result<String> {
    let path = path.as_ref();
    check_metadata(&std::fs::metadata(path)?)?;
    let file = File::open(path)?;
    check_metadata(&file.metadata()?)?;
    let mut text = String::new();
    file.take(MAX_SOURCE_BYTES + 1).read_to_string(&mut text)?;
    if u64::try_from(text.len()).unwrap_or(u64::MAX) > MAX_SOURCE_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "source exceeds 16 MiB",
        ));
    }
    Ok(text)
}

fn check_metadata(metadata: &std::fs::Metadata) -> io::Result<()> {
    if !metadata.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "source is not a regular file",
        ));
    }
    if metadata.len() > MAX_SOURCE_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "source exceeds 16 MiB",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{MAX_SOURCE_BYTES, regular};

    #[test]
    fn reads_regular_text_but_rejects_large_and_nonregular_sources() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("source.lsh");
        std::fs::write(&path, "echo hi").unwrap();
        assert_eq!(regular(&path).unwrap(), "echo hi");
        std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_len(MAX_SOURCE_BYTES + 1)
            .unwrap();
        assert!(regular(&path).unwrap_err().to_string().contains("16 MiB"));
        assert!(
            regular(dir.path())
                .unwrap_err()
                .to_string()
                .contains("regular file")
        );
    }
}
