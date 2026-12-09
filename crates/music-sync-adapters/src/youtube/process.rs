//! Running the media tools: a clean environment, a deadline and bounded output.

use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use super::output::provider_error;
use super::{STDERR_LIMIT, STDOUT_LIMIT, YoutubeError};

pub(crate) fn media_command(program: &Path, scratch: &Path) -> Command {
    let mut command = Command::new(program);
    command
        .env_clear()
        .env("LANG", "C.UTF-8")
        .env("LC_ALL", "C.UTF-8")
        .env("HOME", scratch)
        .env("XDG_CACHE_HOME", scratch)
        .env("TMPDIR", scratch)
        .env("YTDLP_NO_PLUGINS", "1")
        .current_dir(scratch)
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(value) = std::env::var_os("PATH") {
        let paths = std::env::split_paths(&value).filter(|path| path.is_absolute());
        if let Ok(path) = std::env::join_paths(paths) {
            command.env("PATH", path);
        }
    }
    for name in ["SSL_CERT_FILE", "SSL_CERT_DIR", "NIX_SSL_CERT_FILE"] {
        if let Some(value) = std::env::var_os(name).filter(|value| Path::new(value).is_absolute()) {
            command.env(name, value);
        }
    }
    command
}

pub(crate) fn resolve_tool(program: PathBuf) -> PathBuf {
    if program.is_absolute() {
        return program;
    }
    if program.components().count() > 1 {
        return std::path::absolute(&program).unwrap_or(program);
    }
    if let Some(paths) = std::env::var_os("PATH") {
        for path in std::env::split_paths(&paths).filter(|path| path.is_absolute()) {
            let candidate = path.join(&program);
            if candidate
                .metadata()
                .is_ok_and(|data| data.is_file() && data.mode() & 0o111 != 0)
            {
                return candidate;
            }
        }
    }
    program
}

pub(crate) struct ProcessOutput {
    pub(crate) stdout: Vec<u8>,
    pub(super) stderr: Vec<u8>,
}

pub(crate) fn supervise(
    command: Command,
    timeout: Duration,
) -> Result<ProcessOutput, YoutubeError> {
    let (status, output) = run(command, timeout)?;
    if !status.success() {
        return Err(provider_error(&output.stderr));
    }
    Ok(output)
}

/// Runs a tool to completion and returns its exit status with the output, bounded in time.
pub(super) fn run(
    mut command: Command,
    timeout: Duration,
) -> Result<(ExitStatus, ProcessOutput), YoutubeError> {
    // A tool written moments ago can still be open in a process another thread is forking.
    let mut attempts = 0;
    let mut child = loop {
        match command.spawn() {
            Err(error) if error.kind() == io::ErrorKind::ExecutableFileBusy && attempts < 20 => {
                attempts += 1;
                thread::sleep(Duration::from_millis(10));
            }
            other => break other.map_err(|_| YoutubeError::ToolUnavailable)?,
        }
    };
    let result = collect_output(&mut child, timeout);
    if result.is_err() {
        // Every tool has its own process group. Kill its FFmpeg/Deno descendants too.
        if let Ok(group) = libc::pid_t::try_from(child.id()) {
            // SAFETY: kill takes no pointers; the group is the child's, which `wait` reaps next.
            unsafe {
                libc::kill(-group, libc::SIGKILL);
            }
        }
        let _ = child.wait();
    }
    result
}

fn collect_output(
    child: &mut Child,
    timeout: Duration,
) -> Result<(ExitStatus, ProcessOutput), YoutubeError> {
    let mut stdout = child.stdout.take().ok_or(YoutubeError::Temporary)?;
    let mut stderr = child.stderr.take().ok_or(YoutubeError::Temporary)?;
    nonblocking(&stdout)?;
    nonblocking(&stderr)?;
    let deadline = Instant::now() + timeout;
    let mut output = ProcessOutput {
        stdout: Vec::new(),
        stderr: Vec::new(),
    };
    let mut status = None;
    loop {
        if Instant::now() >= deadline {
            return Err(YoutubeError::Timeout);
        }
        let out_drained = drain(&mut stdout, &mut output.stdout, STDOUT_LIMIT, true)?;
        let err_drained = drain(&mut stderr, &mut output.stderr, STDERR_LIMIT, false)?;
        if status.is_none() {
            status = child.try_wait().map_err(|_| YoutubeError::Temporary)?;
        }
        if let Some(status) = status.filter(|_| out_drained && err_drained) {
            return Ok((status, output));
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn nonblocking(pipe: &impl AsRawFd) -> Result<(), YoutubeError> {
    let fd = pipe.as_raw_fd();
    // SAFETY: fcntl reads the flags of a child pipe this process owns and keeps open.
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags < 0 {
        return Err(YoutubeError::Temporary);
    }
    // SAFETY: the same open pipe; only O_NONBLOCK is added to its flags.
    if unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
        return Err(YoutubeError::Temporary);
    }
    Ok(())
}

fn drain(
    pipe: &mut impl Read,
    output: &mut Vec<u8>,
    limit: usize,
    reject_overflow: bool,
) -> Result<bool, YoutubeError> {
    let mut buffer = [0; 8192];
    for _ in 0..64 {
        match pipe.read(&mut buffer) {
            Ok(0) => return Ok(true),
            Ok(read) => {
                let available = limit - output.len();
                if read > available && reject_overflow {
                    return Err(YoutubeError::InvalidResponse);
                }
                output.extend_from_slice(&buffer[..read.min(available)]);
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(false),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return Err(YoutubeError::Temporary),
        }
    }
    Ok(false)
}
