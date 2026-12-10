use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
    path::Path,
    time::Duration,
};

use md5::{Digest, Md5};
use music_sync_app::{
    model::{RemotePlaylist, RemoteSong},
    ports::{Error, PlaylistTarget, Result},
};
use reqwest::{
    Url,
    blocking::{Client, Response},
    redirect::Policy,
};
use serde_json::Value;
use uuid::Uuid;

use crate::local::image_type;

pub enum Credentials {
    Key(String),
    Password { user: String, password: String },
}

pub struct Navidrome {
    client: Client,
    url: Url,
    library_prefix: String,
    credentials: Credentials,
    jellyfin_token: Option<String>,
}

/// A Navidrome address the client accepts: https, or plain http on this machine, without
/// credentials, query or fragment.
///
/// # Errors
///
/// [`Error::Invalid`] for any other address.
pub fn server_url(url: &str) -> Result<Url> {
    let url = Url::parse(url).map_err(|_| Error::Invalid)?;
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || !(url.scheme() == "https"
            || (url.scheme() == "http"
                && matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))))
    {
        return Err(Error::Invalid);
    }
    Ok(url)
}

impl Navidrome {
    pub fn new(
        url: &str,
        library_prefix: &str,
        credentials: Credentials,
        jellyfin_token: Option<String>,
    ) -> Result<Self> {
        let url = server_url(url)?;
        let client = Client::builder()
            .no_proxy()
            .redirect(Policy::none())
            .timeout(Duration::from_secs(20))
            .build()
            .map_err(|_| Error::Tool)?;
        Ok(Self {
            client,
            url,
            library_prefix: library_prefix.trim_end_matches('/').into(),
            credentials,
            jellyfin_token,
        })
    }

    pub fn ping(&self) -> Result<Option<String>> {
        Ok(self
            .call("ping", &[])?
            .get("serverVersion")
            .and_then(Value::as_str)
            .map(str::to_owned))
    }

    fn endpoint(&self, segments: &[&str]) -> Result<Url> {
        let mut endpoint = self.url.clone();
        endpoint
            .path_segments_mut()
            .map_err(|()| Error::Invalid)?
            .pop_if_empty()
            .extend(segments);
        Ok(endpoint)
    }

    fn call(&self, method: &str, params: &[(&str, String)]) -> Result<Value> {
        let mut form = vec![
            ("v", "1.16.1".to_owned()),
            ("c", "music-sync".to_owned()),
            ("f", "json".to_owned()),
        ];
        match &self.credentials {
            Credentials::Key(key) => form.push(("apiKey", key.clone())),
            Credentials::Password { user, password } => {
                let salt = Uuid::new_v4().simple().to_string();
                let mut hash = Md5::new();
                hash.update(password);
                hash.update(&salt);
                form.extend([
                    ("u", user.clone()),
                    ("s", salt),
                    ("t", format!("{:x}", hash.finalize())),
                ]);
            }
        }
        form.extend_from_slice(params);
        let response = self
            .client
            .post(self.endpoint(&["rest", &format!("{method}.view")])?)
            .form(&form)
            .send()
            .map_err(network)?;
        let value = response_json(response)?;
        let envelope = value.get("subsonic-response").ok_or(Error::Tool)?;
        match envelope.get("status").and_then(Value::as_str) {
            Some("ok") => Ok(envelope.clone()),
            Some("failed") => Err(match envelope["error"]["code"].as_i64() {
                Some(40 | 41 | 42 | 43 | 44 | 50) => Error::Authentication,
                Some(70) => Error::NotFound,
                _ => Error::Temporary,
            }),
            _ => Err(Error::Tool),
        }
    }

    fn custom_cover(&self, id: &str) -> Option<bool> {
        let token = self.jellyfin_token.as_ref()?;
        let guid = jellyfin_guid(id)?;
        let endpoint = self
            .endpoint(&["jellyfin", "Items", &guid, "Images", "Primary"])
            .ok()?;
        let response = self
            .client
            .head(endpoint)
            .header("X-Emby-Token", token)
            .send()
            .ok()?;
        if !response.status().is_success()
            || !response
                .headers()
                .get("content-type")?
                .to_str()
                .ok()?
                .starts_with("image/")
        {
            return None;
        }
        let policy = response.headers().get("cache-control")?.to_str().ok()?;
        Some(
            !policy
                .split(',')
                .any(|directive| directive.trim().eq_ignore_ascii_case("no-store")),
        )
    }
}

impl PlaylistTarget for Navidrome {
    fn get(&self, playlist: &str) -> Result<RemotePlaylist> {
        let response = self.call("getPlaylist", &[("id", playlist.into())])?;
        parse_playlist(&response, playlist, self.custom_cover(playlist))
    }

    fn find_created(&self, marker: &str) -> Result<Option<String>> {
        let value = self.call("getPlaylists", &[])?;
        let mut matches = value["playlists"]["playlist"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|item| {
                item["comment"].as_str() == Some(marker) || item["name"].as_str() == Some(marker)
            });
        let first = matches
            .next()
            .map(|item| item["id"].as_str().ok_or(Error::Tool).map(str::to_owned))
            .transpose()?;
        if matches.next().is_some() {
            return Err(Error::NavidromeConflict);
        }
        Ok(first)
    }

    fn create(&self, name: &str, marker: &str) -> Result<String> {
        let response = self.call("createPlaylist", &[("name", marker.to_owned())])?;
        let id = response["playlist"]["id"]
            .as_str()
            .ok_or(Error::Tool)?
            .to_owned();
        self.call(
            "updatePlaylist",
            &[
                ("playlistId", id.clone()),
                ("name", name.to_owned()),
                ("comment", marker.to_owned()),
            ],
        )?;
        Ok(id)
    }

    fn resolve(&self, paths: &[String]) -> Result<BTreeMap<String, String>> {
        let expected = paths
            .iter()
            .map(|path| {
                let navidrome_path = if self.library_prefix.is_empty() {
                    path.clone()
                } else {
                    format!("{}/{path}", self.library_prefix)
                };
                (navidrome_path, path.clone())
            })
            .collect::<BTreeMap<_, _>>();
        if expected.is_empty() {
            return Ok(BTreeMap::new());
        }
        let mut result = BTreeMap::new();
        let mut song_ids = BTreeSet::new();
        for offset in (0..100_000).step_by(500) {
            let envelope = self.call(
                "search3",
                &[
                    ("query", String::new()),
                    ("albumCount", "0".into()),
                    ("artistCount", "0".into()),
                    ("songCount", "500".into()),
                    ("songOffset", offset.to_string()),
                ],
            )?;
            let rows = envelope["searchResult3"]["song"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default();
            for entry in rows {
                let Some(path) = entry["path"].as_str().and_then(|path| expected.get(path)) else {
                    continue;
                };
                let id = entry["id"].as_str().ok_or(Error::Tool)?.to_owned();
                if result.get(path) == Some(&id) {
                    continue;
                }
                if !song_ids.insert(id.clone()) || result.insert(path.clone(), id).is_some() {
                    return Err(Error::NavidromeConflict);
                }
            }
            if rows.len() < 500 {
                return if expected.len() == result.len() {
                    Ok(result)
                } else {
                    Err(Error::WaitingForIndex)
                };
            }
        }
        Err(Error::WaitingForIndex)
    }

    fn replace(&self, playlist: &str, previously_read: &[String], songs: &[String]) -> Result<()> {
        let get = || {
            self.call("getPlaylist", &[("id", playlist.into())])
                .and_then(|body| parse_playlist(&body, playlist, None))
        };
        if !get()?
            .songs
            .iter()
            .map(|s| &s.id)
            .eq(previously_read.iter())
        {
            return Err(Error::NavidromeChanged);
        }
        if songs.is_empty() {
            let mut params = vec![("playlistId", playlist.to_owned())];
            params.extend(
                (0..previously_read.len()).map(|index| ("songIndexToRemove", index.to_string())),
            );
            self.call("updatePlaylist", &params)?;
        } else {
            let mut params = vec![("playlistId", playlist.to_owned())];
            params.extend(songs.iter().map(|song| ("songId", song.clone())));
            self.call("createPlaylist", &params)?;
        }
        if !get()?.songs.iter().map(|s| &s.id).eq(songs.iter()) {
            return Err(Error::NavidromeConflict);
        }
        Ok(())
    }

    fn upload_cover(&self, playlist: &str, bytes: Vec<u8>) -> Result<()> {
        let token = self.jellyfin_token.as_ref().ok_or(Error::Invalid)?;
        let kind = image_type(&bytes).ok_or(Error::Invalid)?;
        if self.custom_cover(playlist) != Some(false) {
            return Err(Error::NavidromeConflict);
        }
        let guid = jellyfin_guid(playlist).ok_or(Error::Invalid)?;
        let endpoint = self.endpoint(&["jellyfin", "Items", &guid, "Images", "Primary"])?;
        let response = self
            .client
            .post(endpoint)
            .header("X-Emby-Token", token)
            .header("Content-Type", kind)
            .body(bytes)
            .send()
            .map_err(network)?;
        check_status(&response)
    }
}

fn jellyfin_guid(id: &str) -> Option<String> {
    let alphabet = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
    if id.len() != 22 {
        return None;
    }
    let number = id.bytes().try_fold(0_u128, |value, byte| {
        let digit = alphabet.iter().position(|candidate| *candidate == byte)? as u128;
        value.checked_mul(62)?.checked_add(digit)
    })?;
    Some(format!("{number:032x}"))
}

fn parse_playlist(
    response: &Value,
    id: &str,
    has_custom_cover: Option<bool>,
) -> Result<RemotePlaylist> {
    let playlist = response.get("playlist").ok_or(Error::Tool)?;
    if playlist["id"].as_str() != Some(id) || playlist["readonly"].as_bool() == Some(true) {
        return Err(Error::NavidromeConflict);
    }
    let entries = match playlist.get("entry") {
        Some(Value::Array(entries)) => entries.as_slice(),
        None | Some(Value::Null) if playlist["songCount"].as_u64() == Some(0) => &[],
        _ => return Err(Error::Tool),
    };
    let songs = entries
        .iter()
        .map(|item| {
            Ok(RemoteSong {
                id: item["id"].as_str().ok_or(Error::Tool)?.to_owned(),
                title: item["title"]
                    .as_str()
                    .unwrap_or("Untitled track")
                    .to_owned(),
            })
        })
        .collect::<Result<Vec<_>>>()?;
    if playlist["songCount"]
        .as_u64()
        .is_some_and(|count| count != songs.len() as u64)
    {
        return Err(Error::Tool);
    }
    Ok(RemotePlaylist {
        id: id.into(),
        songs,
        has_custom_cover,
    })
}

fn check_status(response: &Response) -> Result<()> {
    match response.status().as_u16() {
        200..=299 => Ok(()),
        401 | 403 => Err(Error::Authentication),
        404 => Err(Error::NotFound),
        _ => Err(Error::Temporary),
    }
}

fn response_json(response: Response) -> Result<Value> {
    check_status(&response)?;
    let mut bytes = Vec::new();
    response
        .take(12 * 1024 * 1024)
        .read_to_end(&mut bytes)
        .map_err(|_| Error::Temporary)?;
    serde_json::from_slice(&bytes).map_err(|_| Error::Tool)
}

#[expect(clippy::needless_pass_by_value, reason = "it is passed to map_err")]
fn network(error: reqwest::Error) -> Error {
    if error.is_timeout() {
        Error::Timeout
    } else {
        Error::Temporary
    }
}

pub fn read_credential(path: &Path) -> Result<String> {
    use std::{
        fs::OpenOptions,
        os::unix::fs::{MetadataExt, OpenOptionsExt},
    };
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(|_| Error::Authentication)?;
    let metadata = file.metadata().map_err(|_| Error::Authentication)?;
    if !metadata.is_file() || metadata.mode() & 0o077 != 0 || metadata.len() > 4096 {
        return Err(Error::Authentication);
    }
    let mut secret = String::new();
    file.take(4097)
        .read_to_string(&mut secret)
        .map_err(|_| Error::Authentication)?;
    let secret = secret.trim_end_matches(['\n', '\r']);
    if secret.is_empty() || secret.len() > 4096 || secret.chars().any(char::is_control) {
        return Err(Error::Authentication);
    }
    Ok(secret.to_owned())
}
