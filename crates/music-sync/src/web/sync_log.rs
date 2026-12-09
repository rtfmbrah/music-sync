use std::{
    fs::OpenOptions,
    io::{self, Read, Seek, SeekFrom},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
};

// One lookback byte identifies a complete line at the 64 KiB boundary.
const MAX_BYTES: usize = 64 * 1024 + 1;
const MAX_LINES: usize = 200;

/// The device and inode of a log file, which tell a rotated file from the current one.
type FileIdentity = (u64, u64);

// Reopen on every request to follow rotation and never wait on a FIFO.
fn read_tail(path: &Path, limit: usize) -> io::Result<(Vec<String>, usize, Option<FileIdentity>)> {
    if limit == 0 {
        return Ok((Vec::new(), 0, None));
    }
    let mut file = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
    {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok((Vec::new(), 0, None)),
        Err(error) => return Err(error),
    };
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid log file",
        ));
    }
    let bounded = metadata.len() >= limit as u64 && metadata.len() > 0;
    let start = if bounded {
        metadata.len() - limit as u64
    } else {
        0
    };
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    file.take(limit as u64).read_to_end(&mut bytes)?;
    let bytes_read = bytes.len();
    // In a bounded read, the first byte is only a lookback. If it is not a
    // newline, discard the partial event and any partial UTF-8 sequence.
    if bounded && !bytes.is_empty() {
        match bytes.iter().position(|byte| *byte == b'\n') {
            Some(end) => {
                bytes.drain(..=end);
            }
            None => bytes.clear(),
        }
    }
    Ok((
        String::from_utf8_lossy(&bytes)
            .lines()
            .map(str::to_owned)
            .collect(),
        bytes_read,
        Some((metadata.dev(), metadata.ino())),
    ))
}

pub(super) fn tail(path: &Path) -> io::Result<Vec<String>> {
    let (current, used, current_identity) = read_tail(path, MAX_BYTES)?;
    let mut lines = if current.len() < MAX_LINES {
        let (previous, _, previous_identity) = read_tail(
            &path.with_extension("log.1"),
            MAX_BYTES.saturating_sub(used),
        )?;
        if current_identity.is_some() && current_identity == previous_identity {
            Vec::new()
        } else {
            previous
        }
    } else {
        Vec::new()
    };
    lines.extend(current);
    if lines.len() > MAX_LINES {
        lines.drain(..lines.len() - MAX_LINES);
    }
    Ok(lines)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        ffi::CString,
        fmt::Write as _,
        fs,
        os::unix::{ffi::OsStrExt, fs::symlink},
    };

    #[test]
    fn empty_partial_rotation_and_reopening() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sync.log");
        assert!(tail(&path).unwrap().is_empty());
        fs::write(&path, "first\nsecond\n").unwrap();
        fs::rename(&path, path.with_extension("log.1")).unwrap();
        fs::write(&path, "partial").unwrap();
        assert_eq!(tail(&path).unwrap(), ["first", "second", "partial"]);
        fs::write(&path, "new\n").unwrap();
        assert_eq!(tail(&path).unwrap(), ["first", "second", "new"]);
        fs::write(&path, "").unwrap();
        assert_eq!(tail(&path).unwrap(), ["first", "second"]);
        fs::remove_file(&path).unwrap();
        fs::hard_link(path.with_extension("log.1"), &path).unwrap();
        assert_eq!(tail(&path).unwrap(), ["first", "second"]);
    }

    #[test]
    fn caps_lines_and_bytes_without_returning_partial_prefix() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sync.log");
        fs::write(
            &path,
            (0..250).fold(String::new(), |mut text, n| {
                writeln!(text, "line {n}").unwrap();
                text
            }),
        )
        .unwrap();
        let lines = tail(&path).unwrap();
        assert_eq!(lines.len(), MAX_LINES);
        assert_eq!(lines.first().unwrap(), "line 50");
        assert_eq!(lines.last().unwrap(), "line 249");
        fs::write(&path, format!("{}\nlast\n", "x".repeat(MAX_BYTES))).unwrap();
        assert_eq!(tail(&path).unwrap(), ["last"]);
        let complete = format!("oldest\n{}", "x".repeat(MAX_BYTES - 1 - "oldest\n".len()));
        fs::write(&path, format!("discard\n{complete}")).unwrap();
        let lines = tail(&path).unwrap();
        assert_eq!(lines.first().unwrap(), "oldest");
        assert_eq!(
            lines.last().unwrap().len(),
            MAX_BYTES - 1 - "oldest\n".len()
        );
    }

    #[test]
    fn rejects_symlinks_and_special_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sync.log");
        symlink("missing", &path).unwrap();
        assert!(tail(&path).is_err());
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        assert!(tail(&path).is_err());
        fs::remove_dir(&path).unwrap();
        let name = CString::new(path.as_os_str().as_bytes()).unwrap();
        // SAFETY: `name` is a NUL-terminated path that lives through the call.
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        assert!(tail(&path).is_err());
    }
}
