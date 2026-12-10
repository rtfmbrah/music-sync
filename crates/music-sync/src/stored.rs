//! Settings the owner chose in the Web UI, kept in `settings.json` in the state directory. An
//! environment variable always wins over a stored value. Passwords and tokens live in their own
//! private files under `credentials/`, beside the cookies, and are never read back out to the
//! interface.

use std::{
    fs::{self, File},
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};

use music_sync_app::ports::{Error, Result};
use serde::{Deserialize, Serialize};

use crate::config::private_dir;

/// What the Web UI stored. `None` leaves the setting to the environment or its default.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Stored {
    pub navidrome_url: Option<String>,
    pub navidrome_library_prefix: Option<String>,
    pub navidrome_user: Option<String>,
    pub navidrome_publish: Option<bool>,
    /// The YouTube Music web API is always on now. A file from before still loads, and the
    /// next save leaves the value out.
    #[serde(rename = "youtube_music", skip_serializing)]
    pub(crate) retired_youtube_music: Option<bool>,
    pub lyrics: Option<bool>,
    pub deezer: Option<bool>,
    pub playlist_files: Option<bool>,
    pub pace_seconds: Option<u64>,
    pub hourly_budget: Option<u64>,
    pub cooldown_seconds: Option<u64>,
}

impl Stored {
    /// The stored settings, or none when the Web UI has not saved any yet.
    ///
    /// # Errors
    ///
    /// [`Error::Storage`] when the file cannot be read, [`Error::Invalid`] when it is not
    /// settings this version understands.
    pub fn load(state: &Path) -> Result<Self> {
        match fs::read(file(state)) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| Error::Invalid),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(Self::default()),
            Err(_) => Err(Error::Storage),
        }
    }

    /// Replaces the stored settings in one step, readable by the owner only.
    ///
    /// # Errors
    ///
    /// [`Error::Storage`] when the file cannot be written.
    pub fn save(&self, state: &Path) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(self).map_err(|_| Error::Storage)?;
        write_private(&file(state), &bytes)
    }
}

fn file(state: &Path) -> PathBuf {
    state.join("settings.json")
}

/// A password or token the Web UI stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Secret {
    NavidromePassword,
    NavidromeApiKey,
    JellyfinToken,
}

impl Secret {
    pub const NAVIDROME: [Self; 3] = [
        Self::NavidromePassword,
        Self::NavidromeApiKey,
        Self::JellyfinToken,
    ];

    pub fn path(self, state: &Path) -> PathBuf {
        state.join("credentials").join(match self {
            Self::NavidromePassword => "navidrome-password",
            Self::NavidromeApiKey => "navidrome-api-key",
            Self::JellyfinToken => "navidrome-jellyfin-token",
        })
    }

    pub fn stored(self, state: &Path) -> bool {
        self.path(state).is_file()
    }

    /// Keeps `value` in a file only the owner can read. The caller clears its copy.
    ///
    /// # Errors
    ///
    /// [`Error::Invalid`] for an empty value, one over 4096 bytes or one with control characters,
    /// [`Error::Storage`] when the file cannot be written.
    pub fn store(self, state: &Path, value: &str) -> Result<()> {
        if value.is_empty() || value.len() > 4096 || value.chars().any(char::is_control) {
            return Err(Error::Invalid);
        }
        write_private(&self.path(state), value.as_bytes())
    }

    /// # Errors
    ///
    /// [`Error::Storage`] when a stored file cannot be removed.
    pub fn remove(self, state: &Path) -> Result<()> {
        match fs::remove_file(self.path(state)) {
            Err(error) if error.kind() != ErrorKind::NotFound => Err(Error::Storage),
            _ => Ok(()),
        }
    }
}

/// Writes through a private temporary file and renames it into place, so a reader sees the old
/// or the new content and never part of it.
fn write_private(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path.parent().ok_or(Error::Storage)?;
    private_dir(parent)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(|_| Error::Storage)?;
    temp.write_all(bytes)
        .and_then(|()| temp.as_file().sync_all())
        .map_err(|_| Error::Storage)?;
    temp.persist(path).map_err(|_| Error::Storage)?;
    File::open(parent)
        .and_then(|dir| dir.sync_all())
        .map_err(|_| Error::Storage)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    #[test]
    fn keeps_settings_and_secrets_private() {
        let state = tempfile::tempdir().unwrap();
        assert_eq!(Stored::load(state.path()).unwrap(), Stored::default());
        let stored = Stored {
            lyrics: Some(false),
            pace_seconds: Some(12),
            ..Stored::default()
        };
        stored.save(state.path()).unwrap();
        assert_eq!(Stored::load(state.path()).unwrap(), stored);
        let mode = |path: PathBuf| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(file(state.path())), 0o600);

        Secret::NavidromePassword
            .store(state.path(), "fixture-password")
            .unwrap();
        assert!(Secret::NavidromePassword.stored(state.path()));
        assert_eq!(mode(Secret::NavidromePassword.path(state.path())), 0o600);
        assert_eq!(
            Secret::JellyfinToken.store(state.path(), "two\nlines"),
            Err(Error::Invalid)
        );
        Secret::NavidromePassword.remove(state.path()).unwrap();
        Secret::NavidromePassword.remove(state.path()).unwrap();
        assert!(!Secret::NavidromePassword.stored(state.path()));

        fs::write(
            file(state.path()),
            r#"{"youtube_music":false,"deezer":false}"#,
        )
        .unwrap();
        let older = Stored::load(state.path()).unwrap();
        assert_eq!(older.deezer, Some(false));
        older.save(state.path()).unwrap();
        assert!(
            !fs::read_to_string(file(state.path()))
                .unwrap()
                .contains("youtube_music")
        );

        fs::write(file(state.path()), r#"{"unknown":1}"#).unwrap();
        assert_eq!(Stored::load(state.path()), Err(Error::Invalid));
    }
}
