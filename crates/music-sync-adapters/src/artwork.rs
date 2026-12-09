//! Release covers, albums and genres from Deezer's public catalogue, for tracks whose YouTube
//! upload lacks them. Only an entry that is the same released version is accepted.

use std::collections::HashMap;
use std::io::Read;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use music_sync_app::{
    model::ReleaseInfo,
    ports::{Error, Result},
};
use music_sync_core::{
    Metadata, is_single, lead_artist, names_artist, release_name, same_release, title_query,
};
use reqwest::blocking::Client;
use serde::Deserialize;

const ENDPOINT: &str = "https://api.deezer.com/search";
const ALBUM_ENDPOINT: &str = "https://api.deezer.com/album";
/// Album lookups per track, so one song costs a handful of requests at most.
const ALBUM_LOOKUPS: usize = 5;
/// Lookups of releases named like the track's album, to tell a single from a title track.
const NAMED_LOOKUPS: usize = 3;
/// Deezer allows 50 requests in 5 seconds; this gap stays below that.
const REQUEST_GAP: Duration = Duration::from_millis(120);
const RESPONSE_LIMIT: u64 = 512 * 1024;
/// Hosts Deezer serves cover images from.
pub const COVER_HOSTS: &[&str] = &["cdn-images.dzcdn.net", "e-cdns-images.dzcdn.net"];

pub struct Deezer {
    client: Client,
    /// Albums already looked up by this process; many tracks share one.
    albums: Mutex<HashMap<u64, Release>>,
    last_request: Mutex<Option<Instant>>,
}

impl Deezer {
    pub fn new() -> Result<Self> {
        let client = Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(4))
            .timeout(Duration::from_secs(8))
            .user_agent(concat!("MusicSync/", env!("CARGO_PKG_VERSION")))
            // Deezer names genres in the language of the request's region otherwise.
            .default_headers(reqwest::header::HeaderMap::from_iter([(
                reqwest::header::ACCEPT_LANGUAGE,
                reqwest::header::HeaderValue::from_static("en"),
            )]))
            .build()
            .map_err(|_| Error::Tool)?;
        Ok(Self {
            client,
            albums: Mutex::new(HashMap::new()),
            last_request: Mutex::new(None),
        })
    }

    /// The cover URL of the matching release, `None` when the catalogue has no such release,
    /// and an error when Deezer could not be asked, so the caller can try again later.
    pub fn cover(&self, metadata: &Metadata) -> Result<Option<String>> {
        let Some(artist) = metadata.artist.as_deref().filter(|a| !a.trim().is_empty()) else {
            return Ok(None);
        };
        let title = title_query(metadata);
        if title.is_empty() {
            return Ok(None);
        }
        Ok(best_cover(metadata, self.search(artist, &title, 15)?))
    }

    /// The album a single or a track without one should carry, and the genre of the
    /// release the track ends up on. Errors mean Deezer could not be asked.
    pub fn release(&self, metadata: &Metadata) -> Result<ReleaseInfo> {
        let Some(artist) = metadata.artist.as_deref().filter(|a| !a.trim().is_empty()) else {
            return Ok(ReleaseInfo::default());
        };
        let title = title_query(metadata);
        if title.is_empty() {
            return Ok(ReleaseInfo::default());
        }
        let (need, named, others) = plan(metadata, self.search(artist, &title, 25)?);
        let fetch = |ids: Vec<u64>| -> Result<Vec<Release>> {
            ids.into_iter().map(|id| self.album(id)).collect()
        };
        let named = fetch(named)?;
        // A track on its album needs the other releases of the recording only for a genre
        // the album lacks.
        let others = if need == Need::Genre && named.iter().any(|release| release.genre().is_some())
        {
            Vec::new()
        } else {
            fetch(others)?
        };
        Ok(decide(need, named, others))
    }

    /// Searches by artist and title. A credit list such as "Joji, Dewain Whitmore" finds
    /// nothing as a whole, so it is searched again with its first artist.
    fn search(&self, artist: &str, title: &str, limit: u8) -> Result<Vec<Entry>> {
        let query = |artist: &str| -> Result<Vec<Entry>> {
            let reply: Reply = self.get(
                ENDPOINT,
                &[
                    ("q", format!("{artist} {title}")),
                    ("limit", limit.to_string()),
                ],
            )?;
            Ok(reply.data)
        };
        let entries = query(artist)?;
        match lead_artist(artist) {
            Some(lead) if entries.is_empty() => query(lead),
            _ => Ok(entries),
        }
    }

    fn album(&self, id: u64) -> Result<Release> {
        if let Some(release) = self.albums.lock().map_err(|_| Error::Tool)?.get(&id) {
            return Ok(release.clone());
        }
        let release: Release = self.get(&format!("{ALBUM_ENDPOINT}/{id}"), &[])?;
        self.albums
            .lock()
            .map_err(|_| Error::Tool)?
            .insert(id, release.clone());
        Ok(release)
    }

    fn get<T: serde::de::DeserializeOwned + Errored>(
        &self,
        url: &str,
        query: &[(&str, String)],
    ) -> Result<T> {
        {
            let mut last = self.last_request.lock().map_err(|_| Error::Tool)?;
            if let Some(wait) = last.and_then(|at| REQUEST_GAP.checked_sub(at.elapsed())) {
                std::thread::sleep(wait);
            }
            *last = Some(Instant::now());
        }
        let response = self
            .client
            .get(url)
            .query(query)
            .send()
            .and_then(reqwest::blocking::Response::error_for_status)
            .map_err(|_| Error::Temporary)?;
        let mut body = Vec::new();
        response
            .take(RESPONSE_LIMIT + 1)
            .read_to_end(&mut body)
            .map_err(|_| Error::Temporary)?;
        if body.len() as u64 > RESPONSE_LIMIT {
            return Err(Error::Tool);
        }
        let reply: T = serde_json::from_slice(&body).map_err(|_| Error::Tool)?;
        // Deezer reports quota and service errors inside a successful response.
        if reply.errored() {
            return Err(Error::Temporary);
        }
        Ok(reply)
    }
}

trait Errored {
    fn errored(&self) -> bool;
}

impl Errored for Reply {
    fn errored(&self) -> bool {
        self.error.is_some()
    }
}

impl Errored for Release {
    fn errored(&self) -> bool {
        self.error.is_some()
    }
}

/// What a track needs from the catalogue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Need {
    /// The track has an album: only its genre.
    Genre,
    /// The track sits on its own single: maybe an EP or album, and the genre.
    Single,
    /// The track has no album: its release, and the genre.
    Album,
}

/// The artist's releases named like the track's album (or, without one, its title), and the
/// other releases that carry the same recording, each at most a few and in Deezer's order.
fn plan(metadata: &Metadata, entries: Vec<Entry>) -> (Need, Vec<u64>, Vec<u64>) {
    let album = metadata
        .album
        .as_deref()
        .filter(|album| !album.trim().is_empty());
    let need = match album {
        None => Need::Album,
        Some(_) if is_single(metadata) => Need::Single,
        Some(_) => Need::Genre,
    };
    let name = release_name(album.unwrap_or(&metadata.title));
    let reference = Metadata {
        album: None,
        ..metadata.clone()
    };
    let (mut named, mut others) = (Vec::new(), Vec::new());
    for entry in entries {
        let Some(id) = entry.album.id else { continue };
        if release_name(&entry.album.title) == name {
            if named.len() < NAMED_LOOKUPS
                && !named.contains(&id)
                && names_artist(metadata, &entry.artist.name)
            {
                named.push(id);
            }
            continue;
        }
        let candidate = Metadata {
            title: entry.title,
            artist: Some(entry.artist.name),
            album: Some(entry.album.title),
            duration_secs: entry.duration,
            ..Metadata::default()
        };
        if others.len() < ALBUM_LOOKUPS
            && !others.contains(&id)
            && same_release(&reference, &candidate)
        {
            others.push(id);
        }
    }
    (need, named, others)
}

/// Chooses the track's release from the looked-up albums.
fn decide(need: Need, named: Vec<Release>, others: Vec<Release>) -> ReleaseInfo {
    let genre_of = |releases: &[Release]| releases.iter().find_map(Release::genre);
    match need {
        // A track on an album Deezer lists under another name takes the genre of another
        // release of the same recording.
        Need::Genre => ReleaseInfo {
            album: None,
            genre: genre_of(&named).or_else(|| genre_of(&others)),
        },
        Need::Single => {
            // An album named like the single holds the song as its title track: it stays.
            if let Some(album) = named.iter().find(|release| release.is("album")) {
                return ReleaseInfo {
                    album: None,
                    genre: album.genre(),
                };
            }
            match first_collection(&others) {
                Some(release) => ReleaseInfo {
                    album: Some(release.title.clone()),
                    genre: release.genre(),
                },
                None => ReleaseInfo {
                    album: None,
                    genre: genre_of(&named),
                },
            }
        }
        Need::Album => {
            let candidates: Vec<_> = named.into_iter().chain(others).collect();
            let release = first_collection(&candidates).or_else(|| {
                candidates
                    .iter()
                    .filter(|release| release.is("single") && !release.title.trim().is_empty())
                    .min_by_key(|release| release.date())
            });
            ReleaseInfo {
                album: release.map(|release| release.title.clone()),
                genre: release.and_then(Release::genre),
            }
        }
    }
}

/// The earliest album with the song, or else the earliest EP. Singles and compilations do
/// not move a track. An EP named like a single does not prove a title track either: Deezer
/// files many singles with a B-side as EPs, such as Radiohead's "Creep EP".
fn first_collection(releases: &[Release]) -> Option<&Release> {
    releases
        .iter()
        .filter(|release| {
            (release.is("album") || release.is("ep")) && !release.title.trim().is_empty()
        })
        .min_by_key(|release| (!release.is("album"), release.date()))
}

impl Release {
    fn is(&self, record_type: &str) -> bool {
        self.record_type.as_deref() == Some(record_type)
    }

    fn date(&self) -> String {
        self.release_date.clone().unwrap_or_else(|| "9999".into())
    }

    fn genre(&self) -> Option<String> {
        self.genres
            .as_ref()?
            .data
            .iter()
            .map(|genre| genre.name.trim())
            .find(|name| !name.is_empty() && name.len() <= 64)
            .map(str::to_owned)
    }
}

/// Among the entries for the same release, prefer the track's own album, then a clearly
/// closer duration. Deezer's order (popularity) breaks ties, which favours the original release.
fn best_cover(metadata: &Metadata, entries: Vec<Entry>) -> Option<String> {
    let album = metadata.album.as_deref().map(str::to_lowercase);
    entries
        .into_iter()
        .enumerate()
        .filter_map(|(rank, entry)| {
            let candidate = Metadata {
                title: entry.title,
                artist: Some(entry.artist.name),
                album: Some(entry.album.title.clone()),
                duration_secs: entry.duration,
                ..Metadata::default()
            };
            let cover = entry
                .album
                .cover_xl
                .filter(|url| url.starts_with("https://"))?;
            same_release(metadata, &candidate).then(|| {
                let other_album = album
                    .as_deref()
                    .is_some_and(|album| album != entry.album.title.to_lowercase());
                // Coarse steps: a video's intro should not pick a compilation over the album.
                let gap = match (metadata.duration_secs, candidate.duration_secs) {
                    (Some(a), Some(b)) => a.abs_diff(b) / 10,
                    _ => u32::MAX,
                };
                ((other_album, gap, rank), cover)
            })
        })
        .min_by_key(|(key, _)| *key)
        .map(|(_, cover)| cover)
}

#[derive(Deserialize)]
struct Reply {
    #[serde(default)]
    data: Vec<Entry>,
    error: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct Entry {
    title: String,
    duration: Option<u32>,
    artist: Artist,
    album: Album,
}

#[derive(Deserialize)]
struct Artist {
    name: String,
}

#[derive(Deserialize)]
struct Album {
    #[serde(default)]
    id: Option<u64>,
    title: String,
    cover_xl: Option<String>,
}

#[derive(Clone, Deserialize)]
struct Release {
    #[serde(default)]
    title: String,
    record_type: Option<String>,
    release_date: Option<String>,
    genres: Option<Genres>,
    error: Option<serde_json::Value>,
}

#[derive(Clone, Deserialize)]
struct Genres {
    #[serde(default)]
    data: Vec<Genre>,
}

#[derive(Clone, Deserialize)]
struct Genre {
    name: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(json: &str) -> Vec<Entry> {
        serde_json::from_str::<Reply>(json).unwrap().data
    }

    #[test]
    fn picks_the_same_version_and_prefers_the_known_album() {
        let entries = r#"{"data":[
            {"title":"One More Time (Short Radio Edit)","duration":235,
             "artist":{"name":"Daft Punk"},"album":{"title":"One More Time","cover_xl":"https://cdn-images.dzcdn.net/edit.jpg"}},
            {"title":"One More Time","duration":320,
             "artist":{"name":"Daft Punk"},"album":{"title":"Discovery","cover_xl":"https://cdn-images.dzcdn.net/discovery.jpg"}},
            {"title":"One More Time","duration":321,
             "artist":{"name":"Daft Punk"},"album":{"title":"Musique Vol. 1","cover_xl":"https://cdn-images.dzcdn.net/best-of.jpg"}}
        ]}"#;
        let mut video = Metadata {
            title: "One More Time (Official Video)".into(),
            artist: Some("Daft Punk".into()),
            duration_secs: Some(345),
            ..Metadata::default()
        };
        assert_eq!(
            best_cover(&video, reply(entries)).as_deref(),
            Some("https://cdn-images.dzcdn.net/discovery.jpg")
        );
        video.album = Some("Musique Vol. 1".into());
        assert_eq!(
            best_cover(&video, reply(entries)).as_deref(),
            Some("https://cdn-images.dzcdn.net/best-of.jpg")
        );
        // A remix nobody released has no catalogue cover; the thumbnail is used instead.
        video.title = "One More Time (Fan Remix)".into();
        assert_eq!(best_cover(&video, reply(entries)), None);
    }

    fn release(json: &str) -> Release {
        serde_json::from_str(json).unwrap()
    }

    const ENTRIES: &str = r#"{"data":[
        {"title":"To the Hellfire","duration":369,"artist":{"name":"Lorna Shore"},
         "album":{"id":1,"title":"To the Hellfire"}},
        {"title":"To the Hellfire","duration":369,"artist":{"name":"Lorna Shore"},
         "album":{"id":2,"title":"...And I Return To Nothingness - EP"}},
        {"title":"Of the Abyss","duration":343,"artist":{"name":"Lorna Shore"},
         "album":{"id":2,"title":"...And I Return To Nothingness - EP"}},
        {"title":"To the Hellfire (Live)","duration":400,"artist":{"name":"Lorna Shore"},
         "album":{"id":3,"title":"Live in Europe"}},
        {"title":"To The Hellfire(RD Lorna Shore)","duration":369,"artist":{"name":"Andy Rehfeldt"},
         "album":{"id":4,"title":"The RD Versions, Volume 2"}},
        {"title":"To the Hellfire","duration":369,"artist":{"name":"Lorna Shore"},
         "album":{"id":5,"title":"Metal Hits 2021"}},
        {"title":"Other song","duration":200,"artist":{"name":"Someone Else"},
         "album":{"id":6,"title":"To the Hellfire"}}
    ]}"#;

    #[test]
    fn plans_lookups_for_a_single_a_track_without_album_and_an_album_track() {
        let mut track = Metadata {
            title: "To the Hellfire".into(),
            artist: Some("Lorna Shore".into()),
            album: Some("To the Hellfire - Single".into()),
            duration_secs: Some(370),
            ..Metadata::default()
        };
        assert_eq!(
            plan(&track, reply(ENTRIES)),
            (Need::Single, vec![1], vec![2, 5])
        );
        track.album = None;
        assert_eq!(
            plan(&track, reply(ENTRIES)),
            (Need::Album, vec![1], vec![2, 5])
        );
        track.album = Some("...And I Return To Nothingness - EP".into());
        // The other releases of the recording are looked up only if the album has no genre.
        assert_eq!(
            plan(&track, reply(ENTRIES)),
            (Need::Genre, vec![2], vec![1, 5])
        );
    }

    #[test]
    fn an_album_without_a_genre_takes_the_genre_of_another_release() {
        let bare = release(r#"{"title":"Polaris","record_type":"album","genres":{"data":[]}}"#);
        let other = release(
            r#"{"title":"Dystopia","record_type":"single","genres":{"data":[{"name":"Metal"}]}}"#,
        );
        assert_eq!(
            decide(Need::Genre, vec![bare.clone()], vec![other]),
            ReleaseInfo {
                album: None,
                genre: Some("Metal".into())
            }
        );
        assert_eq!(
            decide(Need::Genre, vec![bare], vec![]),
            ReleaseInfo::default()
        );
    }

    #[test]
    fn a_single_moves_to_the_earliest_album_or_ep_unless_it_is_a_title_track() {
        let single = r#"{"title":"To the Hellfire","record_type":"single","release_date":"2021-06-11",
            "genres":{"data":[{"name":"Metal"}]}}"#;
        let ep = r#"{"title":"...And I Return To Nothingness - EP","record_type":"ep",
            "release_date":"2021-08-13","genres":{"data":[{"name":"Metal"},{"name":"Rock"}]}}"#;
        let compilation =
            r#"{"title":"Metal Hits 2021","record_type":"compile","release_date":"2021-07-01"}"#;
        assert_eq!(
            decide(
                Need::Single,
                vec![release(single)],
                vec![release(compilation), release(ep)]
            ),
            ReleaseInfo {
                album: Some("...And I Return To Nothingness - EP".into()),
                genre: Some("Metal".into())
            }
        );
        // An album wins over an earlier EP: Radiohead's "Creep" belongs to Pablo Honey.
        let creep_ep = r#"{"title":"Creep EP","record_type":"ep","release_date":"1992-09-21"}"#;
        let album = r#"{"title":"Pablo Honey","record_type":"album","release_date":"1993-02-22",
            "genres":{"data":[{"name":"Alternative"}]}}"#;
        let later = r#"{"title":"Best Of","record_type":"album","release_date":"2008-06-02"}"#;
        assert_eq!(
            decide(
                Need::Single,
                vec![release(creep_ep)],
                vec![release(later), release(album)]
            ),
            ReleaseInfo {
                album: Some("Pablo Honey".into()),
                genre: Some("Alternative".into())
            }
        );
        // Skillet's "Comatose" names its album: a title track, which stays.
        let comatose =
            r#"{"title":"Comatose","record_type":"album","genres":{"data":[{"name":"Rock"}]}}"#;
        assert_eq!(
            decide(
                Need::Single,
                vec![release(single), release(comatose)],
                vec![release(later)]
            ),
            ReleaseInfo {
                album: None,
                genre: Some("Rock".into())
            }
        );
        // Only the single exists: the track stays and still gets the single's genre.
        assert_eq!(
            decide(Need::Single, vec![release(single)], vec![]),
            ReleaseInfo {
                album: None,
                genre: Some("Metal".into())
            }
        );
    }

    #[test]
    fn a_track_without_album_gets_its_release_or_single() {
        let single = r#"{"title":"Kutmuziek","record_type":"single","release_date":"2026-04-17",
            "genres":{"data":[{"name":"Dance"}]}}"#;
        let ep = r#"{"title":"Dutch Hardcore","record_type":"ep","release_date":"2026-07-24",
            "genres":{"data":[{"name":"Electro"}]}}"#;
        assert_eq!(
            decide(Need::Album, vec![release(single)], vec![release(ep)]),
            ReleaseInfo {
                album: Some("Dutch Hardcore".into()),
                genre: Some("Electro".into())
            }
        );
        assert_eq!(
            decide(Need::Album, vec![release(single)], vec![]),
            ReleaseInfo {
                album: Some("Kutmuziek".into()),
                genre: Some("Dance".into())
            }
        );
        // An unreleased remix has no catalogue entry and keeps no album.
        assert_eq!(decide(Need::Album, vec![], vec![]), ReleaseInfo::default());
        assert_eq!(
            decide(Need::Genre, vec![release(ep)], vec![])
                .genre
                .as_deref(),
            Some("Electro")
        );
    }
}
