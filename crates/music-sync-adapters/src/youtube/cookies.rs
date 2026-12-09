//! The private copy of the cookie file each yt-dlp run gets, and the cookies YouTube rotates.

use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use tempfile::NamedTempFile;

use super::{COOKIE_LIMIT, YoutubeError, sync_directory};

pub(super) struct CookieCopy {
    pub(super) file: NamedTempFile,
    original: Vec<u8>,
}

fn read_private_cookie(path: &Path) -> Result<Vec<u8>, YoutubeError> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(|_| YoutubeError::CookieFile)?;
    let stat = file.metadata().map_err(|_| YoutubeError::CookieFile)?;
    if !stat.is_file() || stat.mode() & 0o077 != 0 || stat.len() > COOKIE_LIMIT {
        return Err(YoutubeError::CookieFile);
    }
    let mut content = Vec::new();
    file.take(COOKIE_LIMIT + 1)
        .read_to_end(&mut content)
        .map_err(|_| YoutubeError::CookieFile)?;
    if content.is_empty() || content.len() as u64 > COOKIE_LIMIT {
        return Err(YoutubeError::CookieFile);
    }
    Ok(content)
}

pub(super) fn copy_cookie(path: &Path, scratch: &Path) -> Result<CookieCopy, YoutubeError> {
    let original = read_private_cookie(path)?;
    let mut file = NamedTempFile::new_in(scratch).map_err(|_| YoutubeError::Temporary)?;
    file.write_all(&original)
        .and_then(|()| file.flush())
        .map_err(|_| YoutubeError::Temporary)?;
    Ok(CookieCopy { file, original })
}

/// Names of the cookies in a Netscape cookie file, by domain. Values are never retained.
fn cookie_names(content: &[u8]) -> Option<BTreeSet<(String, String)>> {
    let text = std::str::from_utf8(content).ok()?;
    if !text.starts_with("# Netscape HTTP Cookie File") && !text.starts_with("# HTTP Cookie File") {
        return None;
    }
    Some(
        text.lines()
            .filter_map(|line| {
                let line = line.strip_prefix("#HttpOnly_").unwrap_or(line);
                if line.starts_with('#') {
                    return None;
                }
                let fields: Vec<_> = line.split('\t').collect();
                (fields.len() == 7).then(|| (fields[0].to_owned(), fields[5].to_owned()))
            })
            .collect(),
    )
}

/// yt-dlp saves the cookies YouTube rotated during a run into its private copy. Keep them by
/// replacing the configured file, but only after a successful run without a stale-cookie warning,
/// when the file is unchanged since it was copied, and when no previously stored cookie is lost.
/// Where the time YouTube last turned the signed-in cookies down is kept. yt-dlp then warns
/// and goes on without signing in, so nothing fails until YouTube asks for a sign-in.
pub fn rejection_marker(cookie_file: &Path) -> PathBuf {
    cookie_file.with_extension("rejected")
}

fn cookies_rejected(stderr: &[u8]) -> bool {
    String::from_utf8_lossy(stderr)
        .to_ascii_lowercase()
        .contains("cookies are no longer valid")
}

/// Records a rejection, or clears it once a call with the cookies succeeds without one.
pub(super) fn note_sign_in(cookie_file: &Path, stderr: &[u8], succeeded: bool) {
    let marker = rejection_marker(cookie_file);
    if cookies_rejected(stderr) {
        if !marker.exists() {
            let _ = fs::write(&marker, chrono::Utc::now().to_rfc3339());
        }
    } else if succeeded && marker.exists() {
        let _ = fs::remove_file(&marker);
    }
}

pub(super) fn persist_rotated_cookies(
    original: &Path,
    copy: &CookieCopy,
    stderr: &[u8],
) -> Result<bool, YoutubeError> {
    if cookies_rejected(stderr) {
        return Ok(false);
    }
    let updated = read_private_cookie(copy.file.path())?;
    if updated == copy.original {
        return Ok(false);
    }
    let (Some(before), Some(after)) = (cookie_names(&copy.original), cookie_names(&updated)) else {
        return Ok(false);
    };
    if before.is_empty() || !before.is_subset(&after) {
        return Ok(false);
    }
    if read_private_cookie(original)? != copy.original {
        return Ok(false);
    }
    let directory = original.parent().ok_or(YoutubeError::CookieFile)?;
    // The temporary name matches the repository's ignored cookie-file pattern.
    let mut replacement = tempfile::Builder::new()
        .prefix(".music-sync-cookies-")
        .suffix(".txt")
        .permissions(fs::Permissions::from_mode(0o600))
        .tempfile_in(directory)
        .map_err(|_| YoutubeError::CookieFile)?;
    replacement
        .write_all(&updated)
        .and_then(|()| replacement.as_file().sync_all())
        .map_err(|_| YoutubeError::CookieFile)?;
    replacement
        .persist(original)
        .map_err(|_| YoutubeError::CookieFile)?;
    sync_directory(directory)?;
    Ok(true)
}
