//! YouTube Music's web API: the `InnerTube` API that `music.youtube.com` itself calls. It lists
//! playlists and describes videos without starting yt-dlp, so these reads spend none of the
//! downloader's budget. Request shapes and response paths follow ytmusicapi (MIT), read at
//! commit 28e00dd of 2026-11-25. Requests go out as a guest: no cookie or account header is
//! sent, so a private playlist fails here and yt-dlp reads it instead.

use std::{
    io::Read,
    sync::{Mutex, PoisonError},
    thread,
    time::Duration,
};

use reqwest::{StatusCode, blocking::Client, redirect::Policy};
use serde_json::{Value, json};

use super::output::{image_url, is_variant, valid_id};
use super::{Playlist, PlaylistEntry, Track, YoutubeError};

const ORIGIN: &str = "https://music.youtube.com";
/// The web client asks with a browser's user agent; ytmusicapi does the same.
const USER_AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64; rv:140.0) Gecko/20100101 Firefox/140.0";
const RESPONSE_LIMIT: u64 = 8 * 1024 * 1024;
/// A page lists 100 entries, so this allows playlists of 20,000.
const PAGE_LIMIT: usize = 200;
const PAGE_GAP: Duration = Duration::from_millis(500);
const TEXT_LIMIT: usize = 512;
const PLAY_BUTTON: [&str; 4] = [
    "musicItemThumbnailOverlayRenderer",
    "content",
    "musicPlayButtonRenderer",
    "playNavigationEndpoint",
];

pub struct YoutubeMusic {
    client: Client,
    origin: String,
    /// The visitor ID the start page hands out, asked for once; empty when there was none.
    visitor: Mutex<Option<String>>,
}

impl YoutubeMusic {
    pub fn new() -> Result<Self, YoutubeError> {
        Self::at(ORIGIN, Duration::from_secs(20))
    }

    /// A client for another origin, such as a local stub in tests.
    pub(crate) fn at(origin: &str, timeout: Duration) -> Result<Self, YoutubeError> {
        let client = Client::builder()
            .no_proxy()
            .redirect(Policy::none())
            .connect_timeout(Duration::from_secs(6))
            .timeout(timeout)
            .user_agent(USER_AGENT)
            .build()
            .map_err(|_| YoutubeError::ToolUnavailable)?;
        Ok(Self {
            client,
            origin: origin.trim_end_matches('/').to_owned(),
            visitor: Mutex::new(None),
        })
    }

    /// Lists a playlist. It succeeds only when every entry has a video ID and the count
    /// matches the one in the playlist's header; anything else is `Partial`.
    pub fn playlist(&self, id: &str) -> Result<Playlist, YoutubeError> {
        if !valid_id(id, 2, 128) {
            return Err(YoutubeError::InvalidInput);
        }
        let first = self.post(
            Caller::Web,
            "browse",
            json!({ "browseId": format!("VL{id}") }),
        )?;
        let header = header(&first).ok_or(YoutubeError::InvalidResponse)?;
        let listing = &first["contents"]["twoColumnBrowseResultsRenderer"]["secondaryContents"]["sectionListRenderer"]
            ["contents"][0]["musicPlaylistShelfRenderer"];
        if !listing.is_object() {
            return Err(YoutubeError::InvalidResponse);
        }
        let mut items = listing["contents"].as_array().cloned().unwrap_or_default();
        let mut entries = Vec::new();
        for page in 1.. {
            for item in &items {
                if let Some(entry) = entry(item, entries.len() + 1) {
                    entries.push(entry);
                }
            }
            let Some(token) = continuation(&items) else {
                break;
            };
            if page >= PAGE_LIMIT {
                return Err(YoutubeError::Partial);
            }
            thread::sleep(PAGE_GAP);
            let next = self.post(Caller::Web, "browse", json!({ "continuation": token }))?;
            items = next["onResponseReceivedActions"][0]["appendContinuationItemsAction"]
                ["continuationItems"]
                .as_array()
                .cloned()
                .ok_or(YoutubeError::Partial)?;
        }
        let total = count(header);
        if total != Some(entries.len()) || entries.iter().any(|entry| entry.video_id.is_none()) {
            return Err(YoutubeError::Partial);
        }
        Ok(Playlist {
            id: id.into(),
            title: runs(&header["title"]).unwrap_or_else(|| id.into()),
            thumbnail: header["thumbnail"]["musicThumbnailRenderer"]["thumbnail"]["thumbnails"]
                .as_array()
                .and_then(|images| {
                    images
                        .iter()
                        .rev()
                        .find_map(|image| image_url(&image["url"]))
                }),
            entries,
            total,
            complete: true,
            hidden_unavailable: 0,
        })
    }

    /// Describes a video from the queue that playing it starts. YouTube Music fills in the
    /// artists, the album and its year there for songs.
    pub fn track(&self, id: &str) -> Result<Track, YoutubeError> {
        if !valid_id(id, 11, 11) {
            return Err(YoutubeError::InvalidInput);
        }
        let response = self.post(Caller::Web, "next", watch_body(id))?;
        let queue = response["contents"]["singleColumnMusicWatchNextResultsRenderer"]
            ["tabbedRenderer"]["watchNextTabbedResultsRenderer"]["tabs"][0]["tabRenderer"]
            ["content"]["musicQueueRenderer"]["content"]["playlistPanelRenderer"]["contents"]
            .as_array()
            .ok_or(YoutubeError::InvalidResponse)?;
        let video = queue
            .iter()
            .flat_map(queue_videos)
            .find(|video| video["videoId"].as_str() == Some(id))
            .ok_or(YoutubeError::InvalidResponse)?;
        if video.get("unplayableText").is_some() {
            return Err(YoutubeError::Unavailable);
        }
        watch_track(id, video)
    }

    /// The lyrics YouTube Music shows for a video: timed lines as LRC where the app has them,
    /// plain text otherwise. `None` when the song has no lyrics tab. Two requests: the watch
    /// page names the lyrics page, and the Android app's client asks for it, as only that
    /// client gets timed lines.
    pub fn lyrics(&self, id: &str) -> Result<Option<String>, YoutubeError> {
        if !valid_id(id, 11, 11) {
            return Err(YoutubeError::InvalidInput);
        }
        let response = self.post(Caller::Web, "next", watch_body(id))?;
        let tabs = response["contents"]["singleColumnMusicWatchNextResultsRenderer"]
            ["tabbedRenderer"]["watchNextTabbedResultsRenderer"]["tabs"]
            .as_array()
            .ok_or(YoutubeError::InvalidResponse)?;
        let Some(browse_id) = tabs.iter().find_map(lyrics_page) else {
            return Ok(None);
        };
        thread::sleep(PAGE_GAP);
        match self.post(Caller::Android, "browse", json!({ "browseId": browse_id })) {
            Ok(page) => Ok(page_lyrics(&page)),
            Err(YoutubeError::Unavailable) => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn post(&self, caller: Caller, endpoint: &str, mut body: Value) -> Result<Value, YoutubeError> {
        let (name, version) = match caller {
            Caller::Web => ("WEB_REMIX", client_version()),
            Caller::Android => ("ANDROID_MUSIC", ANDROID_VERSION.to_owned()),
        };
        body["context"] = json!({
            "client": { "clientName": name, "clientVersion": version, "hl": "en" },
            "user": {},
        });
        let mut request = self
            .client
            .post(format!("{}/youtubei/v1/{endpoint}?alt=json", self.origin))
            .header("Origin", ORIGIN)
            .json(&body);
        if let Some(visitor) = self.visitor() {
            request = request.header("X-Goog-Visitor-Id", visitor);
        }
        let response = request.send().map_err(|error| transport(&error))?;
        match response.status() {
            status if status.is_success() => {}
            StatusCode::TOO_MANY_REQUESTS => return Err(YoutubeError::Throttled),
            StatusCode::BAD_REQUEST | StatusCode::NOT_FOUND => {
                return Err(YoutubeError::Unavailable);
            }
            _ => return Err(YoutubeError::Temporary),
        }
        let mut bytes = Vec::new();
        response
            .take(RESPONSE_LIMIT + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| YoutubeError::Temporary)?;
        if bytes.len() as u64 > RESPONSE_LIMIT {
            return Err(YoutubeError::InvalidResponse);
        }
        serde_json::from_slice(&bytes).map_err(|_| YoutubeError::InvalidResponse)
    }

    /// Asks the start page for a visitor ID once, as the web client does. Without one the
    /// API still answers, so a failure only means requests go without it.
    fn visitor(&self) -> Option<String> {
        let mut visitor = self.visitor.lock().unwrap_or_else(PoisonError::into_inner);
        if visitor.is_none() {
            *visitor = Some(self.fetch_visitor().unwrap_or_default());
        }
        visitor.clone().filter(|id| !id.is_empty())
    }

    fn fetch_visitor(&self) -> Option<String> {
        let response = self.client.get(format!("{}/", self.origin)).send().ok()?;
        if !response.status().is_success() {
            return None;
        }
        let mut page = Vec::new();
        response.take(RESPONSE_LIMIT).read_to_end(&mut page).ok()?;
        let page = String::from_utf8_lossy(&page);
        let (_, rest) = page.split_once("\"VISITOR_DATA\":\"")?;
        let (id, _) = rest.split_once('"')?;
        (id.len() <= 256
            && id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"%_-=".contains(&byte)))
        .then(|| id.to_owned())
    }
}

/// The app a request comes in the name of.
#[derive(Clone, Copy)]
enum Caller {
    Web,
    Android,
}

/// The Android app's version ytmusicapi sends for timed lyrics.
const ANDROID_VERSION: &str = "7.21.50";
/// Lyrics longer than this are not song lyrics.
const LYRICS_LIMIT: usize = 64 * 1024;

/// What the web client sends to start playing a video, which returns its watch page.
fn watch_body(id: &str) -> Value {
    json!({
        "videoId": id,
        "playlistId": format!("RDAMVM{id}"),
        "isAudioOnly": true,
        "enablePersistentPlaylistPanel": true,
        "tunerSettingValue": "AUTOMIX_SETTING_NORMAL",
        "watchEndpointMusicSupportedConfigs": {
            "watchEndpointMusicConfig": {
                "hasPersistentPlaylistPanel": true,
                "musicVideoType": "MUSIC_VIDEO_TYPE_ATV",
            }
        },
    })
}

/// The browse ID of a watch page's lyrics tab, when the tab can be opened.
fn lyrics_page(tab: &Value) -> Option<String> {
    let tab = &tab["tabRenderer"];
    let endpoint = &tab["endpoint"]["browseEndpoint"];
    let kind = endpoint["browseEndpointContextSupportedConfigs"]
        ["browseEndpointContextMusicConfig"]["pageType"]
        .as_str();
    let id = endpoint["browseId"].as_str()?;
    (tab.get("unselectable").is_none()
        && kind == Some("MUSIC_PAGE_TYPE_TRACK_LYRICS")
        && valid_id(id, 4, 64))
    .then(|| id.to_owned())
}

fn lyric_line(item: &Value) -> Option<&str> {
    item["lyricLine"].as_str().map(str::trim)
}

/// Timed lines become LRC; otherwise the page's plain text, if any.
fn page_lyrics(page: &Value) -> Option<String> {
    let timed = page["contents"]["elementRenderer"]["newElement"]["type"]["componentType"]["model"]
        ["timedLyricsModel"]["lyricsData"]["timedLyricsData"]
        .as_array();
    let text = if let Some(lines) = timed.filter(|lines| !lines.is_empty()) {
        let start = |item: &Value| {
            item["cueRange"]["startTimeMilliseconds"]
                .as_str()
                .and_then(|ms| ms.parse::<u64>().ok())
                .or_else(|| item["cueRange"]["startTimeMilliseconds"].as_u64())
        };
        if lines.iter().all(|item| start(item).is_some()) {
            lines
                .iter()
                .filter_map(|item| {
                    let ms = start(item)?;
                    Some(format!(
                        "[{:02}:{:02}.{:02}]{}",
                        ms / 60_000,
                        ms / 1000 % 60,
                        ms % 1000 / 10,
                        lyric_line(item)?
                    ))
                })
                .collect::<Vec<_>>()
                .join("\n")
        } else {
            lines
                .iter()
                .filter_map(lyric_line)
                .collect::<Vec<_>>()
                .join("\n")
        }
    } else {
        page["contents"]["sectionListRenderer"]["contents"][0]["musicDescriptionShelfRenderer"]
            ["description"]["runs"][0]["text"]
            .as_str()?
            .replace("\r\n", "\n")
    };
    let text = text.trim().replace('\0', "");
    (!text.is_empty() && text.len() <= LYRICS_LIMIT).then_some(text)
}

/// The web client's version is the date of its build; a current date is always accepted.
fn client_version() -> String {
    format!("1.{}.01.00", chrono::Utc::now().format("%Y%m%d"))
}

fn transport(error: &reqwest::Error) -> YoutubeError {
    if error.is_timeout() {
        YoutubeError::Timeout
    } else {
        YoutubeError::Temporary
    }
}

fn header(response: &Value) -> Option<&Value> {
    let first = &response["contents"]["twoColumnBrowseResultsRenderer"]["tabs"][0]["tabRenderer"]["content"]
        ["sectionListRenderer"]["contents"][0];
    [
        &first["musicResponsiveHeaderRenderer"],
        &first["musicEditablePlaylistDetailHeaderRenderer"]["header"]
            ["musicResponsiveHeaderRenderer"],
    ]
    .into_iter()
    .find(|header| header.is_object())
}

/// The entry count from a header line such as "1,234 songs • 3+ hours".
fn count(header: &Value) -> Option<usize> {
    header["secondSubtitle"]["runs"]
        .as_array()?
        .iter()
        .filter_map(|run| run["text"].as_str())
        .find_map(|text| {
            let (number, unit) = text.trim().split_once(' ')?;
            matches!(
                unit,
                "song" | "songs" | "track" | "tracks" | "video" | "videos" | "episode" | "episodes"
            )
            .then(|| number.replace(',', "").parse().ok())
            .flatten()
        })
}

fn continuation(items: &[Value]) -> Option<String> {
    let last = &items.last()?["continuationItemRenderer"]["continuationEndpoint"];
    let token = last["continuationCommand"]["token"].as_str().or_else(|| {
        last["commandExecutorCommand"]["commands"]
            .as_array()?
            .iter()
            .find_map(|command| command["continuationCommand"]["token"].as_str())
    })?;
    (!token.is_empty() && token.len() <= 4096).then(|| token.to_owned())
}

fn entry(item: &Value, ordinal: usize) -> Option<PlaylistEntry> {
    let data = item.get("musicResponsiveListItemRenderer")?;
    let menu = edit_action(data);
    let video_id = [
        &data["overlay"][PLAY_BUTTON[0]][PLAY_BUTTON[1]][PLAY_BUTTON[2]][PLAY_BUTTON[3]]
            ["watchEndpoint"]["videoId"],
        &data["playlistItemData"]["videoId"],
        &column(data, 0)["text"]["runs"][0]["navigationEndpoint"]["watchEndpoint"]["videoId"],
        &menu["removedVideoId"],
    ]
    .into_iter()
    .filter_map(Value::as_str)
    .find(|id| valid_id(id, 11, 11))
    .map(str::to_owned);
    let occurrence_id = [
        &data["playlistItemData"]["playlistSetVideoId"],
        &menu["setVideoId"],
    ]
    .into_iter()
    .filter_map(Value::as_str)
    .find(|id| valid_id(id, 1, 200))
    .map(str::to_owned);
    let fixed = &data["fixedColumns"][0]["musicResponsiveListItemFixedColumnRenderer"]["text"];
    let duration = fixed["simpleText"]
        .as_str()
        .or_else(|| fixed["runs"][0]["text"].as_str());
    Some(PlaylistEntry {
        ordinal,
        unavailable: video_id.is_none()
            || data["musicItemRendererDisplayPolicy"].as_str()
                == Some("MUSIC_ITEM_RENDERER_DISPLAY_POLICY_GREY_OUT"),
        video_id,
        occurrence_id,
        title: runs(&column(data, 0)["text"]),
        channel: artist_column(data)
            .and_then(|text| runs(&text["text"]))
            .map(without_topic),
        duration_secs: duration.and_then(seconds),
    })
}

fn column(data: &Value, index: usize) -> &Value {
    &data["flexColumns"][index]["musicResponsiveListItemFlexColumnRenderer"]
}

/// The column that names the artists: the one linking to an artist or a channel, else the
/// second one.
fn artist_column(data: &Value) -> Option<&Value> {
    let columns = data["flexColumns"].as_array()?.len();
    (1..columns)
        .map(|index| column(data, index))
        .find(|column| {
            matches!(
                column["text"]["runs"][0]["navigationEndpoint"]["browseEndpoint"]
                    ["browseEndpointContextSupportedConfigs"]["browseEndpointContextMusicConfig"]
                    ["pageType"]
                    .as_str(),
                Some(
                    "MUSIC_PAGE_TYPE_ARTIST"
                        | "MUSIC_PAGE_TYPE_UNKNOWN"
                        | "MUSIC_PAGE_TYPE_USER_CHANNEL"
                )
            )
        })
        .or_else(|| Some(column(data, 1)).filter(|column| column.is_object()))
}

/// The playlist edit action of an entry's menu, which only some listings carry.
fn edit_action(data: &Value) -> &Value {
    data["menu"]["menuRenderer"]["items"]
        .as_array()
        .and_then(|items| {
            items.iter().find_map(|item| {
                let action = &item["menuServiceItemRenderer"]["serviceEndpoint"]
                    ["playlistEditEndpoint"]["actions"][0];
                action.is_object().then_some(action)
            })
        })
        .unwrap_or(&Value::Null)
}

/// A queue item, which for a song with a music video holds both versions.
fn queue_videos(item: &Value) -> impl Iterator<Item = &Value> {
    let wrapper = &item["playlistPanelVideoWrapperRenderer"];
    [
        &item["playlistPanelVideoRenderer"],
        &wrapper["primaryRenderer"]["playlistPanelVideoRenderer"],
        &wrapper["counterpart"][0]["counterpartRenderer"]["playlistPanelVideoRenderer"],
    ]
    .into_iter()
    .filter(|video| video.is_object())
}

fn watch_track(id: &str, video: &Value) -> Result<Track, YoutubeError> {
    let full_title = runs(&video["title"]).ok_or(YoutubeError::InvalidResponse)?;
    let video_type = video["navigationEndpoint"]["watchEndpoint"]
        ["watchEndpointMusicSupportedConfigs"]["watchEndpointMusicConfig"]["musicVideoType"]
        .as_str();
    let song = video_type == Some("MUSIC_VIDEO_TYPE_ATV");
    let byline = Byline::parse(&video["longBylineText"]["runs"]);
    // Uploads other than songs often name the artist in the title, as yt-dlp's reading does.
    let split = (!song)
        .then(|| full_title.split_once(" - "))
        .flatten()
        .map(|(artist, title)| (artist.trim(), title.trim()))
        .filter(|(artist, title)| !artist.is_empty() && !title.is_empty());
    let (artist, title) = match split {
        Some((artist, title)) => (Some(artist.to_owned()), title.to_owned()),
        None => (
            (!byline.artists.is_empty()).then(|| byline.artists.join(", ")),
            full_title.clone(),
        ),
    };
    let variant_hint = is_variant(&full_title).then(|| full_title.clone());
    Ok(Track {
        id: id.into(),
        title,
        artist,
        album_audio: song && byline.album.is_some(),
        album: byline.album,
        album_artist: None,
        genre: None,
        duration_secs: video["lengthText"]["runs"][0]["text"]
            .as_str()
            .and_then(seconds),
        year: byline.year,
        track_number: None,
        disc_number: None,
        lyrics: None,
        variant_hint,
    })
}

/// What a queue item's byline names, such as "Artist • Album • 2020".
#[derive(Default)]
struct Byline {
    artists: Vec<String>,
    album: Option<String>,
    year: Option<u16>,
}

impl Byline {
    /// Even runs hold the values and odd runs the separators, as ytmusicapi reads them.
    fn parse(runs: &Value) -> Self {
        let mut byline = Self::default();
        for run in runs.as_array().into_iter().flatten().step_by(2) {
            let Some(text) = run["text"].as_str().and_then(clean) else {
                continue;
            };
            let browse = run["navigationEndpoint"]["browseEndpoint"]["browseId"].as_str();
            if browse.is_some_and(|id| id.starts_with("MPRE") || id.contains("release_detail")) {
                byline.album = Some(text);
            } else if browse.is_some() {
                byline.artists.push(without_topic(text));
            } else if text.len() == 4 && text.bytes().all(|byte| byte.is_ascii_digit()) {
                byline.year = text.parse().ok().filter(|year| *year >= 1000);
            } else if seconds(&text).is_none()
                && !text.ends_with(" views")
                && !text.ends_with(" view")
                && !text.ends_with(" plays")
            {
                byline.artists.push(without_topic(text));
            }
        }
        byline
    }
}

/// The text of all runs, cleaned of control characters and cut to a sane length.
fn runs(value: &Value) -> Option<String> {
    let text: String = value["runs"]
        .as_array()?
        .iter()
        .filter_map(|run| run["text"].as_str())
        .collect();
    clean(&text)
}

fn clean(text: &str) -> Option<String> {
    let text = text.trim();
    (!text.is_empty()).then(|| {
        text.chars()
            .take(TEXT_LIMIT)
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect()
    })
}

fn without_topic(name: String) -> String {
    match name.strip_suffix(" - Topic") {
        Some(artist) => artist.to_owned(),
        None => name,
    }
}

/// Seconds in a length such as "3:45" or "1:02:03".
fn seconds(text: &str) -> Option<u32> {
    let parts: Vec<&str> = text.trim().split(':').collect();
    if !(2..=3).contains(&parts.len())
        || parts.iter().any(|part| {
            part.is_empty() || part.len() > 2 || !part.bytes().all(|b| b.is_ascii_digit())
        })
    {
        return None;
    }
    let total = parts.iter().try_fold(0_u32, |total, part| {
        Some(total * 60 + part.parse::<u32>().ok()?)
    })?;
    (1..=86_400).contains(&total).then_some(total)
}

#[cfg(test)]
mod tests;
