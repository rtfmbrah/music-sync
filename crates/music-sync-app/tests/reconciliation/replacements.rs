//! Unavailable tracks and their replacements.

use std::{sync::Arc, time::Duration};

use music_sync_app::{
    App, Pacing,
    model::{Candidate, CandidateStatus, UnavailableTrack},
    ports::Error,
};
use music_sync_core::Kind;

use super::support::{
    A, B, C, D, FixtureTarget, IgnoreEvents, InMemory, Library, NoFiles, REMOVED, app, indexed_id,
    path_for, released, song_hit, subscribe,
};

#[test]
fn unavailable_remix_needs_approval_and_never_uses_the_plain_version() {
    let media = Arc::new(Library::default());
    media
        .inspected
        .lock()
        .unwrap()
        .insert(A.to_owned(), Err(Error::Unavailable));
    let app = app(media.clone(), None);
    let source = app
        .add_source(
            Kind::Track,
            &format!("https://youtu.be/{A}"),
            Some("An example song (Test Remix)".into()),
        )
        .unwrap()
        .id;
    assert_eq!(app.sync(Some(source)).unwrap().status, "unavailable");
    let state = app.snapshot().unwrap();
    assert_eq!(state.candidates.len(), 1);
    assert_eq!(state.candidates[0].track_id, C);
    // The review groups the suggestion under the missing track and the source that holds it.
    let review = app.review().unwrap();
    assert_eq!(review.len(), 1);
    assert_eq!(review[0].track_id, A);
    assert_eq!(review[0].sources, [source]);
    assert_eq!(review[0].candidates[0].track_id, C);
    assert!(media.downloaded.lock().unwrap().is_empty());
    app.candidate_action(state.candidates[0].id, true).unwrap();
    assert_eq!(app.sync(Some(source)).unwrap().status, "complete");
    assert_eq!(
        app.snapshot().unwrap().aliases.get(A).map(String::as_str),
        Some(C)
    );
    assert_eq!(*media.downloaded.lock().unwrap(), vec![C]);
}

#[test]
fn an_unavailable_track_does_not_block_other_indexed_tracks() {
    let media = Arc::new(Library::default());
    media
        .inspected
        .lock()
        .unwrap()
        .insert(B.to_owned(), Err(Error::Unavailable));
    let navidrome = Arc::new(FixtureTarget::default());
    navidrome.available.lock().unwrap().insert(A.to_owned());
    let app = app(media.clone(), Some(navidrome.clone()));
    let source = subscribe(&app, "PLmixed");
    media.set_playlist("PLmixed", &[A, B], true);
    assert_eq!(app.sync(Some(source)).unwrap().status, "unavailable");
    assert_eq!(
        navidrome.current.lock().unwrap().as_ref().unwrap(),
        &vec![indexed_id(A)]
    );
    assert_eq!(app.snapshot().unwrap().sources[&source].effective.len(), 2);
}

#[test]
fn an_unavailable_download_is_reviewable_and_sync_moves_to_next_source() {
    let media = Arc::new(Library::default());
    media
        .download_failures
        .lock()
        .unwrap()
        .insert(A.to_owned(), Error::Unavailable);
    let app = app(media.clone(), None);
    let first = subscribe(&app, "PLfirst");
    subscribe(&app, "PLlater");
    media.set_playlist("PLfirst", &[A, B], true);
    media.set_playlist("PLlater", &[C], true);
    let job = app.sync(None).unwrap();
    assert_eq!((job.status.as_str(), job.current), ("unavailable", 2));
    assert_eq!(*media.downloaded.lock().unwrap(), vec![B, C]);
    let state = app.snapshot().unwrap();
    assert_eq!(state.sources[&first].effective.len(), 2);
    assert!(
        state
            .candidates
            .iter()
            .any(|candidate| candidate.source_track_id == A)
    );
}

#[test]
fn approved_replacement_reuses_a_cached_asset_and_maps_its_song() {
    let media = Arc::new(Library::default());
    media
        .inspected
        .lock()
        .unwrap()
        .insert(A.to_owned(), Err(Error::Unavailable));
    let navidrome = Arc::new(FixtureTarget::default());
    navidrome.available.lock().unwrap().insert(B.to_owned());
    let app = app(media.clone(), Some(navidrome.clone()));
    let track = app
        .add_source(Kind::Track, &format!("https://youtu.be/{B}"), None)
        .unwrap();
    assert_eq!(app.sync(Some(track.id)).unwrap().status, "complete");
    let source = subscribe(&app, "PLreusecandidate");
    media.set_playlist("PLreusecandidate", &[A], true);
    assert_eq!(app.sync(Some(source)).unwrap().status, "unavailable");
    let available = app.snapshot().unwrap();
    let selected = available
        .candidates
        .iter()
        .find(|candidate| candidate.track_id == B)
        .unwrap()
        .id;
    app.candidate_action(selected, true).unwrap();
    assert_eq!(app.sync(Some(source)).unwrap().status, "complete");
    assert_eq!(*media.downloaded.lock().unwrap(), vec![B]);
    assert_eq!(
        navidrome.current.lock().unwrap().as_ref().unwrap(),
        &vec![indexed_id(B)]
    );
}

#[test]
fn approving_candidate_dismisses_other_choices_for_same_source() {
    use music_sync_app::model::{Candidate, CandidateStatus};
    let store = Arc::new(InMemory::default());
    let candidate = |id, source: &str, track: &str, status| Candidate {
        id,
        source_track_id: source.into(),
        track_id: track.into(),
        title: "Synthetic".into(),
        artist: None,
        reason: "Synthetic".into(),
        status,
        duration_secs: None,
        original_duration_secs: None,
    };
    {
        let mut state = store.0.lock().unwrap();
        state.candidates = vec![
            candidate(1, A, B, CandidateStatus::Approved),
            candidate(2, A, C, CandidateStatus::Pending),
            candidate(3, D, B, CandidateStatus::Pending),
        ];
        state.aliases.insert(A.into(), B.into());
    }
    let app = App::new(
        store,
        Arc::new(Library::default()),
        Arc::new(NoFiles),
        None,
        Arc::new(IgnoreEvents),
        Pacing {
            minimum_interval: Duration::ZERO,
            hourly_requests: 500,
            cooldown: Duration::from_secs(60),
        },
    );
    app.candidate_action(2, true).unwrap();
    let state = app.snapshot().unwrap();
    assert_eq!(state.candidates[0].status, CandidateStatus::Dismissed);
    assert_eq!(state.candidates[1].status, CandidateStatus::Approved);
    assert_eq!(state.candidates[2].status, CandidateStatus::Pending);
    assert_eq!(state.aliases.get(A).map(String::as_str), Some(B));
    app.candidate_action(1, true).unwrap();
    let state = app.snapshot().unwrap();
    assert_eq!(state.candidates[0].status, CandidateStatus::Approved);
    assert_eq!(state.candidates[1].status, CandidateStatus::Dismissed);
    assert_eq!(state.candidates[2].status, CandidateStatus::Pending);
    app.candidate_action(1, false).unwrap();
    assert!(!app.snapshot().unwrap().aliases.contains_key(A));
}

#[test]
fn unavailable_tracks_are_rechecked_on_a_widening_interval_and_junk_suggestions_go() {
    let media = Arc::new(Library::default());
    let store = Arc::new(InMemory::default());
    let app = App::new(
        store.clone(),
        media.clone(),
        Arc::new(NoFiles),
        None,
        Arc::new(IgnoreEvents),
        Pacing {
            minimum_interval: Duration::ZERO,
            hourly_requests: 500,
            cooldown: Duration::from_secs(60),
        },
    );
    let id = subscribe(&app, "PLbackoff");
    media.set_playlist("PLbackoff", &[A, B], true);
    media
        .inspected
        .lock()
        .unwrap()
        .insert(A.into(), Err(Error::Unavailable));
    assert_eq!(app.sync(Some(id)).unwrap().status, "unavailable");
    let first = app.snapshot().unwrap().unavailable_tracks[A].clone();
    assert_eq!(first.checks, 1);
    let calls = app.snapshot().unwrap().request_times.len();

    // A frequent schedule only reads the playlist while the re-check is not due.
    for _ in 0..3 {
        assert_eq!(app.sync(Some(id)).unwrap().status, "unavailable");
    }
    let state = app.snapshot().unwrap();
    assert_eq!(state.request_times.len(), calls + 3);
    assert_eq!(state.unavailable_tracks[A], first);

    // An older search had kept unrelated videos; they go once the track is checked again.
    {
        let mut state = store.0.lock().unwrap();
        state
            .candidates
            .retain(|candidate| candidate.source_track_id != A);
        for (track, title) in [
            (C, "Why Do Some People Die in Their Sleep?"),
            (D, "Track aaaaaaaaaaa"),
        ] {
            let candidate = state.next_id;
            state.next_id += 1;
            state.candidates.push(Candidate {
                id: candidate,
                source_track_id: A.into(),
                track_id: track.into(),
                title: title.into(),
                artist: None,
                reason: "Candidate based on surviving metadata.".into(),
                status: CandidateStatus::Pending,
                duration_secs: None,
                original_duration_secs: None,
            });
        }
        state.unavailable_tracks.get_mut(A).unwrap().next_check = 0;
    }
    assert_eq!(app.sync(Some(id)).unwrap().status, "unavailable");
    let state = app.snapshot().unwrap();
    let kept: Vec<_> = state
        .candidates
        .iter()
        .filter(|candidate| candidate.source_track_id == A)
        .map(|candidate| candidate.track_id.as_str())
        .collect();
    assert_eq!(kept, [D]);
    assert_eq!(state.unavailable_tracks[A].checks, 2);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let wait = state.unavailable_tracks[A].next_check - now;
    assert!(wait > UnavailableTrack::delay(1) && wait <= UnavailableTrack::delay(2));
    assert_eq!(UnavailableTrack::delay(9), 7 * 24 * 3600);

    // Once everything was dismissed, a due check searches again without repeating a result.
    let pending = |app: &App| -> Vec<(u64, String)> {
        app.snapshot()
            .unwrap()
            .candidates
            .iter()
            .filter(|candidate| {
                candidate.source_track_id == A && candidate.status == CandidateStatus::Pending
            })
            .map(|candidate| (candidate.id, candidate.track_id.clone()))
            .collect()
    };
    let due = || {
        store
            .0
            .lock()
            .unwrap()
            .unavailable_tracks
            .get_mut(A)
            .unwrap()
            .next_check = 0;
    };
    for (candidate, _) in pending(&app) {
        app.candidate_action(candidate, false).unwrap();
    }
    due();
    app.sync(Some(id)).unwrap();
    let offered = pending(&app);
    assert_eq!(
        offered
            .iter()
            .map(|(_, track)| track.as_str())
            .collect::<Vec<_>>(),
        [B]
    );
    app.candidate_action(offered[0].0, false).unwrap();
    due();
    let job = app.sync(Some(id)).unwrap();
    assert!(pending(&app).is_empty());
    assert_eq!(job.status, "unavailable");
    assert_eq!(job.message, "Sync complete; unavailable tracks in 1 source");
}

#[test]
fn released_songs_come_before_videos_and_two_songs_spare_the_video_search() {
    let media = Arc::new(Library::default());
    let app = app(media.clone(), None);
    let id = subscribe(&app, "PLsongs");
    media.set_playlist("PLsongs", &[A], true);
    media
        .inspected
        .lock()
        .unwrap()
        .insert(A.into(), Err(Error::Unavailable));
    // The catalogue lists the song, a song that only shares a word, and the video search
    // fills up with one more upload.
    *media.songs.lock().unwrap() = Some(vec![
        song_hit(D, "Track aaaaaaaaaaa"),
        song_hit(C, "Another song"),
    ]);
    media
        .inspected
        .lock()
        .unwrap()
        .insert(D.into(), Ok(released(D, "Track aaaaaaaaaaa")));
    assert_eq!(app.sync(Some(id)).unwrap().status, "unavailable");
    let offered: Vec<_> = app
        .snapshot()
        .unwrap()
        .candidates
        .iter()
        .map(|candidate| {
            (
                candidate.track_id.clone(),
                candidate.artist.clone().unwrap_or_default(),
            )
        })
        .collect();
    assert_eq!(
        offered,
        [
            (D.to_owned(), "Fixture artist".to_owned()),
            (B.to_owned(), "Fixture artist".to_owned())
        ]
    );
    assert_eq!(media.video_searches.lock().unwrap().len(), 1);

    // With two released songs the plain video search is not asked at all.
    let other = subscribe(&app, "PLsongs2");
    media.set_playlist("PLsongs2", &[C], true);
    media
        .inspected
        .lock()
        .unwrap()
        .insert(C.into(), Err(Error::Unavailable));
    *media.songs.lock().unwrap() = Some(vec![
        song_hit(B, "Track ccccccccccc"),
        song_hit(D, "Track ccccccccccc"),
    ]);
    for (track, title) in [(B, "Track ccccccccccc"), (D, "Track ccccccccccc")] {
        media
            .inspected
            .lock()
            .unwrap()
            .insert(track.into(), Ok(released(track, title)));
    }
    app.sync(Some(other)).unwrap();
    let offered: Vec<_> = app
        .snapshot()
        .unwrap()
        .candidates
        .iter()
        .filter(|candidate| candidate.source_track_id == C)
        .map(|candidate| candidate.track_id.clone())
        .collect();
    assert_eq!(offered, [B, D]);
    assert_eq!(media.video_searches.lock().unwrap().len(), 1);
}

#[test]
fn a_track_without_suggestions_takes_a_replacement_chosen_by_hand() {
    let media = Arc::new(Library::default());
    let store = Arc::new(InMemory::default());
    let app = App::new(
        store.clone(),
        media.clone(),
        Arc::new(NoFiles),
        None,
        Arc::new(IgnoreEvents),
        Pacing {
            minimum_interval: Duration::ZERO,
            hourly_requests: 500,
            cooldown: Duration::from_secs(60),
        },
    );
    let id = subscribe(&app, "PLdeleted");
    media.set_playlist("PLdeleted", &[A, C], true);
    // YouTube lists a deleted video without its title, so nothing can be searched for it.
    media
        .snapshots
        .lock()
        .unwrap()
        .get_mut("PLdeleted")
        .unwrap()
        .tracks[0]
        .title = Some("[Deleted video]".into());
    for track in [A, C] {
        media
            .inspected
            .lock()
            .unwrap()
            .insert(track.into(), Err(Error::Unavailable));
    }
    assert_eq!(app.sync(Some(id)).unwrap().status, "unavailable");
    // An older search's dismissed video that cannot be the song is left out of the review.
    {
        let mut state = store.0.lock().unwrap();
        let candidate = state.allocate();
        state.candidates.insert(
            0,
            Candidate {
                id: candidate,
                source_track_id: C.into(),
                track_id: D.into(),
                title: "Why Do Some People Die in Their Sleep?".into(),
                artist: None,
                reason: "Candidate based on surviving metadata.".into(),
                status: CandidateStatus::Dismissed,
                duration_secs: None,
                original_duration_secs: None,
            },
        );
    }
    let review = app.review().unwrap();
    let deleted = review.iter().find(|group| group.track_id == A).unwrap();
    assert!(deleted.candidates.is_empty() && deleted.open());
    assert_eq!(deleted.after, None);
    let searched_after = review.iter().find(|group| group.track_id == C).unwrap();
    assert_eq!(searched_after.after.as_deref(), Some("[Deleted video]"));
    assert_eq!(deleted.sources, [id]);
    let searched = review.iter().find(|group| group.track_id == C).unwrap();
    assert_eq!(
        searched
            .candidates
            .iter()
            .map(|candidate| candidate.track_id.as_str())
            .collect::<Vec<_>>(),
        [B]
    );
    assert_eq!(searched.hidden, 1);

    assert_eq!(
        app.replace_track(A, "not a link").unwrap_err(),
        Error::Invalid
    );
    assert_eq!(
        app.replace_track(A, &format!("https://youtu.be/{A}"))
            .unwrap_err(),
        Error::Invalid
    );
    assert_eq!(
        app.replace_track(B, &format!("https://youtu.be/{D}"))
            .unwrap_err(),
        Error::NotFound
    );
    // A mistyped video ID is found out at the next sync and goes back to the review.
    let mistyped = "eeeeeeeeeee";
    media
        .inspected
        .lock()
        .unwrap()
        .insert(mistyped.into(), Err(Error::Unavailable));
    app.replace_track(A, mistyped).unwrap();
    app.sync(Some(id)).unwrap();
    let review = app.review().unwrap();
    let back = review.iter().find(|group| group.track_id == A).unwrap();
    assert!(back.candidates.is_empty() && back.open());
    // Choosing a video asks YouTube nothing: it works while YouTube is out of reach.
    media
        .inspected
        .lock()
        .unwrap()
        .insert(D.into(), Err(Error::Tool));
    let chosen = app
        .replace_track(A, &format!("https://music.youtube.com/watch?v={D}&si=x"))
        .unwrap();
    assert_eq!(
        (
            chosen.track_id.as_str(),
            chosen.title.as_str(),
            chosen.status
        ),
        (D, D, CandidateStatus::Approved)
    );
    media
        .inspected
        .lock()
        .unwrap()
        .insert(D.into(), Ok(released(D, "Chosen song")));
    // Choosing a video the search had suggested approves that suggestion instead.
    let suggested = app.replace_track(C, B).unwrap();
    assert_eq!(suggested.reason, searched.candidates[0].reason);
    assert_eq!(app.sync(Some(id)).unwrap().status, "complete");
    let state = app.snapshot().unwrap();
    assert_eq!(state.aliases.get(A).map(String::as_str), Some(D));
    assert_eq!(state.aliases.get(C).map(String::as_str), Some(B));
    let chosen = state
        .candidates
        .iter()
        .find(|c| c.source_track_id == A && c.track_id == D)
        .unwrap();
    assert_eq!(
        (chosen.title.as_str(), chosen.artist.as_deref()),
        ("Chosen song", Some("Fixture artist"))
    );
    assert!(app.review().unwrap().iter().all(|group| !group.open()));
}

#[test]
fn a_missing_track_is_searched_with_the_channel_and_length_its_playlist_lists() {
    let media = Arc::new(Library::default());
    let store = Arc::new(InMemory::default());
    let app = App::new(
        store,
        media.clone(),
        Arc::new(NoFiles),
        None,
        Arc::new(IgnoreEvents),
        Pacing {
            minimum_interval: Duration::ZERO,
            hourly_requests: 500,
            cooldown: Duration::from_secs(60),
        },
    );
    let id = subscribe(&app, "PLlisted");
    media.set_playlist("PLlisted", &[A], true);
    // The first snapshot names only the title, like playlists read before channels were kept.
    media
        .inspected
        .lock()
        .unwrap()
        .insert(A.into(), Err(Error::Unavailable));
    app.sync(Some(id)).unwrap();
    assert_eq!(*media.video_searches.lock().unwrap(), ["Track aaaaaaaaaaa"]);
    let first = app.snapshot().unwrap().candidates;
    for candidate in &first {
        app.candidate_action(candidate.id, false).unwrap();
    }

    // Once the playlist names the channel and length, the track is searched again at once.
    {
        let mut snapshots = media.snapshots.lock().unwrap();
        let listed = &mut snapshots.get_mut("PLlisted").unwrap().tracks[0];
        listed.channel = Some("Example Band - Topic".into());
        listed.duration_secs = Some(162);
    }
    app.sync(Some(id)).unwrap();
    assert_eq!(
        media
            .video_searches
            .lock()
            .unwrap()
            .last()
            .map(String::as_str),
        Some("Example Band Track aaaaaaaaaaa")
    );
    let review = app.review().unwrap();
    assert_eq!(review[0].artist.as_deref(), Some("Example Band"));
    assert_eq!(review[0].duration_secs, Some(162));

    // A search on demand runs at once; a result of another length is not the song.
    *media.songs.lock().unwrap() = Some(vec![
        song_hit(C, "Track aaaaaaaaaaa"),
        song_hit(D, "Track aaaaaaaaaaa"),
    ]);
    for (track, secs, artist) in [(C, 163, "Example Band"), (D, 240, "Example Band")] {
        let mut recording = released(track, "Track aaaaaaaaaaa");
        recording.metadata.duration_secs = Some(secs);
        recording.metadata.artist = Some(artist.into());
        media
            .inspected
            .lock()
            .unwrap()
            .insert(track.into(), Ok(recording));
    }
    for candidate in app.snapshot().unwrap().candidates {
        if candidate.status == CandidateStatus::Pending {
            app.candidate_action(candidate.id, false).unwrap();
        }
    }
    assert_eq!(app.search_replacements(A).unwrap(), 1);
    let pending: Vec<_> = app
        .snapshot()
        .unwrap()
        .candidates
        .into_iter()
        .filter(|candidate| candidate.status == CandidateStatus::Pending)
        .map(|candidate| candidate.track_id)
        .collect();
    assert_eq!(pending, [C]);
    assert_eq!(app.search_replacements(B).unwrap_err(), Error::NotFound);
}

#[test]
fn another_upload_of_a_song_in_the_library_is_not_kept_twice() {
    let media = Arc::new(Library::default());
    let app = app(media.clone(), None);
    let id = subscribe(&app, "PLdupes");
    let song = |track: &str, title: &str, secs: u32| {
        let mut recording = released(track, title);
        recording.metadata.duration_secs = Some(secs);
        Ok(recording)
    };
    let print = |seed: u32| -> Vec<u32> {
        (0..120)
            .map(|index| seed.wrapping_mul(2_654_435_761).wrapping_add(index * 7919))
            .collect()
    };
    {
        let mut inspected = media.inspected.lock().unwrap();
        inspected.insert(A.into(), song(A, "Song", 200));
        inspected.insert(B.into(), song(B, "Song (Official Audio)", 201));
        inspected.insert(C.into(), song(C, "Another song", 200));
        let mut prints = media.prints.lock().unwrap();
        prints.insert(A.into(), print(1));
        prints.insert(B.into(), print(1));
        prints.insert(C.into(), print(2));
    }
    media.set_playlist("PLdupes", &[A], true);
    app.sync(Some(id)).unwrap();

    // The playlist adds another upload of the same song and a new song.
    media.set_playlist("PLdupes", &[A, B, C], true);
    assert_eq!(app.sync(Some(id)).unwrap().status, "complete");
    let state = app.snapshot().unwrap();
    assert_eq!(state.aliases.get(B).map(String::as_str), Some(A));
    assert!(!state.assets.contains_key(B));
    assert!(state.assets.contains_key(C));
    assert!(REMOVED.lock().unwrap().contains(&path_for(B)));

    // Later syncs play the library's file for B and download nothing again.
    let downloads = media.downloaded.lock().unwrap().len();
    app.sync(Some(id)).unwrap();
    assert_eq!(media.downloaded.lock().unwrap().len(), downloads);

    // A replacement approved for a missing track can be that same upload: once known as an
    // alias, it is not downloaded on every sync.
    media
        .inspected
        .lock()
        .unwrap()
        .insert(D.into(), Err(Error::Unavailable));
    media.set_playlist("PLdupes", &[A, B, C, D], true);
    app.sync(Some(id)).unwrap();
    let suggestion = app
        .snapshot()
        .unwrap()
        .candidates
        .into_iter()
        .find(|candidate| candidate.source_track_id == D && candidate.track_id == B)
        .unwrap();
    app.candidate_action(suggestion.id, true).unwrap();
    assert_eq!(app.sync(Some(id)).unwrap().status, "complete");
    app.sync(Some(id)).unwrap();
    assert_eq!(media.downloaded.lock().unwrap().len(), downloads);
    assert_eq!(
        app.snapshot().unwrap().aliases.get(D).map(String::as_str),
        Some(A)
    );
}
