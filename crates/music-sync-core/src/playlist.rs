use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};

/// A playlist occurrence and the track that it references. Two occurrences can
/// reference the same track while remaining individually editable.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Entry {
    pub id: String,
    pub track_id: String,
}

/// Durable local edits to a source playlist.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Overlay {
    hidden: BTreeSet<String>,
    anchors: Vec<String>,
    groups: Vec<Group>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Group {
    // The boundary between two unmodified tracks in `Overlay::anchors`.
    gap: usize,
    entries: Vec<Placement>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum Placement {
    Move(String),
    Add(Entry),
}

impl Placement {
    fn id(&self) -> &str {
        match self {
            Self::Move(id) => id,
            Self::Add(entry) => &entry.id,
        }
    }
}

/// Match a client response without stable occurrence IDs against the last known
/// occurrence list. Unchanged edges preserve their occurrences. Remaining
/// identical tracks are matched in prior encounter order.
/// `next_id` must return a fresh ID that cannot collide with source IDs.
pub fn align(
    before: &[Entry],
    tracks: &[String],
    mut next_id: impl FnMut() -> String,
) -> Vec<Entry> {
    let prefix = before
        .iter()
        .zip(tracks)
        .take_while(|(entry, track)| &entry.track_id == *track)
        .count();
    let suffix = before[prefix..]
        .iter()
        .rev()
        .zip(tracks[prefix..].iter().rev())
        .take_while(|(entry, track)| &entry.track_id == *track)
        .count();

    let mut ids_by_track: HashMap<&str, VecDeque<&str>> = HashMap::new();
    for entry in &before[prefix..before.len() - suffix] {
        ids_by_track
            .entry(&entry.track_id)
            .or_default()
            .push_back(&entry.id);
    }

    let mut result = Vec::with_capacity(tracks.len());
    result.extend_from_slice(&before[..prefix]);
    result.extend(
        tracks[prefix..tracks.len() - suffix]
            .iter()
            .map(|track_id| Entry {
                id: ids_by_track
                    .get_mut(track_id.as_str())
                    .and_then(VecDeque::pop_front)
                    .map(str::to_owned)
                    .unwrap_or_else(&mut next_id),
                track_id: track_id.clone(),
            }),
    );
    result.extend_from_slice(&before[before.len() - suffix..]);
    result
}

/// Apply local edits while keeping the source order of untouched entries. A
/// missing source occurrence stays absent even if it has a local move.
pub fn merge(upstream: &[Entry], overlay: &Overlay) -> Vec<Entry> {
    let mut source = HashMap::new();
    let mut moved_ids = HashSet::new();
    for placement in overlay.groups.iter().flat_map(|group| &group.entries) {
        if let Placement::Move(id) = placement {
            moved_ids.insert(id.as_str());
        }
    }

    let mut unmodified = Vec::new();
    for entry in upstream {
        if overlay.hidden.contains(&entry.id) {
            continue;
        }
        if moved_ids.contains(entry.id.as_str()) {
            source.insert(entry.id.as_str(), entry);
        } else {
            unmodified.push(entry);
        }
    }

    let indices: HashMap<_, _> = unmodified
        .iter()
        .enumerate()
        .map(|(index, entry)| (entry.id.as_str(), index))
        .collect();
    let gaps = map_gaps(&overlay.anchors, &indices, unmodified.len());
    let mut slots = vec![Vec::new(); unmodified.len() + 1];
    for group in &overlay.groups {
        let slot = &mut slots[gaps[group.gap.min(overlay.anchors.len())]];
        slot.extend(
            group
                .entries
                .iter()
                .filter_map(|placement| match placement {
                    Placement::Move(id) => source.get(id.as_str()).copied(),
                    Placement::Add(entry) => Some(entry),
                }),
        );
    }

    let mut result = Vec::new();
    for (index, slot) in slots.into_iter().enumerate() {
        result.extend(slot.into_iter().cloned());
        result.extend(unmodified.get(index).map(|entry| (*entry).clone()));
    }
    result
}

/// Capture changes between the last confirmed publication and the current
/// client playlist. Existing occurrences in `edited` must already be aligned.
/// A newly identified occurrence is a local addition, even when it references
/// the same track as an independently hidden source occurrence.
pub fn observe(overlay: &Overlay, last_published: &[Entry], edited: &[Entry]) -> Overlay {
    if last_published == edited {
        return overlay.clone();
    }

    let published_ids: HashMap<_, _> = last_published
        .iter()
        .enumerate()
        .map(|(index, entry)| (entry.id.as_str(), index))
        .collect();
    let edited_ids: HashSet<_> = edited.iter().map(|entry| entry.id.as_str()).collect();
    let placements = overlay
        .groups
        .iter()
        .flat_map(|group| &group.entries)
        .map(|entry| (entry.id(), entry))
        .collect::<HashMap<_, _>>();

    let mut hidden = overlay.hidden.clone();
    for id in published_ids.keys() {
        if !edited_ids.contains(id) && !matches!(placements.get(id), Some(Placement::Add(_))) {
            hidden.insert((*id).to_owned());
        }
    }

    // Infer only the moves needed to explain the edited relative order. Ignoring
    // previously pinned entries keeps an edit to one of them from pinning its
    // otherwise unchanged neighbors as well.
    let unchanged = longest_ordered_subsequence(edited.iter().filter_map(|entry| {
        let id = entry.id.as_str();
        if placements.contains_key(id) {
            return None;
        }
        published_ids.get(id).map(|index| (id, *index))
    }));

    let mut anchors = Vec::new();
    let mut groups: Vec<Group> = Vec::new();
    for entry in edited {
        let id = entry.id.as_str();
        if unchanged.contains(id) {
            anchors.push(entry.id.clone());
            continue;
        }

        let placement = match placements.get(id) {
            Some(Placement::Move(_)) => Placement::Move(entry.id.clone()),
            Some(Placement::Add(_)) => Placement::Add(entry.clone()),
            None if published_ids.contains_key(id) => Placement::Move(entry.id.clone()),
            None => Placement::Add(entry.clone()),
        };
        append(&mut groups, anchors.len(), placement);
    }

    // Keep placements for occurrences that were invisible to the client during
    // this edit, e.g. a moved source entry that temporarily left the playlist.
    let new_indices: HashMap<_, _> = anchors
        .iter()
        .enumerate()
        .map(|(i, id)| (id.as_str(), i))
        .collect();
    let gaps = map_gaps(&overlay.anchors, &new_indices, anchors.len());
    for group in &overlay.groups {
        let gap = gaps[group.gap.min(overlay.anchors.len())];
        for placement in &group.entries {
            let id = placement.id();
            if !published_ids.contains_key(id) && !edited_ids.contains(id) {
                append(&mut groups, gap, placement.clone());
            }
        }
    }

    Overlay {
        hidden,
        anchors,
        groups,
    }
}

fn append(groups: &mut Vec<Group>, gap: usize, placement: Placement) {
    match groups.last_mut() {
        Some(group) if group.gap == gap => group.entries.push(placement),
        _ => groups.push(Group {
            gap,
            entries: vec![placement],
        }),
    }
}

fn map_gaps(anchors: &[String], indices: &HashMap<&str, usize>, end: usize) -> Vec<usize> {
    let mut gaps = vec![end; anchors.len() + 1];
    let mut next = end;
    for (index, anchor) in anchors.iter().enumerate().rev() {
        if let Some(position) = indices.get(anchor.as_str()) {
            next = *position;
        }
        gaps[index] = next;
    }

    // If both sides still exist but switched order upstream, prefer the left
    // anchor. Missing immediate anchors fall back to surviving neighbors.
    let mut previous = None;
    for (index, anchor) in anchors.iter().enumerate() {
        if let Some(position) = indices.get(anchor.as_str()) {
            previous = Some(position + 1);
        }
        if let Some(slot) = previous {
            gaps[index + 1] = slot;
        }
    }
    gaps
}

fn longest_ordered_subsequence<'a>(
    entries: impl Iterator<Item = (&'a str, usize)>,
) -> HashSet<&'a str> {
    let entries: Vec<_> = entries.collect();
    let mut previous = vec![None; entries.len()];
    let mut tails: Vec<usize> = Vec::new();
    for (index, (_, old_position)) in entries.iter().enumerate() {
        let place = tails.partition_point(|tail| entries[*tail].1 < *old_position);
        previous[index] = place.checked_sub(1).map(|index| tails[index]);
        if let Some(tail) = tails.get_mut(place) {
            *tail = index;
        } else {
            tails.push(index);
        }
    }

    let mut result = HashSet::new();
    let mut cursor = tails.last().copied();
    while let Some(index) = cursor {
        result.insert(entries[index].0);
        cursor = previous[index];
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries(ids: &[&str]) -> Vec<Entry> {
        ids.iter()
            .map(|id| Entry {
                id: (*id).into(),
                track_id: (*id).into(),
            })
            .collect()
    }

    #[test]
    fn client_edits_survive_source_changes_and_repeated_observations() {
        let published = entries(&["A", "B"]);
        let edited = entries(&["A", "local:C"]);
        let overlay = observe(&Overlay::default(), &published, &edited);
        let new_upstream = entries(&["A", "B", "D"]);
        let merged = merge(&new_upstream, &overlay);

        assert_eq!(merged, entries(&["A", "local:C", "D"]));
        assert_eq!(observe(&overlay, &merged, &merged), overlay);
        assert_eq!(merge(&new_upstream, &overlay), merged);
        assert_eq!(merge(&[], &overlay), entries(&["local:C"]));
    }

    #[test]
    fn moves_do_not_freeze_untouched_source_order_or_resurrect_a_source_item() {
        let published = entries(&["A", "B", "C", "D"]);
        let edited = entries(&["C", "A", "B", "D"]);
        let overlay = observe(&Overlay::default(), &published, &edited);

        assert_eq!(merge(&published, &overlay), edited);
        assert_eq!(
            merge(&entries(&["D", "B", "C", "A", "E"]), &overlay),
            entries(&["D", "B", "C", "A", "E"])
        );
        assert_eq!(
            merge(&entries(&["D", "B", "A", "E"]), &overlay),
            entries(&["D", "B", "A", "E"])
        );
        assert_eq!(
            merge(&entries(&["C", "D", "E"]), &overlay),
            entries(&["C", "D", "E"])
        );
    }

    #[test]
    fn reordering_an_existing_local_add_leaves_source_order_unpinned() {
        let upstream = entries(&["A", "B", "C"]);
        let edited = entries(&["A", "local:D", "B", "C"]);
        let overlay = observe(&Overlay::default(), &upstream, &edited);
        let moved = entries(&["A", "B", "C", "local:D"]);
        let overlay = observe(&overlay, &edited, &moved);

        assert_eq!(merge(&upstream, &overlay), moved);
        assert_eq!(
            merge(&entries(&["B", "A", "C", "E"]), &overlay),
            entries(&["B", "A", "C", "local:D", "E"])
        );
        let removed = observe(&overlay, &moved, &upstream);
        assert_eq!(
            merge(&entries(&["B", "A", "C", "E"]), &removed),
            entries(&["B", "A", "C", "E"])
        );
    }

    #[test]
    fn duplicate_client_rows_use_stable_edges_and_prior_encounter_order() {
        let mut published = entries(&["A1", "B", "A2"]);
        published[0].track_id = "A".into();
        published[2].track_id = "A".into();
        let edited = align(&published, &["B".into(), "A".into()], || {
            panic!("existing tracks")
        });
        assert_eq!(edited, [published[1].clone(), published[2].clone()]);
        assert_eq!(
            align(
                &[published[0].clone(), published[2].clone()],
                &["A".into()],
                || panic!("existing track")
            ),
            [published[0].clone()],
        );

        let overlay = observe(&Overlay::default(), &published, &edited);
        assert_eq!(merge(&published, &overlay), edited);
        let edited_again = align(&edited, &["B".into(), "A".into(), "A".into()], || {
            "local:A".into()
        });
        let overlay = observe(&overlay, &edited, &edited_again);
        assert_eq!(merge(&published, &overlay), edited_again);
        assert_eq!(merge(&[], &overlay), [edited_again[2].clone()]);
    }

    #[test]
    fn missing_neighbors_use_the_next_surviving_anchor() {
        let published = entries(&["A", "B", "C", "D"]);
        let edited = entries(&["A", "B", "local:E", "C", "D"]);
        let overlay = observe(&Overlay::default(), &published, &edited);
        assert_eq!(
            merge(&entries(&["A", "D", "F"]), &overlay),
            entries(&["A", "local:E", "D", "F"])
        );
        assert_eq!(
            merge(&entries(&["D", "F"]), &overlay),
            entries(&["local:E", "D", "F"])
        );
    }

    #[test]
    fn observes_permutations_without_flattening_source_order() {
        let published = entries(&["A", "B", "C", "D"]);
        for first in 0..4 {
            for second in 0..4 {
                for third in 0..4 {
                    for fourth in 0..4 {
                        let order = [first, second, third, fourth];
                        if order.iter().collect::<HashSet<_>>().len() != 4 {
                            continue;
                        }
                        let edited: Vec<_> = order
                            .iter()
                            .map(|&index| published[index].clone())
                            .collect();
                        let overlay = observe(&Overlay::default(), &published, &edited);
                        assert_eq!(merge(&published, &overlay), edited);
                    }
                }
            }
        }
    }
}
