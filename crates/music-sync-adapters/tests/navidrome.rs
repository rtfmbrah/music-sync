#![expect(
    clippy::unwrap_used,
    reason = "test helpers fail the test with a panic"
)]
use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    thread,
    time::{Duration, Instant},
};

use music_sync_adapters::navidrome::{Credentials, Navidrome};
use music_sync_app::ports::{Error, PlaylistTarget};
use serde_json::{Value, json};

const FIXTURE_KEY: &str = "fixture_auth_value";
const TRACK: &str = "index-track";
const PLAYLIST: &str = "navidrome-playlist";

struct Exchange {
    endpoint: &'static str,
    expected: Vec<(&'static str, &'static str)>,
    repeated: Option<(&'static str, Vec<&'static str>)>,
    response: Value,
}

fn exchange(
    endpoint: &'static str,
    expected: &[(&'static str, &'static str)],
    response: Value,
) -> Exchange {
    Exchange {
        endpoint,
        expected: expected.to_vec(),
        repeated: None,
        response,
    }
}

fn grouped_request(mut stream: TcpStream, exchange: Exchange) {
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let mut reader = BufReader::new(&mut stream);
    let mut first = String::new();
    reader.read_line(&mut first).unwrap();
    assert_eq!(
        first,
        format!("POST /rest/{}.view HTTP/1.1\r\n", exchange.endpoint)
    );

    let mut length = None;
    loop {
        let mut line = String::new();
        assert_ne!(reader.read_line(&mut line).unwrap(), 0);
        if line == "\r\n" {
            break;
        }
        let (header, value) = line.split_once(':').unwrap();
        if header.eq_ignore_ascii_case("content-length") {
            length = Some(value.trim().parse::<usize>().unwrap());
        }
    }
    let mut body = vec![0; length.expect("form content length")];
    reader.read_exact(&mut body).unwrap();
    let mut form: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (key, value) in url::form_urlencoded::parse(&body) {
        form.entry(key.into_owned())
            .or_default()
            .push(value.into_owned());
    }
    assert!(
        form.get("apiKey")
            .is_some_and(|values| values == &[FIXTURE_KEY])
    );
    assert_eq!(form.get("c").unwrap(), &["music-sync"]);
    for (key, value) in exchange.expected {
        assert_eq!(form.get(key).unwrap(), &[value], "form field {key}");
    }
    if let Some((key, expected)) = exchange.repeated {
        assert_eq!(
            form.get(key).unwrap(),
            &expected,
            "repeated form field {key}"
        );
    }
    let mut payload = exchange.response;
    payload["status"] = json!("ok");
    let body = json!({"subsonic-response": payload}).to_string();
    write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
}

fn stub(exchanges: Vec<Exchange>) -> (Navidrome, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("loopback stub");
    listener.set_nonblocking(true).unwrap();
    let address = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        for exchange in exchanges {
            let deadline = Instant::now() + Duration::from_secs(4);
            loop {
                match listener.accept() {
                    Ok((socket, _)) => {
                        grouped_request(socket, exchange);
                        break;
                    }
                    Err(error)
                        if error.kind() == std::io::ErrorKind::WouldBlock
                            && Instant::now() < deadline =>
                    {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(error) => panic!(
                        "expected {} before fixture deadline: {error}",
                        exchange.endpoint
                    ),
                }
            }
        }
    });
    let client = Navidrome::new(
        &format!("http://{address}"),
        "/music",
        Credentials::Key(FIXTURE_KEY.into()),
        None,
    )
    .unwrap();
    (client, server)
}

fn playlist(songs: &[&str]) -> Value {
    let entries = songs
        .iter()
        .map(|id| json!({"id": id, "title": "Fixture track"}))
        .collect::<Vec<_>>();
    json!({"playlist":{"id": PLAYLIST, "name": "The owner’s list", "songCount": entries.len(), "entry": entries}})
}

#[test]
fn resolves_real_paths_and_replaces_ordered_duplicates_and_empty_lists() {
    let duplicate = [TRACK, TRACK];
    let exchanges = vec![
        exchange("ping", &[], json!({"serverVersion":"fixture"})),
        exchange(
            "search3",
            &[("songOffset", "0")],
            json!({"searchResult3":{"song":[{"id": TRACK,"path": "/music/Tracks/aa/aaaaaaaaaaa.opus"}]}}),
        ),
        exchange("getPlaylists", &[], json!({"playlists": {"playlist": []}})),
        exchange(
            "createPlaylist",
            &[("name", "fixture-identity")],
            playlist(&[]),
        ),
        exchange(
            "updatePlaylist",
            &[
                ("playlistId", PLAYLIST),
                ("name", "The owner’s list"),
                ("comment", "fixture-identity"),
            ],
            json!({}),
        ),
        exchange("getPlaylist", &[("id", PLAYLIST)], playlist(&[])),
        Exchange {
            repeated: Some(("songId", duplicate.to_vec())),
            ..exchange(
                "createPlaylist",
                &[("playlistId", PLAYLIST)],
                playlist(&duplicate),
            )
        },
        exchange("getPlaylist", &[("id", PLAYLIST)], playlist(&duplicate)),
        exchange("getPlaylist", &[("id", PLAYLIST)], playlist(&duplicate)),
        Exchange {
            repeated: Some(("songIndexToRemove", vec!["0", "1"])),
            ..exchange("updatePlaylist", &[("playlistId", PLAYLIST)], json!({}))
        },
        exchange("getPlaylist", &[("id", PLAYLIST)], playlist(&[])),
    ];
    let (client, server) = stub(exchanges);
    assert_eq!(client.ping().unwrap().as_deref(), Some("fixture"));
    let path = "Tracks/aa/aaaaaaaaaaa.opus".to_owned();
    assert_eq!(
        client
            .resolve(std::slice::from_ref(&path))
            .unwrap()
            .get(&path)
            .map(String::as_str),
        Some(TRACK)
    );
    assert_eq!(client.find_created("fixture-identity").unwrap(), None);
    assert_eq!(
        client
            .create("The owner’s list", "fixture-identity")
            .unwrap(),
        PLAYLIST
    );
    let duplicate = duplicate.map(str::to_owned);
    client.replace(PLAYLIST, &[], &duplicate).unwrap();
    client.replace(PLAYLIST, &duplicate, &[]).unwrap();
    server.join().unwrap();
}

#[test]
fn rejects_ambiguous_path_and_preflight_playlist_changes() {
    let exchanges = vec![
        exchange(
            "search3",
            &[],
            json!({"searchResult3":{"song":[
                {"id":"first","path":"/music/track.opus"}, {"id":"second","path":"/music/track.opus"}
            ]}}),
        ),
        exchange(
            "getPlaylist",
            &[("id", PLAYLIST)],
            playlist(&["owner-just-added-this"]),
        ),
    ];
    let (client, server) = stub(exchanges);
    assert_eq!(
        client.resolve(&["track.opus".into()]),
        Err(Error::NavidromeConflict)
    );
    assert_eq!(
        client.replace(PLAYLIST, &[], &[TRACK.into()]),
        Err(Error::NavidromeChanged)
    );
    server.join().unwrap();
}
