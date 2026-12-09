//! Playlist reconciliation: shared assets, owner edits, occurrences and suspicious snapshots.

use std::{sync::Arc, time::Duration};

use music_sync_app::{App, Pacing, model::EditEntry, ports::Error};
use music_sync_core::Kind;

use super::support::{
    A, B, C, D, FixtureTarget, InMemory, Library, NoFiles, RecordEvents, app, indexed_id, subscribe,
};

#[test]
fn multiple_sources_reuse_assets_and_preserve_duplicate_occurrences() {
    let media = Arc::new(Library::default());
    let app = app(media.clone(), None);
    let first = subscribe(&app, "PLfirst");
    let second = subscribe(&app, "PLsecond");
    media.set_playlist("PLfirst", &[A, B, A], true);
    media.set_playlist("PLsecond", &[A, D], true);
    assert_eq!(app.sync(None).unwrap().status, "complete");
    let state = app.snapshot().unwrap();
    assert_eq!(state.sources[&first].effective.len(), 3);
    assert_eq!(state.sources[&second].effective.len(), 2);
    let first_entries = &state.sources[&first].effective;
    assert_ne!(first_entries[0].id, first_entries[2].id);
    assert_eq!(first_entries[0].track_id, first_entries[2].track_id);
    assert_eq!(*media.downloaded.lock().unwrap(), vec![A, B, D]);

    media.set_playlist("PLfirst", &[A, A], true);
    assert_eq!(app.sync(None).unwrap().status, "complete");
    let state = app.snapshot().unwrap();
    assert_eq!(state.sources[&first].effective.len(), 2);
    assert!(state.assets.contains_key(B));
    assert_eq!(media.downloaded.lock().unwrap().len(), 3);
}

#[test]
fn a_finished_source_is_reported_as_synced_not_as_checked_again() {
    let media = Arc::new(Library::default());
    let events = Arc::new(RecordEvents::default());
    let app = App::new(
        Arc::new(InMemory::default()),
        media.clone(),
        Arc::new(NoFiles),
        None,
        events.clone(),
        Pacing {
            minimum_interval: Duration::ZERO,
            hourly_requests: 500,
            cooldown: Duration::from_secs(60),
        },
    );
    let first = subscribe(&app, "PLfirst");
    let second = subscribe(&app, "PLsecond");
    media.set_playlist("PLfirst", &[A], true);
    media.set_playlist("PLsecond", &[B], true);
    assert_eq!(app.sync(None).unwrap().status, "complete");
    let messages = events.0.lock().unwrap();
    for (_id, playlist) in [(first, "PLfirst"), (second, "PLsecond")] {
        let checking = format!("Checking {playlist}");
        let checked: Vec<_> = messages
            .iter()
            .filter(|(_, message)| *message == checking)
            .collect();
        assert_eq!(checked.len(), 1, "{messages:?}");
        assert!(
            messages
                .iter()
                .any(|(current, message)| *message == "Synthetic playlist synced"
                    && *current > checked[0].0),
            "{messages:?}"
        );
    }
}

#[test]
fn edits_made_during_a_download_survive_the_sync() {
    let media = Arc::new(Library::default());
    let app = app(media.clone(), None);
    let first = subscribe(&app, "PLfirst");
    let second = subscribe(&app, "PLsecond");
    media.set_playlist("PLfirst", &[A], true);
    media.set_playlist("PLsecond", &[C, D], true);
    assert_eq!(app.sync(None).unwrap().status, "complete");

    media.set_playlist("PLfirst", &[A, B], true);
    let owner = app.clone();
    *media.during_download.lock().unwrap() = Some(Box::new(move || {
        owner.edit_playlist(second, &[D.into(), C.into()]).unwrap();
        owner.edit_playlist(first, &[B.into()]).unwrap();
        owner
            .edit_metadata(
                A,
                &music_sync_core::MetadataEdit {
                    title: Some("Named by the owner".into()),
                    ..music_sync_core::MetadataEdit::default()
                },
            )
            .unwrap();
    }));
    assert_eq!(app.sync(None).unwrap().status, "complete");
    assert!(media.during_download.lock().unwrap().is_none());

    let state = app.snapshot().unwrap();
    let tracks = |id: u64| {
        state.sources[&id]
            .effective
            .iter()
            .map(|entry| entry.track_id.as_str())
            .collect::<Vec<_>>()
    };
    assert_eq!(tracks(first), [B]);
    assert_eq!(tracks(second), [D, C]);
    let title = state.assets[A]
        .edits
        .as_ref()
        .and_then(|edit| edit.title.as_deref());
    assert_eq!(title, Some("Named by the owner"));
    assert!(state.assets.contains_key(B));
}

#[test]
fn client_edits_are_rebased_without_overwriting_partial_source_or_stale_index() {
    let media = Arc::new(Library::default());
    let target = Arc::new(FixtureTarget::default());
    let app = app(media.clone(), Some(target.clone()));
    let source = subscribe(&app, "PLindex");
    media.set_playlist("PLindex", &[A, B], true);

    assert_eq!(app.sync(Some(source)).unwrap().status, "partial");
    assert!(target.current.lock().unwrap().is_none());
    target
        .available
        .lock()
        .unwrap()
        .extend([A.to_owned(), B.to_owned()]);
    assert_eq!(app.sync(Some(source)).unwrap().status, "complete");
    assert_eq!(
        *target.current.lock().unwrap(),
        Some(vec![indexed_id(A), indexed_id(B)])
    );

    let local = "local-track-in-navidrome".to_owned();
    *target.current.lock().unwrap() = Some(vec![indexed_id(A), local.clone()]);
    media.set_playlist("PLindex", &[A, B, D], true);
    target.available.lock().unwrap().insert(D.to_owned());
    assert_eq!(app.sync(Some(source)).unwrap().status, "complete");
    let merged = Some(vec![indexed_id(A), local, indexed_id(D)]);
    assert_eq!(*target.current.lock().unwrap(), merged);

    assert_eq!(app.sync(Some(source)).unwrap().status, "complete");
    media.set_playlist("PLindex", &[A], false);
    assert_eq!(app.sync(Some(source)).unwrap().status, "partial");
    assert_eq!(*target.current.lock().unwrap(), merged);
    assert_eq!(target.writes.lock().unwrap().len(), 2);
    assert_eq!(*media.downloaded.lock().unwrap(), vec![A, B, D]);
}

#[test]
fn exact_occurrence_ids_allow_precise_duplicate_edits_and_reject_stale_views() {
    let media = Arc::new(Library::default());
    let app = app(media.clone(), None);
    let source = subscribe(&app, "PLduplicates");
    media.set_playlist("PLduplicates", &[A, B, A], true);
    assert_eq!(app.sync(Some(source)).unwrap().status, "complete");
    let state = app.snapshot().unwrap();
    let playlist = &state.sources[&source];
    let first = &playlist.effective[0];
    let last = &playlist.effective[2];
    let changes = playlist.effective[1..]
        .iter()
        .map(|entry| EditEntry {
            id: Some(entry.id.clone()),
            track_id: entry.track_id.clone(),
        })
        .collect::<Vec<_>>();
    app.edit_playlist_exact(source, playlist.revision, changes)
        .unwrap();
    assert_eq!(
        app.reset_playlist(source, Some(playlist.revision)),
        Err(Error::Conflict)
    );

    assert_eq!(app.sync(Some(source)).unwrap().status, "complete");
    let updated = app.snapshot().unwrap();
    let playlist = &updated.sources[&source];
    assert_eq!(
        playlist
            .effective
            .iter()
            .map(|entry| entry.track_id.as_str())
            .collect::<Vec<_>>(),
        vec![B, A]
    );
    assert!(!playlist.effective.iter().any(|entry| entry.id == first.id));
    assert_eq!(playlist.effective[1].id, last.id);
    assert_eq!(
        app.edit_playlist_exact(
            source,
            playlist.revision,
            vec![EditEntry {
                id: Some(last.id.clone()),
                track_id: D.to_owned()
            }]
        ),
        Err(Error::Invalid)
    );
    assert_eq!(*media.downloaded.lock().unwrap(), vec![A, B]);
}

#[test]
fn suspicious_empty_stays_blocked_until_operator_accepts_and_source_confirms() {
    let media = Arc::new(Library::default());
    let app = app(media.clone(), None);
    let source = subscribe(&app, "PLshrinks");
    media.set_playlist("PLshrinks", &[A, B], true);
    assert_eq!(app.sync(Some(source)).unwrap().status, "complete");
    media.set_playlist("PLshrinks", &[], true);
    for _ in 0..2 {
        assert_eq!(app.sync(Some(source)).unwrap().status, "partial");
        assert_eq!(app.snapshot().unwrap().sources[&source].effective.len(), 2);
    }
    let revision = app.snapshot().unwrap().sources[&source].revision;
    assert_eq!(
        app.accept_snapshot(source, Some(revision.saturating_sub(1))),
        Err(Error::Conflict)
    );
    app.accept_snapshot(source, Some(revision)).unwrap();
    assert_eq!(app.sync(Some(source)).unwrap().status, "complete");
    let state = app.snapshot().unwrap();
    assert!(state.sources[&source].effective.is_empty());
    assert_eq!(state.assets.len(), 2);
}

#[test]
fn hidden_unavailable_entries_are_kept_while_additions_and_reorders_apply() {
    let media = Arc::new(Library::default());
    let app = app(media.clone(), None);
    let id = subscribe(&app, "PLhidden");
    media.set_playlist("PLhidden", &[A, B, C], true);
    media.hide_unavailable("PLhidden", 0);
    assert_eq!(app.sync(None).unwrap().status, "complete");

    // B became unavailable and YouTube hides it; C moved to the front and D was added.
    media.set_playlist("PLhidden", &[C, D, A], true);
    media.hide_unavailable("PLhidden", 1);
    assert_eq!(app.sync(None).unwrap().status, "complete");
    let state = app.snapshot().unwrap();
    let order: Vec<_> = state.sources[&id]
        .upstream
        .iter()
        .map(|entry| entry.track_id.as_str())
        .collect();
    assert_eq!(order, [C, D, A, B]);
    assert!(media.downloaded.lock().unwrap().contains(&D.to_owned()));

    // A complete snapshot without hidden entries is removal evidence again.
    media.set_playlist("PLhidden", &[C, D, A], true);
    assert_eq!(app.sync(None).unwrap().status, "complete");
    let state = app.snapshot().unwrap();
    assert_eq!(state.sources[&id].upstream.len(), 3);
    assert!(state.assets.contains_key(B));
}

#[test]
fn a_partial_sync_names_the_source_with_a_problem_not_one_with_unavailable_tracks() {
    let media = Arc::new(Library::default());
    media
        .inspected
        .lock()
        .unwrap()
        .insert(A.to_owned(), Err(Error::Unavailable));
    let app = app(media, None);
    let broken = subscribe(&app, "PLmissingsource");
    let track = app
        .add_source(Kind::Track, &format!("https://youtu.be/{A}"), None)
        .unwrap()
        .id;
    let job = app.sync(None).unwrap();
    assert_eq!(job.status, "partial");
    assert!(
        job.message.starts_with("PLmissingsource:"),
        "{}",
        job.message
    );
    let outcomes: Vec<_> = job
        .steps
        .iter()
        .map(|step| (step.source_id, step.outcome.as_str()))
        .collect();
    assert!(outcomes.contains(&(Some(broken), "problem")));
    assert!(outcomes.contains(&(Some(track), "done")));
}
