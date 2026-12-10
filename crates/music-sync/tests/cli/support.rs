//! A sandbox with its own state, library and configuration for each CLI run.

use std::{
    path::PathBuf,
    process::{Command, Output},
};

pub(crate) const PLAYLIST: &str = "PLtestfixture";

pub(crate) const TRACK: &str = "abcdefghi01";

pub(crate) struct Sandbox {
    pub(super) dir: tempfile::TempDir,
}

impl Sandbox {
    pub(crate) fn new() -> Self {
        Self {
            dir: tempfile::tempdir().expect("temporary directory"),
        }
    }

    pub(crate) fn command(&self, arguments: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_music-sync"));
        command
            .env_clear()
            .env("MUSIC_SYNC_STATE_DIR", self.dir.path().join("state"))
            .env("MUSIC_SYNC_YOUTUBE_COOKIES_FILE", self.cookie_file())
            // Lyrics and cover lookups are on by default; tests stay offline.
            .env("MUSIC_SYNC_LRCLIB", "0")
            .env("MUSIC_SYNC_DEEZER", "0")
            .env("MUSIC_SYNC_YTMUSIC_API", "0")
            .current_dir(self.dir.path())
            .args(arguments);
        command
    }

    pub(crate) fn run(&self, arguments: &[&str]) -> Output {
        self.command(arguments)
            .output()
            .expect("execute music-sync")
    }

    pub(crate) fn ok(&self, arguments: &[&str]) -> String {
        success(self.run(arguments))
    }

    pub(crate) fn cookie_file(&self) -> PathBuf {
        self.dir.path().join("credentials/youtube-cookies.txt")
    }
}

pub(crate) fn success(output: Output) -> String {
    assert!(
        output.status.success(),
        "unexpected exit status {}: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("UTF-8 command output")
}
