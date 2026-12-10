//! The playlist on YouTube and on the music server: reading it and publishing to it.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

use music_sync_core::{
    playlist::{self, Entry},
    video_id,
};

use super::asset_for;
use crate::{
    App,
    model::{Published, Snapshot, Source, State},
    occurrence,
    ports::{Error, PlaylistTarget, Result},
};

impl App {
    pub(crate) fn read_remote(
        &self,
        state: &mut State,
        source: &mut Source,
        target: &dyn PlaylistTarget,
    ) -> Result<()> {
        let Some(remote_id) = source.navidrome_id.as_deref() else {
            return Ok(());
        };
        let remote = target.get(remote_id)?;
        let song_ids = remote
            .songs
            .iter()
            .map(|song| song.id.as_str())
            .collect::<Vec<_>>();
        if let Some(pending) = source.pending.take() {
            if same_songs(&pending, &song_ids) {
                source.published = pending;
            } else if !same_songs(&source.published, &song_ids) {
                source.pending = Some(pending);
                source.remote_conflict = true;
                return Err(Error::NavidromeConflict);
            }
        }
        source.remote_conflict = false;
        if !same_songs(&source.published, &song_ids) {
            let before = source
                .published
                .iter()
                .map(|p| Entry {
                    id: p.entry.id.clone(),
                    track_id: p.song_id.clone(),
                })
                .collect::<Vec<_>>();
            let tracks = song_ids
                .iter()
                .map(|id| (*id).to_owned())
                .collect::<Vec<_>>();
            let aligned = playlist::align(&before, &tracks, || occurrence("local"));
            let existing = source
                .published
                .iter()
                .map(|p| (p.entry.id.as_str(), &p.entry))
                .collect::<HashMap<_, _>>();
            let edited = aligned
                .into_iter()
                .map(|entry| {
                    existing.get(entry.id.as_str()).map_or_else(
                        || Entry {
                            id: entry.id,
                            track_id: format!("nav:{}", entry.track_id),
                        },
                        |e| (*e).clone(),
                    )
                })
                .collect::<Vec<_>>();
            for (entry, song) in edited.iter().zip(remote.songs) {
                source
                    .listed_titles
                    .insert(entry.track_id.clone(), song.title);
            }
            let previous = source
                .published
                .iter()
                .map(|item| item.entry.clone())
                .collect::<Vec<_>>();
            source.overlay = playlist::observe(&source.overlay, &previous, &edited);
            source.effective = playlist::merge(&source.upstream, &source.overlay);
            source.revision += 1;
            source.published = edited
                .into_iter()
                .zip(tracks)
                .map(|(entry, song_id)| Published { entry, song_id })
                .collect();
        }
        state.sources.insert(source.id, source.clone());
        self.store.save(state)
    }

    pub(super) fn publish(
        &self,
        state: &mut State,
        source: &mut Source,
        target: &dyn PlaylistTarget,
    ) -> Result<()> {
        self.read_remote(state, source, target)?;
        let paths = source
            .effective
            .iter()
            .filter(|entry| video_id(&entry.track_id))
            .filter_map(|entry| asset_for(state, &entry.track_id))
            .filter(|asset| self.media.present(&asset.path))
            .map(|asset| asset.path.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        let resolved = target.resolve(&paths)?;
        publishable(source, &song_mapping(source, state, &resolved))?;
        if source.navidrome_id.is_none() {
            let marker = format!("music-sync:{}", source.provider_id);
            source.pending_creation = true;
            state.sources.insert(source.id, source.clone());
            self.store.save(state)?;
            source.navidrome_id = Some(match target.find_created(&marker)? {
                Some(id) => id,
                None => target.create(source.display_name(), &marker)?,
            });
            source.pending_creation = false;
            state.sources.insert(source.id, source.clone());
            self.store.save(state)?;
            self.read_remote(state, source, target)?;
        }
        let desired = song_mapping(source, state, &resolved);
        publishable(source, &desired)?;
        let id = source.navidrome_id.clone().ok_or(Error::Storage)?;
        let before = source
            .published
            .iter()
            .map(|p| p.song_id.clone())
            .collect::<Vec<_>>();
        let after = desired
            .iter()
            .map(|p| p.song_id.clone())
            .collect::<Vec<_>>();
        if publishes_cover(target, source, &id)? {
            let cover = if source.own_cover {
                self.media.own_cover(source.id)?
            } else {
                self.media.cover(source.id)?
            };
            target.upload_cover(&id, cover)?;
            source.published_cover = source.cover_key();
        }
        if before != after {
            source.pending = Some(desired.clone());
            state.sources.insert(source.id, source.clone());
            self.store.save(state)?;
            match target.replace(&id, &before, &after) {
                Err(Error::NavidromeChanged) => {
                    source.pending = None;
                    return Err(Error::NavidromeChanged);
                }
                other => other?,
            }
        }
        source.published = desired;
        source.pending = None;
        state.sources.insert(source.id, source.clone());
        self.store.save(state)?;
        Ok(())
    }
}

/// Whether the playlist's cover goes to Navidrome now. A cover set in Navidrome itself
/// stays, unless the owner chose one here or replaced their earlier choice: the cover a
/// sync published is then replaced.
fn publishes_cover(target: &dyn PlaylistTarget, source: &Source, id: &str) -> Result<bool> {
    let key = source.cover_key();
    if key.is_none() || source.published_cover == key {
        return Ok(false);
    }
    let chosen = source.own_cover
        || source
            .published_cover
            .as_deref()
            .is_some_and(|cover| cover.starts_with("own:"));
    Ok(match source.published_cover {
        Some(_) => chosen,
        None => target.get(id)?.has_custom_cover == Some(false),
    })
}

fn song_mapping(
    source: &Source,
    state: &State,
    resolved: &BTreeMap<String, String>,
) -> Vec<Published> {
    let previously_published = source
        .published
        .iter()
        .map(|row| (&row.entry.id, &row.song_id))
        .collect::<BTreeMap<_, _>>();
    source
        .effective
        .iter()
        .filter_map(|entry| {
            let song_id = if let Some(remote) = entry.track_id.strip_prefix("nav:") {
                remote.to_owned()
            } else {
                asset_for(state, &entry.track_id)
                    .and_then(|asset| resolved.get(&asset.path))
                    .or_else(|| previously_published.get(&entry.id).copied())?
                    .clone()
            };
            Some(Published {
                entry: entry.clone(),
                song_id,
            })
        })
        .collect()
}

fn publishable(source: &Source, desired: &[Published]) -> Result<()> {
    if desired.is_empty() && !source.effective.is_empty() {
        return Err(Error::Unavailable);
    }
    Ok(())
}

fn same_songs(entries: &[Published], songs: &[&str]) -> bool {
    entries
        .iter()
        .map(|entry| entry.song_id.as_str())
        .eq(songs.iter().copied())
}

pub(super) fn reconcile_snapshot(source: &mut Source, snapshot: &Snapshot) -> Result<Vec<Entry>> {
    let track_ids: Option<Vec<&String>> = snapshot
        .tracks
        .iter()
        .map(|track| track.video_id.as_ref().filter(|id| video_id(id)))
        .collect();
    let Some(track_ids) = track_ids.filter(|_| snapshot.complete) else {
        source.suspect_snapshot = None;
        source.accept_suspect = false;
        return Err(Error::Incomplete);
    };
    let mut previous: BTreeMap<_, VecDeque<_>> = BTreeMap::new();
    for entry in &source.upstream {
        previous
            .entry(entry.track_id.clone())
            .or_default()
            .push_back(entry.id.clone());
    }
    let mut seen = BTreeSet::new();
    let mut output = Vec::new();
    for (track, track_id) in snapshot.tracks.iter().zip(track_ids) {
        let track_id = track_id.clone();
        let fallback = previous.get_mut(&track_id).and_then(VecDeque::pop_front);
        let id = track
            .occurrence_id
            .as_ref()
            .map(|id| format!("up:{}:{id}", source.provider_id))
            .or(fallback)
            .unwrap_or_else(|| occurrence("up"));
        if !seen.insert(id.clone()) {
            return Err(Error::Incomplete);
        }
        output.push(Entry { id, track_id });
    }
    if snapshot.hidden_unavailable > 0 {
        retain_missing(&source.upstream, &mut output);
    }
    let suspicious = !source.upstream.is_empty()
        && (output.is_empty()
            || (source.upstream.len() > 5 && output.len() * 2 < source.upstream.len()));
    if suspicious {
        let matches_previous = source.suspect_snapshot.as_ref().is_some_and(|old| {
            old.iter()
                .map(|entry| &entry.track_id)
                .eq(output.iter().map(|entry| &entry.track_id))
        });
        if !matches_previous {
            source.suspect_snapshot = Some(output);
            source.accept_suspect = false;
            source.revision += 1;
            return Err(Error::Incomplete);
        }
        if !source.accept_suspect {
            return Err(Error::Incomplete);
        }
    }
    Ok(output)
}

/// Keeps previously confirmed entries that a snapshot with hidden unavailable entries does not
/// list. Each one stays after the entry that preceded it before, so additions and reorders still
/// apply while missing entries are not treated as removed.
fn retain_missing(previous: &[Entry], output: &mut Vec<Entry>) {
    let listed: BTreeSet<_> = output.iter().map(|entry| entry.id.clone()).collect();
    let mut anchor: Option<String> = None;
    for entry in previous {
        if !listed.contains(&entry.id) {
            let position = anchor
                .as_ref()
                .and_then(|id| output.iter().position(|item| &item.id == id))
                .map_or(0, |index| index + 1);
            output.insert(position, entry.clone());
        }
        anchor = Some(entry.id.clone());
    }
}
