//! FFmpeg and fpcalc work on downloaded files: tags, covers and fingerprints.

use std::ffi::OsStr;
use std::fs::{self, File};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

use super::output::json;
use super::process::{media_command, run, supervise};
use super::{
    LOOKUP_TIMEOUT, MEDIA_TIMEOUT, Track, Youtube, YoutubeError, regular_file, sync_directory,
};

impl Youtube {
    #[cfg(test)]
    pub(super) fn retag(&self, path: &Path, metadata: &Track) -> Result<(), YoutubeError> {
        let stage = path.parent().ok_or(YoutubeError::InvalidInput)?;
        self.retag_in(path, metadata, stage)
    }

    pub fn retag_in(
        &self,
        path: &Path,
        metadata: &Track,
        stage: &Path,
    ) -> Result<(), YoutubeError> {
        // Remuxing copies only the audio stream, so the cover is carried over explicitly.
        let cover = self.cover(path)?;
        self.rewrite(path, stage, Some(metadata), cover.as_deref(), &[])
    }

    /// Integrated loudness in LUFS and true peak in dBTP after EBU R128, from `FFmpeg`'s
    /// `ebur128` filter. `None` for a silent file.
    pub fn loudness(&self, path: &Path) -> Result<Option<(f64, f64)>, YoutubeError> {
        regular_file(path)?;
        let path = path.canonicalize().map_err(|_| YoutubeError::Temporary)?;
        let scratch = TempDir::new().map_err(|_| YoutubeError::Temporary)?;
        let mut command = media_command(&self.ffmpeg, scratch.path());
        command
            .args([
                "-nostdin",
                "-hide_banner",
                "-nostats",
                "-protocol_whitelist",
                "file,pipe",
                "-i",
            ])
            .arg(path)
            // Per-frame values go to the verbose level, so only the summary is printed.
            .args([
                "-map",
                "0:a:0",
                "-af",
                "ebur128=peak=true:framelog=verbose",
                "-f",
                "null",
                "-",
            ]);
        let output = supervise(command, MEDIA_TIMEOUT)?;
        parse_loudness(&String::from_utf8_lossy(&output.stderr))
    }

    /// Writes `ReplayGain` tags and keeps every other tag and the cover. Opus takes
    /// `R128_TRACK_GAIN` against -23 LUFS, as RFC 7845 asks; Vorbis, FLAC and MP3 take
    /// `REPLAYGAIN_TRACK_GAIN` against -18 LUFS and the peak. `false` for other formats:
    /// `FFmpeg` writes MP4 tags it does not know only as keys other players ignore.
    pub fn write_gain(
        &self,
        path: &Path,
        stage: &Path,
        integrated: f64,
        true_peak: f64,
    ) -> Result<bool, YoutubeError> {
        let tags = match audio_extension(path) {
            Some("opus") => {
                // Q7.8 fixed point, as the Opus header's output gain.
                let gain = ((-23.0 - integrated) * 256.0)
                    .round()
                    .clamp(-32768.0, 32767.0);
                vec![("R128_TRACK_GAIN", format!("{gain:.0}"))]
            }
            Some("ogg" | "flac" | "mp3") => vec![
                (
                    "REPLAYGAIN_TRACK_GAIN",
                    format!("{:+.2} dB", -18.0 - integrated),
                ),
                (
                    "REPLAYGAIN_TRACK_PEAK",
                    format!("{:.6}", 10_f64.powf(true_peak / 20.0)),
                ),
            ],
            _ => return Ok(false),
        };
        let cover = self.cover(path)?;
        self.rewrite(path, stage, None, cover.as_deref(), &tags)?;
        Ok(true)
    }

    /// Embeds `cover` and keeps every tag of the file.
    pub fn embed_cover(&self, path: &Path, cover: &[u8], stage: &Path) -> Result<(), YoutubeError> {
        self.rewrite(path, stage, None, Some(cover), &[])
    }

    /// The cover embedded in an audio file, if it has one.
    pub fn cover(&self, path: &Path) -> Result<Option<Vec<u8>>, YoutubeError> {
        regular_file(path)?;
        let scratch = TempDir::new().map_err(|_| YoutubeError::Temporary)?;
        let target = scratch.path().join("cover.img");
        let mut command = media_command(&self.ffmpeg, scratch.path());
        command
            .args([
                "-nostdin",
                "-hide_banner",
                "-loglevel",
                "error",
                "-n",
                "-protocol_whitelist",
                "file,pipe",
                "-i",
            ])
            .arg(path)
            .args([
                "-map",
                "0:v:0?",
                "-frames:v",
                "1",
                "-c",
                "copy",
                "-f",
                "image2",
                "-update",
                "1",
            ])
            .arg(&target);
        let (status, output) = run(command, LOOKUP_TIMEOUT)?;
        if !status.success() {
            // FFmpeg refuses to write an output without streams: the file has no cover.
            return if String::from_utf8_lossy(&output.stderr)
                .contains("does not contain any stream")
            {
                Ok(None)
            } else {
                Err(YoutubeError::Temporary)
            };
        }
        let bytes = fs::read(&target).map_err(|_| YoutubeError::Temporary)?;
        Ok((!bytes.is_empty()).then_some(bytes))
    }

    /// A `size`-pixel square JPEG of the cover embedded in `path`, written to `target`.
    /// `Ok(false)` means the file has no cover.
    pub fn cover_preview(
        &self,
        path: &Path,
        target: &Path,
        size: u32,
    ) -> Result<bool, YoutubeError> {
        regular_file(path)?;
        let scratch = target.parent().ok_or(YoutubeError::InvalidInput)?;
        let mut command = media_command(&self.ffmpeg, scratch);
        command
            .args([
                "-nostdin",
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-protocol_whitelist",
                "file,pipe",
                "-i",
            ])
            .arg(path)
            .args(["-map", "0:v:0?", "-frames:v", "1", "-vf"])
            .arg(format!(
                "scale={size}:{size}:force_original_aspect_ratio=increase,crop={size}:{size}"
            ))
            .args(["-q:v", "4", "-f", "image2", "-update", "1"])
            .arg(target);
        let (status, output) = run(command, LOOKUP_TIMEOUT)?;
        if status.success() {
            return Ok(true);
        }
        if String::from_utf8_lossy(&output.stderr).contains("does not contain any stream") {
            Ok(false)
        } else {
            Err(YoutubeError::Temporary)
        }
    }

    /// A square JPEG of at most 1200 pixels: the centre of `image`. That is the album art of
    /// a YouTube Music track, whose thumbnail shows the cover between black bars.
    pub fn square_cover(&self, image: &[u8]) -> Result<Vec<u8>, YoutubeError> {
        let extension = match image_mime(image) {
            Some("image/jpeg") => "jpg",
            Some("image/png") => "png",
            Some("image/webp") => "webp",
            _ => return Err(YoutubeError::InvalidInput),
        };
        let scratch = TempDir::new().map_err(|_| YoutubeError::Temporary)?;
        let source = scratch.path().join(format!("source.{extension}"));
        let target = scratch.path().join("cover.jpg");
        fs::write(&source, image).map_err(|_| YoutubeError::Temporary)?;
        let mut command = media_command(&self.ffmpeg, scratch.path());
        command
            .args([
                "-nostdin",
                "-hide_banner",
                "-loglevel",
                "error",
                "-n",
                "-protocol_whitelist",
                "file,pipe",
                "-i",
            ])
            .arg(&source)
            .args([
                "-vf",
                "crop='min(iw,ih)':'min(iw,ih)',scale='min(iw,1200)':'min(ih,1200)'",
                "-frames:v",
                "1",
                "-q:v",
                "2",
                "-f",
                "image2",
                "-update",
                "1",
            ])
            .arg(&target);
        supervise(command, LOOKUP_TIMEOUT)?;
        let bytes = fs::read(&target).map_err(|_| YoutubeError::Temporary)?;
        if image_mime(&bytes) != Some("image/jpeg") {
            return Err(YoutubeError::InvalidResponse);
        }
        Ok(bytes)
    }

    fn rewrite(
        &self,
        path: &Path,
        stage: &Path,
        metadata: Option<&Track>,
        cover: Option<&[u8]>,
        extra: &[(&str, String)],
    ) -> Result<(), YoutubeError> {
        let source_mode = regular_file(path)?.mode() & 0o777;
        let path = path.canonicalize().map_err(|_| YoutubeError::Temporary)?;
        let extension = audio_extension(&path).ok_or(YoutubeError::InvalidInput)?;
        let directory = path.parent().ok_or(YoutubeError::InvalidInput)?;
        let scratch = TempDir::new_in(stage).map_err(|_| YoutubeError::Temporary)?;
        let tagged = scratch.path().join(format!("tagged.{extension}"));
        self.remux(&path, &tagged, metadata, false, cover, extra)?;
        File::open(&tagged)
            .and_then(|file| {
                file.set_permissions(fs::Permissions::from_mode(source_mode))?;
                file.sync_all()
            })
            .map_err(|_| YoutubeError::Temporary)?;
        fs::rename(&tagged, &path).map_err(|_| YoutubeError::Temporary)?;
        sync_directory(directory)
    }

    pub fn fingerprint(&self, path: &Path) -> Result<Vec<u32>, YoutubeError> {
        regular_file(path)?;
        let path = path.canonicalize().map_err(|_| YoutubeError::Temporary)?;
        let scratch = TempDir::new().map_err(|_| YoutubeError::Temporary)?;
        let mut command = media_command(&self.fpcalc, scratch.path());
        command.args(["-raw", "-json", "-length", "120"]).arg(path);
        let output = supervise(command, LOOKUP_TIMEOUT)?;
        let response = json(&output.stdout)?;
        let values = response["fingerprint"]
            .as_array()
            .filter(|values| !values.is_empty() && values.len() < 65_536)
            .ok_or(YoutubeError::InvalidResponse)?;
        values
            .iter()
            .map(|value| {
                // fpcalc has emitted both signed and unsigned 32-bit words.
                value
                    .as_i64()
                    .filter(|word| (i64::from(i32::MIN)..=i64::from(u32::MAX)).contains(word))
                    .and_then(|word| {
                        u32::try_from(word)
                            .ok()
                            .or_else(|| i32::try_from(word).ok().map(i32::cast_unsigned))
                    })
                    .ok_or(YoutubeError::InvalidResponse)
            })
            .collect()
    }

    pub(crate) fn remux(
        &self,
        path: &Path,
        output: &Path,
        metadata: Option<&Track>,
        fresh: bool,
        cover: Option<&[u8]>,
        extra: &[(&str, String)],
    ) -> Result<(), YoutubeError> {
        let scratch = output.parent().ok_or(YoutubeError::InvalidInput)?;
        let mut command = media_command(&self.ffmpeg, scratch);
        command.args([
            "-nostdin",
            "-hide_banner",
            "-loglevel",
            "error",
            "-n",
            "-protocol_whitelist",
            "file,pipe",
            "-i",
        ]);
        command.arg(path);
        // Ogg files keep pictures in the METADATA_BLOCK_PICTURE comment, which FFmpeg reads
        // from a metadata file; the argument would exceed the kernel's length limit. MP4,
        // MP3 and FLAC take the picture as an attached video stream. WAV cannot hold one.
        let picture = match (cover, audio_extension(output)) {
            (Some(cover), Some("opus" | "ogg")) => {
                let file = scratch.join("cover.ffmeta");
                let comment = escape_ffmetadata(&base64(&picture_block(cover)?));
                fs::write(
                    &file,
                    format!(";FFMETADATA1\nMETADATA_BLOCK_PICTURE={comment}\n"),
                )
                .map_err(|_| YoutubeError::Temporary)?;
                command.args(["-f", "ffmetadata", "-i"]).arg(file);
                Some(false)
            }
            (Some(cover), Some("m4a" | "mp3" | "flac")) => {
                let file = scratch.join("cover.img");
                fs::write(&file, cover).map_err(|_| YoutubeError::Temporary)?;
                command.arg("-i").arg(file);
                Some(true)
            }
            _ => None,
        };
        command.args(["-map", "0:a:0", "-map_chapters", "-1", "-c:a", "copy"]);
        if picture == Some(true) {
            command.args([
                "-map",
                "1:0",
                "-c:v",
                "copy",
                "-disposition:v:0",
                "attached_pic",
            ]);
        }
        if picture == Some(false) {
            command.args(["-map_metadata:g", "1:g"]);
        } else if fresh {
            command.args(["-map_metadata", "-1"]);
        }
        if fresh {
            command.args(["-map_metadata:s:a:0", "-1"]);
        }
        if let Some(metadata) = metadata {
            write_tag_args(&mut command, output, metadata);
        }
        for (field, value) in extra {
            command
                .arg(tag_target(output))
                .arg(format!("{field}={value}"));
        }
        command.arg(output);
        supervise(command, MEDIA_TIMEOUT)?;
        regular_file(output)?;
        File::open(output)
            .and_then(|file| file.sync_all())
            .map_err(|_| YoutubeError::Temporary)
    }
}

/// Ogg keeps tags on the audio stream, other containers on the file.
fn tag_target(output: &Path) -> &'static str {
    match audio_extension(output) {
        Some("opus" | "ogg") => "-metadata:s:a:0",
        _ => "-metadata",
    }
}

/// Reads the summary `ebur128` prints last: `I:` under "Integrated loudness" and `Peak:`
/// under "True peak". At or below -70 LUFS, the filter's floor, the file is silent.
pub(super) fn parse_loudness(log: &str) -> Result<Option<(f64, f64)>, YoutubeError> {
    let summary = log
        .rfind("Integrated loudness:")
        .map(|start| &log[start..])
        .ok_or(YoutubeError::InvalidResponse)?;
    let value = |label: &str, unit: &str| {
        summary
            .lines()
            .find_map(|line| line.trim().strip_prefix(label))
            .and_then(|rest| rest.trim().strip_suffix(unit))
            .and_then(|number| number.trim().parse::<f64>().ok())
            .filter(|number| number.is_finite() && (-200.0..=30.0).contains(number))
    };
    let integrated = value("I:", "LUFS").ok_or(YoutubeError::InvalidResponse)?;
    if integrated <= -70.0 {
        return Ok(None);
    }
    let peak = value("Peak:", "dBFS").ok_or(YoutubeError::InvalidResponse)?;
    Ok(Some((integrated, peak)))
}

fn write_tag_args(command: &mut Command, output: &Path, metadata: &Track) {
    let target = tag_target(output);
    let numeric = [
        ("date", metadata.year.map(|year| year.to_string())),
        (
            "track",
            metadata.track_number.map(|number| number.to_string()),
        ),
        (
            "disc",
            metadata.disc_number.map(|number| number.to_string()),
        ),
    ];
    let strings = [
        ("title", Some(metadata.title.as_str())),
        ("artist", metadata.artist.as_deref()),
        ("album", metadata.album.as_deref()),
        ("album_artist", metadata.album_artist.as_deref()),
        ("genre", metadata.genre.as_deref()),
        ("lyrics", metadata.lyrics.as_deref()),
    ];
    for (field, value) in strings
        .into_iter()
        .chain(numeric.iter().map(|(key, value)| (*key, value.as_deref())))
    {
        if let Some(value) = value.filter(|value| !value.contains('\0')) {
            command.arg(target).arg(format!("{field}={value}"));
        }
    }
}

pub(super) fn audio_extension(path: &Path) -> Option<&str> {
    path.extension()
        .and_then(OsStr::to_str)
        .filter(|ext| matches!(*ext, "opus" | "m4a" | "mp3" | "flac" | "ogg" | "wav"))
}

pub(crate) fn image_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some("image/webp")
    } else {
        None
    }
}

/// Width and height from a JPEG frame header or a PNG IHDR chunk.
pub(super) fn image_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let be16 = |at: usize| {
        Some(u32::from(u16::from_be_bytes(
            bytes.get(at..at + 2)?.try_into().ok()?,
        )))
    };
    let be32 = |at: usize| Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
    match image_mime(bytes)? {
        "image/png" => Some((be32(16)?, be32(20)?)),
        "image/jpeg" => {
            let mut at = 2;
            loop {
                if *bytes.get(at)? != 0xff {
                    return None;
                }
                let marker = *bytes.get(at + 1)?;
                if (0xc0..=0xcf).contains(&marker) && !matches!(marker, 0xc4 | 0xc8 | 0xcc) {
                    return Some((be16(at + 7)?, be16(at + 5)?));
                }
                at += 2 + be16(at + 2)? as usize;
            }
        }
        _ => None,
    }
}

/// A FLAC picture block for the front cover, as Ogg comments carry it.
fn picture_block(image: &[u8]) -> Result<Vec<u8>, YoutubeError> {
    let mime = image_mime(image).ok_or(YoutubeError::InvalidInput)?;
    let (width, height) = image_size(image).unwrap_or((0, 0));
    let length = u32::try_from(image.len()).map_err(|_| YoutubeError::InvalidInput)?;
    let mut block = Vec::with_capacity(image.len() + 64);
    let mime_length = u32::try_from(mime.len()).map_err(|_| YoutubeError::InvalidInput)?;
    for value in [3, mime_length] {
        block.extend_from_slice(&value.to_be_bytes());
    }
    block.extend_from_slice(mime.as_bytes());
    for value in [0, width, height, 24, 0, length] {
        block.extend_from_slice(&value.to_be_bytes());
    }
    block.extend_from_slice(image);
    Ok(block)
}

pub(super) fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let value = chunk.iter().enumerate().fold(0u32, |value, (index, byte)| {
            value | u32::from(*byte) << (16 - 8 * index)
        });
        for index in 0..4 {
            text.push(if index <= chunk.len() {
                ALPHABET[(value >> (18 - 6 * index) & 63) as usize] as char
            } else {
                '='
            });
        }
    }
    text
}

pub(super) fn escape_ffmetadata(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len() + 8);
    for character in value.chars() {
        if matches!(character, '=' | ';' | '#' | '\\' | '\n') {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    escaped
}
