//! A short fingerprint of each part of a song: whether two copies are the
//! same, and where not, without either being sent whole.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{Debug, Write};

use effect_chains::Owner as Chain;
use item::ItemId;
use project::{ProjectState, lanes::Owner};
use track::TrackId;

/// A part of a song with a fingerprint of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Part {
    /// A track with its strip, items, effects, takes and automation.
    Track(TrackId),
    /// Everything else, and the order the tracks are in.
    Song,
}

/// A song's fingerprints, by part. Compared between copies in one version of
/// the app: another may write a part otherwise.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Digest(BTreeMap<Part, u64>);

impl Digest {
    /// The parts that aren't the same in both, one that only one of them has
    /// too.
    #[must_use]
    pub fn differing(&self, other: &Digest) -> Vec<Part> {
        let parts: BTreeSet<Part> = self.0.keys().chain(other.0.keys()).copied().collect();
        parts.into_iter().filter(|part| self.0.get(part) != other.0.get(part)).collect()
    }
}

/// FNV-1a: the same number for the same words on every computer.
struct Fingerprint(u64);

impl Default for Fingerprint {
    fn default() -> Self {
        Fingerprint(0xcbf2_9ce4_8422_2325)
    }
}

impl Write for Fingerprint {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        for byte in text.bytes() {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
        }
        Ok(())
    }
}

#[derive(Default)]
struct Parts(BTreeMap<Part, Fingerprint>);

impl Parts {
    fn add(&mut self, part: Part, name: &str, value: &impl Debug) {
        write!(self.0.entry(part).or_default(), "{name}:{value:?};").expect("a fingerprint takes any text");
    }
}

/// `project`'s fingerprints.
#[must_use]
pub fn digest(project: &ProjectState) -> Digest {
    // Taken apart with no `..`: a new part of a song is a compile error here
    // until it's in one.
    let ProjectState {
        tracks,
        items,
        tempo,
        marks,
        routing,
        mixer,
        effects,
        automation,
        compings,
        recording,
        groups,
        snapshots,
        timebases,
        editing,
        fixtures,
        patch,
        show,
        track_marks,
        points_of_interest,
        mix_variants,
        comp_holds,
        key,
        chart,
        safety,
        levelers,
        automation_items,
        live_tracks,
        note_maps,
        declared,
        seek_preroll,
        midi_chase,
        song_tracks,
        comments,
        script_state,
        clip_grid,
    } = project;
    let of = |track: Option<TrackId>| track.filter(|track| tracks.get(*track).is_some()).map_or(Part::Song, Part::Track);
    let of_item = |item: ItemId| of(items.get(item).map(|item| item.track));
    let mut parts = Parts::default();
    let order: Vec<TrackId> = tracks.all().iter().map(|track| track.id).collect();
    parts.add(Part::Song, "tracks", &order);
    for track in tracks.all() {
        let part = Part::Track(track.id);
        parts.add(part, "track", track);
        parts.add(part, "strip", &(mixer.strip(track.id), mixer.look(track.id), mixer.ports(track.id)));
    }
    for item in items.all() {
        parts.add(of(Some(item.track)), "item", item);
    }
    for owned in effects.chains() {
        let part = match owned.owner {
            Chain::Track(track) | Chain::Input(track) => of(Some(track)),
            Chain::Item(item) => of_item(item),
            Chain::Master | Chain::Monitoring | Chain::Mastering => Part::Song,
        };
        parts.add(part, "effects", owned);
    }
    for envelope in automation.envelopes() {
        parts.add(of(automation::track_of(&envelope.target)), "envelope", envelope);
    }
    parts.add(Part::Song, "modes", &(automation.modes(), automation.leave_points));
    for owned in compings.all() {
        let part = match owned.owner {
            Owner::Track(track) => of(Some(track)),
            Owner::Item(item) => of_item(item),
        };
        parts.add(part, "takes", owned);
    }
    for kept in script_state.all() {
        parts.add(kept.track.map_or(Part::Song, |track| of(Some(track))), "script state", &kept);
    }
    let song: [(&str, &dyn Debug); 28] = [
        ("tempo", tempo),
        ("marks", marks),
        ("routing", routing),
        ("master", &mixer.master),
        ("mixing", &mixer.settings()),
        ("recording", recording),
        ("groups", groups),
        ("snapshots", snapshots),
        ("timebases", timebases),
        ("editing", editing),
        ("fixtures", fixtures),
        ("patch", patch),
        ("show", show),
        ("track marks", track_marks),
        ("points of interest", points_of_interest),
        ("mix variants", mix_variants),
        ("comp holds", comp_holds),
        ("key", key),
        ("chart", chart),
        ("safety", safety),
        ("levelers", levelers),
        ("automation items", automation_items),
        ("live tracks", live_tracks),
        ("note maps", note_maps),
        ("declared", declared),
        ("seeking", &(seek_preroll, midi_chase)),
        ("its own", &(song_tracks, comments)),
        ("clip grid", clip_grid),
    ];
    for (name, value) in song {
        parts.add(Part::Song, name, &value);
    }
    Digest(parts.0.into_iter().map(|(part, Fingerprint(print))| (part, print)).collect())
}
