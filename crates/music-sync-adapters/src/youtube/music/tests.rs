//! The web API client against a loopback stub. Responses are synthetic and only follow the
//! shapes ytmusicapi reads.

use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use super::YoutubeMusic;
use crate::youtube::YoutubeError;

const VISITOR: &str = "fixtureVisitor%3D%3D";
const SECRET: &str = "synthetic-secret-value";

#[derive(Debug)]
struct Request {
    line: String,
    headers: Vec<(String, String)>,
    body: Value,
}

enum Reply {
    Json(u16, Value),
    Html(String),
    /// Accepts the connection and never answers.
    Silent,
}

fn read_request(stream: &mut TcpStream) -> Request {
    stream
        .set_read_timeout(Some(Duration::from_secs(4)))
        .unwrap();
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    let mut headers = Vec::new();
    let mut length = 0;
    loop {
        let mut header = String::new();
        reader.read_line(&mut header).unwrap();
        if header == "\r\n" {
            break;
        }
        let (name, value) = header.split_once(':').unwrap();
        let (name, value) = (name.to_ascii_lowercase(), value.trim().to_owned());
        if name == "content-length" {
            length = value.parse().unwrap();
        }
        headers.push((name, value));
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    Request {
        line: line.trim_end().to_owned(),
        headers,
        body: serde_json::from_slice(&body).unwrap_or(Value::Null),
    }
}

/// Serves `replies` in order and records each request.
fn stub(replies: Vec<Reply>) -> (YoutubeMusic, Arc<Mutex<Vec<Request>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = listener.local_addr().unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    thread::spawn(move || {
        for reply in replies {
            let deadline = Instant::now() + Duration::from_secs(4);
            let mut stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(_) if Instant::now() < deadline => thread::sleep(Duration::from_millis(5)),
                    Err(_) => return,
                }
            };
            stream.set_nonblocking(false).unwrap();
            let request = read_request(&mut stream);
            log.lock().unwrap().push(request);
            let (status, kind, body) = match reply {
                Reply::Json(status, body) => (status, "application/json", body.to_string()),
                Reply::Html(page) => (200, "text/html", page),
                Reply::Silent => {
                    thread::sleep(Duration::from_secs(3));
                    continue;
                }
            };
            let _ = write!(
                stream,
                "HTTP/1.1 {status} Fixture\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    let client = YoutubeMusic::at(&format!("http://{address}"), Duration::from_secs(1)).unwrap();
    (client, seen)
}

fn start_page() -> Reply {
    Reply::Html(format!(
        "<script>ytcfg.set({{\"VISITOR_DATA\":\"{VISITOR}\",\"OTHER\":1}});</script>"
    ))
}

fn text(value: &str) -> Value {
    json!({ "runs": [{ "text": value }] })
}

fn listed(id: &str, title: &str, artist: &str, length: &str, greyed: bool) -> Value {
    let mut item = json!({
        "playlistItemData": { "videoId": id, "playlistSetVideoId": format!("set-{id}") },
        "flexColumns": [
            { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{
                "text": title,
                "navigationEndpoint": { "watchEndpoint": { "videoId": id } },
            }] } } },
            { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{
                "text": artist,
                "navigationEndpoint": { "browseEndpoint": {
                    "browseId": "UCfixture",
                    "browseEndpointContextSupportedConfigs": { "browseEndpointContextMusicConfig": {
                        "pageType": "MUSIC_PAGE_TYPE_ARTIST",
                    } },
                } },
            }] } } },
        ],
        "fixedColumns": [{ "musicResponsiveListItemFixedColumnRenderer": { "text": text(length) } }],
    });
    if greyed {
        item["musicItemRendererDisplayPolicy"] =
            json!("MUSIC_ITEM_RENDERER_DISPLAY_POLICY_GREY_OUT");
    }
    json!({ "musicResponsiveListItemRenderer": item })
}

fn more(token: &str) -> Value {
    json!({ "continuationItemRenderer": { "continuationEndpoint": {
        "continuationCommand": { "token": token },
    } } })
}

fn playlist_page(count: &str, items: &[Value]) -> Value {
    json!({ "contents": { "twoColumnBrowseResultsRenderer": {
        "tabs": [{ "tabRenderer": { "content": { "sectionListRenderer": { "contents": [{
            "musicResponsiveHeaderRenderer": {
                "title": text("Synthetic list"),
                "secondSubtitle": { "runs": [{ "text": count }, { "text": " • " }, { "text": "12 minutes" }] },
                "thumbnail": { "musicThumbnailRenderer": { "thumbnail": { "thumbnails": [
                    { "url": "https://lh3.googleusercontent.com/small" },
                    { "url": "https://lh3.googleusercontent.com/large" },
                ] } } },
            },
        }] } } } }],
        "secondaryContents": { "sectionListRenderer": { "contents": [{
            "musicPlaylistShelfRenderer": { "contents": items },
        }] } },
    } } })
}

fn next_page(items: &[Value]) -> Value {
    json!({ "onResponseReceivedActions": [{ "appendContinuationItemsAction": {
        "continuationItems": items,
    } }] })
}

#[test]
fn lists_every_page_as_a_guest() {
    let (client, seen) = stub(vec![
        start_page(),
        Reply::Json(
            200,
            playlist_page(
                "3 songs",
                &[
                    listed(
                        "aaaaaaaaaaa",
                        "First",
                        "Example Artist - Topic",
                        "3:45",
                        false,
                    ),
                    listed("bbbbbbbbbbb", "Second", "Other Artist", "1:02:03", false),
                    more("page-two"),
                ],
            ),
        ),
        Reply::Json(
            200,
            next_page(&[listed("ccccccccccc", "Third", "Gone", "2:00", true)]),
        ),
    ]);
    let playlist = client.playlist("PLfixture").unwrap();
    assert_eq!(playlist.title, "Synthetic list");
    assert_eq!(
        playlist.thumbnail.as_deref(),
        Some("https://lh3.googleusercontent.com/large")
    );
    assert!(playlist.complete);
    assert_eq!(playlist.total, Some(3));
    let entries = &playlist.entries;
    assert_eq!(
        entries
            .iter()
            .map(|entry| entry.video_id.as_deref().unwrap())
            .collect::<Vec<_>>(),
        ["aaaaaaaaaaa", "bbbbbbbbbbb", "ccccccccccc"]
    );
    assert_eq!(entries[0].occurrence_id.as_deref(), Some("set-aaaaaaaaaaa"));
    assert_eq!(entries[0].channel.as_deref(), Some("Example Artist"));
    assert_eq!(entries[0].duration_secs, Some(225));
    assert_eq!(entries[1].duration_secs, Some(3723));
    assert_eq!(entries[2].ordinal, 3);
    assert!(entries[2].unavailable && !entries[0].unavailable);

    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 3);
    assert_eq!(seen[0].line, "GET / HTTP/1.1");
    assert!(
        seen[1..]
            .iter()
            .all(|request| request.line == "POST /youtubei/v1/browse?alt=json HTTP/1.1")
    );
    assert_eq!(seen[1].body["browseId"], "VLPLfixture");
    assert_eq!(seen[2].body["continuation"], "page-two");
    for request in &seen[1..] {
        assert_eq!(request.body["context"]["client"]["clientName"], "WEB_REMIX");
        assert!(
            request
                .headers
                .contains(&("x-goog-visitor-id".into(), VISITOR.into()))
        );
    }
    // A guest sends nothing that identifies the owner.
    assert!(
        seen.iter()
            .all(|request| request.headers.iter().all(|(name, _)| {
                !matches!(
                    name.as_str(),
                    "cookie" | "authorization" | "x-goog-authuser"
                )
            }))
    );
}

#[test]
fn a_listing_shorter_than_its_count_is_partial() {
    let (client, _) = stub(vec![
        start_page(),
        Reply::Json(
            200,
            playlist_page(
                "1,204 songs",
                &[listed(
                    "aaaaaaaaaaa",
                    "First",
                    "Example Artist",
                    "3:45",
                    false,
                )],
            ),
        ),
    ]);
    assert_eq!(client.playlist("PLfixture"), Err(YoutubeError::Partial));
}

#[test]
fn a_broken_continuation_is_partial() {
    let (client, _) = stub(vec![
        start_page(),
        Reply::Json(
            200,
            playlist_page(
                "2 songs",
                &[
                    listed("aaaaaaaaaaa", "First", "Example Artist", "3:45", false),
                    more("page-two"),
                ],
            ),
        ),
        Reply::Json(200, json!({ "unexpected": true })),
    ]);
    assert_eq!(client.playlist("PLfixture"), Err(YoutubeError::Partial));
}

#[test]
fn rate_limits_timeouts_and_failures_stay_distinct_and_free_of_response_text() {
    let secret_body = json!({ "error": { "message": SECRET } });
    let (client, _) = stub(vec![
        start_page(),
        Reply::Json(429, secret_body.clone()),
        Reply::Json(503, secret_body.clone()),
        Reply::Json(404, secret_body),
        Reply::Json(200, json!({ "contents": SECRET })),
        Reply::Silent,
    ]);
    let throttled = client.playlist("PLfixture").unwrap_err();
    assert_eq!(throttled, YoutubeError::Throttled);
    let failed = client.playlist("PLfixture").unwrap_err();
    assert_eq!(failed, YoutubeError::Temporary);
    assert_eq!(client.track("aaaaaaaaaaa"), Err(YoutubeError::Unavailable));
    let invalid = client.track("aaaaaaaaaaa").unwrap_err();
    assert_eq!(invalid, YoutubeError::InvalidResponse);
    assert_eq!(client.track("aaaaaaaaaaa"), Err(YoutubeError::Timeout));
    for error in [throttled, failed, invalid] {
        assert!(!error.to_string().contains(SECRET));
    }
}

#[test]
fn rejects_malformed_ids_without_asking() {
    let client = YoutubeMusic::at("http://127.0.0.1:9", Duration::from_secs(1)).unwrap();
    assert_eq!(
        client.playlist("PL fixture"),
        Err(YoutubeError::InvalidInput)
    );
    assert_eq!(client.track("short"), Err(YoutubeError::InvalidInput));
}

fn queued(id: &str, title: &str, kind: &str, byline: &[Value], length: &str) -> Value {
    json!({
        "videoId": id,
        "title": text(title),
        "lengthText": text(length),
        "longBylineText": { "runs": byline },
        "navigationEndpoint": { "watchEndpoint": {
            "videoId": id,
            "watchEndpointMusicSupportedConfigs": { "watchEndpointMusicConfig": {
                "musicVideoType": kind,
            } },
        } },
    })
}

fn queue(items: &[Value]) -> Value {
    json!({ "contents": { "singleColumnMusicWatchNextResultsRenderer": { "tabbedRenderer": {
        "watchNextTabbedResultsRenderer": { "tabs": [{ "tabRenderer": { "content": {
            "musicQueueRenderer": { "content": { "playlistPanelRenderer": { "contents": items } } },
        } } }] },
    } } } })
}

fn linked(name: &str, browse_id: &str) -> Value {
    json!({ "text": name, "navigationEndpoint": { "browseEndpoint": { "browseId": browse_id } } })
}

fn dot() -> Value {
    json!({ "text": " • " })
}

#[test]
fn describes_a_song_from_its_queue() {
    let song = queued(
        "aaaaaaaaaaa",
        "A Song",
        "MUSIC_VIDEO_TYPE_ATV",
        &[
            linked("First Artist", "UCone"),
            json!({ "text": " & " }),
            linked("Second Artist", "UCtwo"),
            dot(),
            linked("An Album", "MPREb_fixture"),
            dot(),
            json!({ "text": "2021" }),
        ],
        "3:45",
    );
    let video = queued(
        "bbbbbbbbbbb",
        "A Song (Official Video)",
        "MUSIC_VIDEO_TYPE_OMV",
        &[
            linked("First Artist", "UCone"),
            dot(),
            json!({ "text": "1.2M views" }),
        ],
        "4:01",
    );
    let (client, seen) = stub(vec![
        start_page(),
        Reply::Json(
            200,
            queue(&[json!({ "playlistPanelVideoWrapperRenderer": {
                "primaryRenderer": { "playlistPanelVideoRenderer": video },
                "counterpart": [{ "counterpartRenderer": { "playlistPanelVideoRenderer": song } }],
            } })]),
        ),
    ]);
    let track = client.track("aaaaaaaaaaa").unwrap();
    assert_eq!(track.title, "A Song");
    assert_eq!(track.artist.as_deref(), Some("First Artist, Second Artist"));
    assert_eq!(track.album.as_deref(), Some("An Album"));
    assert_eq!(track.year, Some(2021));
    assert_eq!(track.duration_secs, Some(225));
    assert!(track.album_audio);
    assert!(track.variant_hint.is_none());
    let seen = seen.lock().unwrap();
    assert_eq!(seen[1].line, "POST /youtubei/v1/next?alt=json HTTP/1.1");
    assert_eq!(seen[1].body["videoId"], "aaaaaaaaaaa");
    assert_eq!(seen[1].body["playlistId"], "RDAMVMaaaaaaaaaaa");
}

#[test]
fn an_upload_names_its_artist_in_the_title() {
    let upload = queued(
        "ccccccccccc",
        "Someone - A Song (Sped Up)",
        "MUSIC_VIDEO_TYPE_UGC",
        &[
            linked("A Channel", "UCchannel"),
            dot(),
            json!({ "text": "900 views" }),
        ],
        "2:10",
    );
    let unplayable = {
        let mut video = queued("ddddddddddd", "Gone", "MUSIC_VIDEO_TYPE_ATV", &[], "1:00");
        video["unplayableText"] = text("Video unavailable");
        video
    };
    let (client, _) = stub(vec![
        start_page(),
        Reply::Json(
            200,
            queue(&[json!({ "playlistPanelVideoRenderer": upload })]),
        ),
        Reply::Json(
            200,
            queue(&[json!({ "playlistPanelVideoRenderer": unplayable })]),
        ),
        Reply::Json(200, queue(&[])),
    ]);
    let track = client.track("ccccccccccc").unwrap();
    assert_eq!(track.artist.as_deref(), Some("Someone"));
    assert_eq!(track.title, "A Song (Sped Up)");
    assert!(!track.album_audio && track.album.is_none());
    assert_eq!(
        track.variant_hint.as_deref(),
        Some("Someone - A Song (Sped Up)")
    );
    assert_eq!(client.track("ddddddddddd"), Err(YoutubeError::Unavailable));
    // A queue without the video says nothing about it.
    assert_eq!(
        client.track("eeeeeeeeeee"),
        Err(YoutubeError::InvalidResponse)
    );
}

/// A watch page whose tabs are the queue and, with `browse_id`, the lyrics.
fn watch_page(browse_id: Option<&str>) -> Value {
    let mut tabs = vec![json!({ "tabRenderer": { "content": {} } })];
    tabs.push(match browse_id {
        Some(id) => json!({ "tabRenderer": { "endpoint": { "browseEndpoint": {
            "browseId": id,
            "browseEndpointContextSupportedConfigs": { "browseEndpointContextMusicConfig": {
                "pageType": "MUSIC_PAGE_TYPE_TRACK_LYRICS" } },
        } } } }),
        None => json!({ "tabRenderer": { "unselectable": true } }),
    });
    json!({ "contents": { "singleColumnMusicWatchNextResultsRenderer": { "tabbedRenderer": {
        "watchNextTabbedResultsRenderer": { "tabs": tabs } } } } })
}

fn timed(lines: &[(u64, &str)]) -> Value {
    let data: Vec<_> = lines
        .iter()
        .map(|(ms, text)| {
            json!({ "lyricLine": text, "cueRange": {
            "startTimeMilliseconds": ms.to_string(), "endTimeMilliseconds": (ms + 900).to_string(),
            "metadata": { "id": "1" } } })
        })
        .collect();
    json!({ "contents": { "elementRenderer": { "newElement": { "type": { "componentType": {
        "model": { "timedLyricsModel": { "lyricsData": { "timedLyricsData": data } } } } } } } } })
}

#[test]
fn reads_timed_lyrics_as_lrc_from_the_lyrics_tab() {
    let (client, seen) = stub(vec![
        start_page(),
        Reply::Json(200, watch_page(Some("MPLYt_fixture"))),
        Reply::Json(
            200,
            timed(&[(9_200, "First line"), (72_345, " Second line ")]),
        ),
    ]);
    assert_eq!(
        client.lyrics("aaaaaaaaaaa").unwrap().as_deref(),
        Some("[00:09.20]First line\n[01:12.34]Second line")
    );
    let seen = seen.lock().unwrap();
    assert_eq!(seen[1].line, "POST /youtubei/v1/next?alt=json HTTP/1.1");
    assert_eq!(seen[2].line, "POST /youtubei/v1/browse?alt=json HTTP/1.1");
    assert_eq!(seen[2].body["browseId"], "MPLYt_fixture");
    // Only the Android app's client gets timed lines.
    assert_eq!(
        seen[2].body["context"]["client"]["clientName"],
        "ANDROID_MUSIC"
    );
}

#[test]
fn falls_back_to_plain_lyrics_and_knows_songs_without_any() {
    let plain = json!({ "contents": { "sectionListRenderer": { "contents": [{
        "musicDescriptionShelfRenderer": { "description": { "runs": [{ "text": "Plain one\r\nPlain two\n" }] } },
    }] } } });
    let (client, seen) = stub(vec![
        start_page(),
        Reply::Json(200, watch_page(Some("MPLYt_plain"))),
        Reply::Json(200, plain),
        Reply::Json(200, watch_page(None)),
    ]);
    assert_eq!(
        client.lyrics("aaaaaaaaaaa").unwrap().as_deref(),
        Some("Plain one\nPlain two")
    );
    // A song without a lyrics tab costs one request.
    assert_eq!(client.lyrics("bbbbbbbbbbb"), Ok(None));
    assert_eq!(seen.lock().unwrap().len(), 4);
}

#[test]
fn a_busy_lyrics_page_is_distinct_from_a_missing_one() {
    let (client, _) = stub(vec![
        start_page(),
        Reply::Json(200, watch_page(Some("MPLYt_busy"))),
        Reply::Json(429, json!({ "error": { "message": SECRET } })),
        Reply::Json(200, watch_page(Some("MPLYt_gone"))),
        Reply::Json(404, json!({})),
    ]);
    let busy = client.lyrics("aaaaaaaaaaa").unwrap_err();
    assert_eq!(busy, YoutubeError::Throttled);
    assert!(!busy.to_string().contains(SECRET));
    assert_eq!(client.lyrics("aaaaaaaaaaa"), Ok(None));
    assert_eq!(client.lyrics("bad id"), Err(YoutubeError::InvalidInput));
}
