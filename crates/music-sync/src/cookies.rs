use std::{
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    os::{fd::AsRawFd, unix::fs::MetadataExt},
    path::Path,
    process::Command,
};

use music_sync_adapters::rejection_marker;
use music_sync_app::ports::{Error, Result};

use crate::config::private_dir;

const MAX_COOKIE: u64 = 512 * 1024;

pub fn import(path: &Path, pipe: bool, editor: bool) -> Result<()> {
    let parent = private_parent(path)?;
    let mut data = if pipe {
        read(io::stdin().lock())?
    } else if editor {
        in_editor()?
    } else {
        from_terminal()?
    };
    let result = persist(path, parent, &data);
    data.fill(0);
    result
}

/// Stores a cookie export that arrived through the local Web UI. The caller's buffer is
/// cleared afterwards, whether or not the export was accepted.
#[cfg(feature = "web")]
pub fn save(path: &Path, mut data: Vec<u8>) -> Result<()> {
    let result = if data.is_empty() || data.len() as u64 > MAX_COOKIE {
        Err(Error::Invalid)
    } else {
        private_parent(path).and_then(|parent| persist(path, parent, &data))
    };
    data.fill(0);
    result
}

fn private_parent(path: &Path) -> Result<&Path> {
    let parent = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    private_dir(parent)?;
    Ok(parent)
}

/// When YouTube last turned the stored cookies down, if it has since they were saved.
pub fn rejected_at(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(rejection_marker(path)).ok()?;
    let time = text.trim();
    let stamp = (1..=40).contains(&time.len())
        && time
            .bytes()
            .all(|byte| byte.is_ascii_digit() || b"-:+.TZ".contains(&byte));
    stamp.then(|| time.to_owned())
}

pub fn configured(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|info| {
        info.is_file()
            && info.mode().trailing_zeros() >= 6
            && (1..=MAX_COOKIE).contains(&info.len())
    })
}

fn persist(path: &Path, parent: &Path, data: &[u8]) -> Result<()> {
    if !data.starts_with(b"# Netscape HTTP Cookie File") && !data.starts_with(b"# HTTP Cookie File")
    {
        return Err(Error::Invalid);
    }
    if data
        .iter()
        .any(|byte| matches!(byte, 0..=8 | 11..=12 | 14..=31 | 127))
    {
        return Err(Error::Invalid);
    }
    let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(|_| Error::Storage)?;
    temp.write_all(data)
        .and_then(|()| temp.as_file().sync_all())
        .map_err(|_| Error::Storage)?;
    temp.persist(path).map_err(|_| Error::Storage)?;
    File::open(parent)
        .and_then(|dir| dir.sync_all())
        .map_err(|_| Error::Storage)?;
    // New cookies have not been turned down yet.
    let _ = std::fs::remove_file(rejection_marker(path));
    Ok(())
}

fn read(data: impl Read) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    data.take(MAX_COOKIE + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Error::Invalid)?;
    if bytes.is_empty() || bytes.len() as u64 > MAX_COOKIE {
        Err(Error::Invalid)
    } else {
        Ok(bytes)
    }
}

fn from_terminal() -> Result<Vec<u8>> {
    let mut tty = OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/tty")
        .map_err(|_| Error::Invalid)?;
    writeln!(tty, "Paste the Netscape cookie export, then press Ctrl-D.")
        .map_err(|_| Error::Invalid)?;
    let mut old = std::mem::MaybeUninit::<libc::termios>::uninit();
    let fd = tty.as_raw_fd();
    // SAFETY: fd is the open tty above, and `old` is writable memory for one termios.
    if unsafe { libc::tcgetattr(fd, old.as_mut_ptr()) } != 0 {
        return Err(Error::Invalid);
    }
    // SAFETY: tcgetattr succeeded, so it filled in `old`.
    let old = unsafe { old.assume_init() };
    let mut hidden = old;
    hidden.c_lflag = (hidden.c_lflag | libc::ICANON) & !(libc::ECHO | libc::ECHONL | libc::ISIG);
    // SAFETY: fd is the open tty, and `hidden` is a complete termios it reads from.
    if unsafe { libc::tcsetattr(fd, libc::TCSAFLUSH, &raw const hidden) } != 0 {
        return Err(Error::Invalid);
    }
    let restore = Restore { fd, old };
    let result = read(&mut tty);
    drop(restore);
    let _ = writeln!(tty);
    result
}

struct Restore {
    fd: i32,
    old: libc::termios,
}
impl Drop for Restore {
    fn drop(&mut self) {
        // SAFETY: the terminal import keeps the tty open while this guard lives, and `old`
        // is the complete termios tcgetattr filled in.
        unsafe { libc::tcsetattr(self.fd, libc::TCSAFLUSH, &raw const self.old) };
    }
}

fn in_editor() -> Result<Vec<u8>> {
    let scratch = tempfile::tempdir().map_err(|_| Error::Storage)?;
    let private = tempfile::NamedTempFile::new_in(scratch.path()).map_err(|_| Error::Storage)?;
    let path = std::env::var_os("PATH").unwrap_or_default();
    let term = std::env::var_os("TERM").unwrap_or_else(|| "xterm".into());
    let status = Command::new("vim")
        .env_clear()
        .env("PATH", path)
        .env("TERM", term)
        .env("HOME", scratch.path())
        .env("XDG_DATA_HOME", scratch.path())
        .env("XDG_STATE_HOME", scratch.path())
        .env("XDG_CONFIG_HOME", scratch.path())
        .args([
            "-Nu",
            "NONE",
            "-i",
            "NONE",
            "-n",
            "-N",
            "--noplugin",
            "-X",
            "--",
        ])
        .arg(private.path())
        .status()
        .map_err(|_| Error::Tool)?;
    if !status.success() {
        return Err(Error::Invalid);
    }
    read(File::open(private.path()).map_err(|_| Error::Storage)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_parseable_cookie_without_group_access() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("youtube-cookies.txt");
        assert_eq!(persist(&path, dir.path(), b"bad"), Err(Error::Invalid));
        assert!(!path.exists());
        std::fs::write(rejection_marker(&path), "2026-12-09T19:00:00+00:00\n").unwrap();
        assert_eq!(
            rejected_at(&path).as_deref(),
            Some("2026-12-09T19:00:00+00:00")
        );
        persist(
            &path,
            dir.path(),
            b"# Netscape HTTP Cookie File\n.example.test\tTRUE\t/\tFALSE\t0\tname\tfixture\n",
        )
        .unwrap();
        assert!(configured(&path));
        assert_eq!(rejected_at(&path), None, "new cookies start out accepted");
        assert_eq!(path.metadata().unwrap().mode() & 0o777, 0o600);
    }

    #[cfg(feature = "web")]
    #[test]
    fn web_upload_checks_size_and_format_before_replacing_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("credentials/session");
        let valid =
            b"# Netscape HTTP Cookie File\n.example.test\tTRUE\t/\tFALSE\t0\tname\tfixture\n";
        let mut oversized = valid.to_vec();
        oversized.resize(usize::try_from(MAX_COOKIE).unwrap() + 1, b'x');
        for rejected in [Vec::new(), b"name=value".to_vec(), oversized] {
            assert_eq!(save(&path, rejected), Err(Error::Invalid));
            assert!(!path.exists());
        }
        save(&path, valid.to_vec()).unwrap();
        assert!(configured(&path));
        assert_eq!(path.metadata().unwrap().mode() & 0o777, 0o600);
    }
}
