//! Projects built in memory from plain values, by name, and the [`Desk`]
//! that applies a view's edits to one: what the view bench shows with no
//! engine, and what a view test starts from.
//!
//! Each fixture is the contract's own actions applied to an empty project
//! (`ProjectState::apply_all`), so a fixture can't hold anything the
//! project's rules would refuse. Pure code: no I/O, no clock, no service.
//!
//! | Name | What's in it |
//! |---|---|
//! | `empty` | nothing |
//! | `one-track` | one track, one item |
//! | `song` | a dozen tracks in two folders, items, a region per section, markers, a tempo change, lanes and a comp on the vocal, a selection |
//! | `stress` | 400 tracks, 4,000 items, a region and a marker every 16 s |
//! | `guitar`, `vocal`, `synth` | a track whose effects are a signal chain: a rig in pedal, amp and rack lanes; a vocal chain with a send; a synth and its effects |
//! | `live` | one track hearing its input always, no effects yet: built live through the chain editor ([`live`]: the riff, capture and cabinet made up for it) |
//! | `midi` | one MIDI item: four bars in E♭, a chord a bar under a melody, a CC 1 swell (the MIDI editor's) |
//!
//! Adding one: a function returning [`built`]`(name, &actions, timeline)`,
//! a line in [`named`] and its name in [`NAMES`].

pub mod chains;
pub mod charts;
mod desk;
pub mod golden;
pub mod lighting;
pub mod live;
pub mod midi;

pub use desk::{Desk, RATE, Sent, desk_clock};

use audio_item::AudioItem;
use comping::{Area, CompId, CompingAction, Lane, LaneId};
use item::{Item, ItemAction, ItemId};
use marker::{MarkId, Marker, MarkerAction, Region};
use project::lanes::{LaneAction, Owner};
use project::{ProjectAction, ProjectState};
use tempo_map::{TempoAction, TempoPoint};
use timeline::{Pick, Timeline, TimelineAction};
use track::{Track, TrackAction, TrackId};

/// A project and the timeline it opens on (selection, edit cursor, zoom).
#[derive(Debug, Clone, PartialEq)]
pub struct Fixture {
    pub name: &'static str,
    pub project: ProjectState,
    pub timeline: Timeline,
    /// Everyone else here, and what each is doing (none but for `people`).
    pub people: Vec<timeline_view_model::people::Someone>,
}

/// Every fixture's name, in the order `view-bench --fixture` lists them.
pub const NAMES: [&str; 20] = [
    "empty",
    "one-track",
    "song",
    "automation",
    "band",
    "golden",
    "tempo-changes",
    "stress",
    "guitar",
    "vocal",
    "vocal-la2a",
    "synth",
    "live",
    "midi",
    "midi-items",
    "midi-inline",
    "lantern",
    "people",
    "harbor-lights",
    "paper-boats",
];

/// The fixture called `name`, or none.
pub fn named(name: &str) -> Option<Fixture> {
    Some(match name {
        "empty" => empty(),
        "one-track" => one_track(),
        "song" => song(),
        "automation" => automation(),
        "band" => band(),
        "golden" => golden::golden(),
        "people" => golden::people(),
        "tempo-changes" => golden::tempo_changes(),
        "stress" => stress(STRESS_TRACKS, STRESS_ITEMS_PER_TRACK),
        "guitar" => chains::guitar(),
        "vocal" => chains::vocal(),
        "vocal-la2a" => chains::vocal_la2a(),
        "synth" => chains::synth(),
        "live" => live::live(),
        "midi" => midi::midi(),
        "midi-items" => midi::midi_items(),
        "midi-inline" => midi::midi_inline(),
        "midi-dense" => midi::midi_dense(),
        "lantern" => charts::lantern(),
        "harbor-lights" => charts::harbor_lights(),
        "paper-boats" => charts::paper_boats(),
        _ => return None,
    })
}

/// `actions` applied to an empty project, as fixture `name`.
///
/// # Panics
/// When the project refuses one: a fixture is code, and a refused fixture
/// is a bug in it.
pub fn built(name: &'static str, actions: &[ProjectAction], timeline: Timeline) -> Fixture {
    let project = ProjectState::default()
        .apply_all(actions)
        .unwrap_or_else(|why| panic!("fixture {name} builds: {why}"));
    Fixture {
        name,
        project,
        timeline,
        people: Vec::new(),
    }
}

/// Nothing at all.
pub fn empty() -> Fixture {
    built("empty", &[], Timeline::default())
}

/// The one track and the one item `one-track` has.
pub mod one {
    use super::{ItemId, TrackId};
    pub const TRACK: TrackId = TrackId(1);
    pub const ITEM: ItemId = ItemId(1);
}

/// One track, "Guitar", with one four-second item at one second.
pub fn one_track() -> Fixture {
    built(
        "one-track",
        &[
            TrackAction::AddTrack {
                track: Track::new(one::TRACK, "Guitar"),
            }
            .into(),
            ItemAction::AddItem {
                item: AudioItem::new("media/Guitar DI.wav").item(one::ITEM, one::TRACK, 1.0, 4.0),
            }
            .into(),
        ],
        Timeline::default(),
    )
}

/// The names `song` gives its tracks, items, lanes and comp, for tests.
pub mod song {
    use super::{CompId, ItemId, LaneId, TrackId};
    pub const DRUMS: TrackId = TrackId(1);
    pub const KICK: TrackId = TrackId(2);
    pub const SNARE: TrackId = TrackId(3);
    pub const OVERHEADS: TrackId = TrackId(4);
    pub const BASS: TrackId = TrackId(5);
    pub const GUITARS: TrackId = TrackId(6);
    pub const GUITAR_L: TrackId = TrackId(7);
    pub const GUITAR_R: TrackId = TrackId(8);
    pub const KEYS: TrackId = TrackId(9);
    pub const VOCAL: TrackId = TrackId(10);
    pub const HARMONY: TrackId = TrackId(11);
    pub const CLICK: TrackId = TrackId(12);
    /// The bass's first item: 0 s to 8 s.
    pub const BASS_INTRO: ItemId = ItemId(501);
    /// The band's keys intro, a MIDI item (`band`).
    pub const KEYS_MIDI: ItemId = ItemId(901);
    /// The vocal's two takes, each on a lane of its own, 8 s to 24 s.
    pub const VOCAL_TAKE_1: ItemId = ItemId(1001);
    pub const VOCAL_TAKE_2: ItemId = ItemId(1002);
    pub const LANE_1: LaneId = LaneId(1);
    pub const LANE_2: LaneId = LaneId(2);
    pub const COMP: CompId = CompId(1);
    /// Its sections, in seconds at 120 bpm.
    pub const SECTIONS: [(&str, f64, f64); 6] = [
        ("Intro", 0.0, 8.0),
        ("Verse 1", 8.0, 24.0),
        ("Chorus", 24.0, 40.0),
        ("Verse 2", 40.0, 56.0),
        ("Chorus 2", 56.0, 72.0),
        ("Outro", 72.0, 80.0),
    ];
}

/// A dozen tracks (drums and guitars in folders), an item a section on
/// most, a region per section, markers, a tempo change into the outro, two
/// takes on the vocal's lanes with a comp across them, and the bass's
/// first item and the drums selected, the edit cursor at 4 s.
pub fn song() -> Fixture {
    use song::*;
    let tracks = [
        (DRUMS, "Drums", None),
        (KICK, "Kick", Some(DRUMS)),
        (SNARE, "Snare", Some(DRUMS)),
        (OVERHEADS, "Overheads", Some(DRUMS)),
        (BASS, "Bass", None),
        (GUITARS, "Guitars", None),
        (GUITAR_L, "Guitar L", Some(GUITARS)),
        (GUITAR_R, "Guitar R", Some(GUITARS)),
        (KEYS, "Keys", None),
        (VOCAL, "Vocal", None),
        (HARMONY, "Harmony", None),
        (CLICK, "Click", None),
    ];
    let mut actions: Vec<ProjectAction> = vec![TempoAction::SetSongTempo { bpm: 120.0 }.into()];
    for (id, name, parent) in tracks {
        actions.push(
            TrackAction::AddTrack {
                track: Track {
                    parent,
                    ..Track::new(id, name)
                },
            }
            .into(),
        );
    }
    // An item a section on every track that plays all through, named
    // after its media.
    let playing = [KICK, SNARE, OVERHEADS, BASS, GUITAR_L, GUITAR_R, KEYS];
    for (t, track) in playing.into_iter().enumerate() {
        let name = tracks.iter().find(|(id, _, _)| *id == track).map_or("", |(_, name, _)| *name);
        for (s, (section, start, end)) in SECTIONS.iter().enumerate() {
            // The guitars sit the intro out.
            if *section == "Intro" && matches!(track, GUITAR_L | GUITAR_R) {
                continue;
            }
            let id = if track == BASS && s == 0 {
                BASS_INTRO
            } else {
                ItemId(100 * (t as u64 + 1) + s as u64 + 10)
            };
            let media = format!("media/{name} {section}.wav");
            actions.push(
                ItemAction::AddItem {
                    item: AudioItem::new(media).item(id, track, *start, end - start),
                }
                .into(),
            );
        }
    }
    actions.push(
        ItemAction::AddItem {
            item: AudioItem::new("media/Click.wav").item(ItemId(1200), CLICK, 0.0, 80.0),
        }
        .into(),
    );
    actions.push(
        ItemAction::AddItem {
            item: AudioItem::new("media/Harmony Chorus.wav").item(ItemId(1101), HARMONY, 24.0, 16.0),
        }
        .into(),
    );
    // The vocal: two lanes, a take on each over the first verse, a comp
    // taking the first half from one and the second from the other.
    for (lane, name) in [(LANE_1, "Take 1"), (LANE_2, "Take 2")] {
        actions.push(vocal_lanes(CompingAction::AddLane {
            lane: Lane::new(lane, name),
            at: None,
        }));
    }
    for (id, lane) in [(VOCAL_TAKE_1, LANE_1), (VOCAL_TAKE_2, LANE_2)] {
        let take = AudioItem::new(format!("media/Vocal Verse take {}.wav", lane.0)).item(id, VOCAL, 8.0, 16.0);
        actions.push(
            ItemAction::AddItem {
                item: Item { lane: Some(lane), ..take },
            }
            .into(),
        );
    }
    actions.push(vocal_lanes(CompingAction::CreateComp {
        id: COMP,
        name: "Comp 1".into(),
    }));
    actions.push(vocal_lanes(CompingAction::AddCompArea {
        comp: COMP,
        area: Area::new(8.0, 16.0, LANE_1),
    }));
    actions.push(vocal_lanes(CompingAction::AddCompArea {
        comp: COMP,
        area: Area::new(16.0, 24.0, LANE_2),
    }));
    for (n, (section, start, end)) in SECTIONS.iter().enumerate() {
        actions.push(
            MarkerAction::AddRegion {
                region: Region::new(MarkId(n as u64 + 1), *start, *end, *section),
            }
            .into(),
        );
    }
    actions.push(
        MarkerAction::AddMarker {
            marker: Marker::new(MarkId(20), 23.0, "Fill"),
        }
        .into(),
    );
    actions.push(
        MarkerAction::AddMarker {
            marker: Marker::new(MarkId(21), 55.0, "Break"),
        }
        .into(),
    );
    // The outro slows down.
    actions.push(
        TempoAction::AddTempoPoint {
            point: TempoPoint::new(72.0, 100.0),
        }
        .into(),
    );

    let timeline = [
        TimelineAction::SelectItems {
            items: vec![BASS_INTRO],
            how: Pick::Only,
        },
        TimelineAction::SelectTracks {
            tracks: vec![DRUMS],
            how: Pick::Only,
        },
        TimelineAction::SetEditCursor { at: 4.0 },
        TimelineAction::ShowLanes { track: VOCAL, shown: true },
    ]
    .iter()
    .try_fold(Timeline::default(), |timeline, action| timeline.apply(action))
    .expect("the song's selection is plain values the timeline takes");
    let mut fixture = built("song", &actions, timeline);
    let colours = golden_template::prepare::family_colours(&fixture.project, &golden_template::golden());
    fixture.project = fixture.project.apply_all(&colours).expect("the template colours existing tracks");
    fixture
}

/// The song with automation in lanes: the bass's volume (a dip in the
/// second bar) and the keys' pan (left to right across the intro).
pub fn automation() -> Fixture {
    use automation::{AutomationAction, Envelope, EnvelopeId, Target};
    use curve::Point;
    let Fixture { project, timeline, .. } = song();
    let lane = |id: u64, target: Target, points: &[(f64, f64)]| {
        let mut envelope = Envelope::new(EnvelopeId(id), target);
        envelope.points = points.iter().map(|(at, value)| Point::new(*at, *value)).collect();
        envelope.visible = true;
        ProjectAction::Automation(AutomationAction::AddEnvelope { envelope })
    };
    let actions = [
        lane(1, Target::Volume(song::BASS), &[(0.0, 1.0), (2.0, 1.0), (3.0, 0.35), (4.0, 1.0)]),
        lane(2, Target::Pan(song::KEYS), &[(0.0, -0.8), (4.0, 0.8), (8.0, 0.0)]),
    ];
    let project = project
        .apply_all(&actions)
        .expect("the automation fixture's envelopes are plain values the project takes");
    // Shown: automation is hidden in a view until it's asked for (#1406).
    let timeline = timeline
        .apply(&TimelineAction::ShowAllAutomation { on: true })
        .expect("showing automation is a plain view change");
    Fixture {
        name: "automation",
        project,
        timeline,
        people: Vec::new(),
    }
}

/// The song played by a band: its keys intro a MIDI item (four bars of
/// chords, the MIDI fixture's), so the MIDI editor has something to open
/// while the drums and the mix are worked on.
pub fn band() -> Fixture {
    let Fixture { project, timeline, .. } = song();
    let keys_intro = project
        .items
        .all()
        .iter()
        .find(|item| item.track == song::KEYS && item.position == 0.0)
        .map(|item| item.id)
        .expect("the song has a keys intro");
    let actions: [ProjectAction; 2] = [
        ItemAction::RemoveItem { id: keys_intro }.into(),
        ItemAction::AddItem {
            item: midi::content().item(song::KEYS_MIDI, song::KEYS, 0.0, 8.0),
        }
        .into(),
    ];
    let project = project
        .apply_all(&actions)
        .expect("the band fixture's items are plain values the project takes");
    Fixture {
        name: "band",
        project,
        timeline,
        people: Vec::new(),
    }
}

fn vocal_lanes(action: CompingAction) -> ProjectAction {
    LaneAction {
        owner: Owner::Track(song::VOCAL),
        action,
    }
    .into()
}

/// `stress`'s size: hundreds of tracks, thousands of items.
pub const STRESS_TRACKS: u64 = 400;
pub const STRESS_ITEMS_PER_TRACK: u64 = 10;

/// `tracks` tracks (every tenth a folder holding the nine after it), each
/// with `items_per_track` four-second items every eight seconds, and a
/// region and a marker every 16 seconds.
pub fn stress(tracks: u64, items_per_track: u64) -> Fixture {
    let mut actions: Vec<ProjectAction> = Vec::with_capacity((tracks * (items_per_track + 1)) as usize + 100);
    for n in 0..tracks {
        let id = TrackId(n + 1);
        let parent = (n % 10 != 0).then(|| TrackId(n - n % 10 + 1));
        actions.push(
            TrackAction::AddTrack {
                track: Track {
                    parent,
                    ..Track::new(id, format!("Track {}", n + 1))
                },
            }
            .into(),
        );
        for i in 0..items_per_track {
            let item = ItemId(n * items_per_track + i + 1);
            let at = i as f64 * 8.0 + (n % 4) as f64;
            actions.push(
                ItemAction::AddItem {
                    item: Item::new(item, id, "audio", at, 4.0),
                }
                .into(),
            );
        }
    }
    let marks = (items_per_track as f64 * 8.0 / 16.0).ceil() as u64;
    for n in 0..marks {
        let start = n as f64 * 16.0;
        actions.push(
            MarkerAction::AddRegion {
                region: Region::new(MarkId(2 * n + 1), start, start + 16.0, format!("Part {}", n + 1)),
            }
            .into(),
        );
        actions.push(
            MarkerAction::AddMarker {
                marker: Marker::new(MarkId(2 * n + 2), start + 8.0, format!("Cue {}", n + 1)),
            }
            .into(),
        );
    }
    built("stress", &actions, Timeline::default())
}

#[cfg(test)]
mod tests;
