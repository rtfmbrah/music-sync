//! The sync log: progress and warnings on stderr and in a file.

use std::{
    fs,
    io::{IsTerminal, Write},
    path::PathBuf,
};

use music_sync_app::{model::Job, ports::Events};

pub struct TextLog {
    path: PathBuf,
    /// The last line written, so a progress report that changes nothing is not repeated.
    last: std::sync::Mutex<String>,
}

impl TextLog {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            last: std::sync::Mutex::default(),
        }
    }
}

impl Events for TextLog {
    fn note(&self, text: &str) {
        self.write("WARN", &format!("music-sync: {text}"));
    }

    fn progress(&self, job: &Job) {
        let level = if job.status == "partial" {
            "WARN"
        } else {
            "INFO"
        };
        self.write(
            level,
            &format!(
                "music-sync [{}] [{}/{}] {}",
                job.id, job.current, job.total, job.message
            ),
        );
    }
}

impl TextLog {
    /// Writes a line to stderr and the log file, unless it repeats the last line.
    fn write(&self, level: &str, body: &str) {
        if let Ok(mut last) = self.last.lock() {
            if *last == body {
                return;
            }
            body.clone_into(&mut last);
        }
        let time = chrono::Local::now().format("%Y-%m-%d %H:%M:%S%:z");
        if std::io::stderr().is_terminal() && std::env::var_os("NO_COLOR").is_none() {
            let color = if level == "WARN" { "33" } else { "32" };
            eprintln!("{time} \x1b[{color}m{level:<4}\x1b[0m {body}");
        } else {
            eprintln!("{time} {level:<4} {body}");
        }
        if self
            .write_line(&format!("{time} {level:<4} {body}"))
            .is_err()
        {
            eprintln!("{time} WARN music-sync: unable to write the local log file");
        }
    }

    fn write_line(&self, line: &str) -> std::io::Result<()> {
        use std::os::unix::fs::OpenOptionsExt;
        if fs::metadata(&self.path).is_ok_and(|metadata| metadata.len() > 5 * 1024 * 1024) {
            for index in (1..=2).rev() {
                let archived = self.path.with_extension(format!("log.{index}"));
                if archived.exists() {
                    fs::rename(
                        archived,
                        self.path.with_extension(format!("log.{}", index + 1)),
                    )?;
                }
            }
            fs::rename(&self.path, self.path.with_extension("log.1"))?;
        }
        let mut log = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .custom_flags(libc::O_NOFOLLOW)
            .mode(0o600)
            .open(&self.path)?;
        writeln!(log, "{line}")
    }
}
