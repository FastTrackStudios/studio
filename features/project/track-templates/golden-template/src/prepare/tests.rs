//! Preparing the shapes of the reference sessions, each held to what old
//! Studio made of it (its `SESSION_TRACKS`, `MIX_STATE` and `SENDS_LIST`
//! with prepare on, `reference/6985ad98f/prepared/`), its guide aside; and
//! preparing twice changing nothing.

use std::collections::BTreeMap;

use audio_item::AudioItem;
use effect_chains::Owner;
use item::{Item, ItemId};
use project::{ProjectAction, ProjectState};
use routing::{Destination, Tap};
use track::{Track, TrackId};

use super::*;
use crate::golden;

/// The audio each item plays.
#[derive(Default)]
struct Ears(BTreeMap<ItemId, ItemAudio>);

impl Heard for Ears {
    fn item(&self, id: ItemId) -> Option<ItemAudio> {
        self.0.get(&id).cloned()
    }
}

const RATE: u32 = 48_000;

/// A 16 s mono item of hits: `level` peak, a hit every half second.
fn hits(level: f32) -> ItemAudio {
    let frames = 16 * RATE as usize;
    let samples = (0..frames)
        .map(|n| {
            let since = n % (RATE as usize / 2);
            level * (-(since as f32) / 2400.0).exp() * ((n as f32) * 0.0131).sin()
        })
        .collect();
    ItemAudio::whole(RATE, vec![samples])
}

/// A project of `(name, folder, audio)` tracks, folders by index, each
/// with audio given an item.
struct Session {
    state: ProjectState,
    ears: Ears,
}

impl Session {
    fn of(tracks: &[(&str, Option<usize>, Option<f32>)]) -> Session {
        let mut list = Vec::new();
        let mut items = Vec::new();
        let mut ears = Ears::default();
        for (n, (name, folder, level)) in tracks.iter().enumerate() {
            let id = TrackId(n as u64 + 1);
            list.push(Track {
                parent: folder.map(|f| TrackId(f as u64 + 1)),
                ..Track::new(id, *name)
            });
            if let Some(level) = level {
                let item = ItemId(1000 + n as u64);
                items.push(AudioItem::new(format!("Media/{name}.wav")).item(item, id, 0.0, 16.0));
                ears.0.insert(item, hits(*level));
            }
        }
        Session {
            state: ProjectState::from_parts(list, items),
            ears,
        }
    }

    fn prepare(&mut self) -> Prepared {
        let mut next = 5000;
        let mut fresh = || {
            next += 1;
            next
        };
        let prepared = prepare(&self.state, &golden(), &self.ears, &mut fresh).expect("prepared");
        self.state = self.state.apply_all(&prepared.actions).expect("its own actions run");
        prepared
    }

    fn named(&self, path: &str) -> TrackId {
        self.state
            .tracks
            .all()
            .iter()
            .find(|t| self.path(t.id) == path)
            .unwrap_or_else(|| panic!("no {path}: {:#?}", self.outline()))
            .id
    }

    fn path(&self, id: TrackId) -> String {
        let track = self.state.tracks.get(id).expect("there");
        match track.parent {
            Some(parent) => format!("{}/{}", self.path(parent), track.name),
            None => track.name.clone(),
        }
    }

    fn outline(&self) -> Vec<String> {
        self.state.tracks.all().iter().map(|t| self.path(t.id)).collect()
    }

    /// Each effect on `path`: its name, and whether it's on.
    fn fx(&self, path: &str) -> Vec<(String, bool)> {
        self.blocks(path).iter().map(|b| (b.name.clone(), !b.bypass)).collect()
    }

    /// The blocks of `path`'s chain, every layer.
    fn blocks(&self, path: &str) -> Vec<signal::Block> {
        self.state
            .effects
            .chain(Owner::Track(self.named(path)))
            .map(|chain| chain.lanes.iter().flat_map(|l| l.blocks.clone()).collect())
            .unwrap_or_default()
    }

    fn sends(&self, path: &str) -> Vec<(String, Tap, u32)> {
        self.state
            .routing
            .sends_from(self.named(path))
            .map(|s| match s.to {
                Destination::Track { track, channels } => (self.path(track), s.tap, channels.start),
                Destination::Hardware { .. } => ("hardware".into(), s.tap, 0),
            })
            .collect()
    }

    fn db(&self, path: &str) -> f64 {
        20.0 * self.state.mixer.strip(self.named(path)).gain.log10()
    }

    fn muted(&self, path: &str) -> bool {
        self.state.mixer.strip(self.named(path)).muted
    }
}

fn bypassed(names: &[&str]) -> Vec<(String, bool)> {
    names.iter().map(|n| (n.to_string(), false)).collect()
}

/// multitrack-click (and arrangements): Click, Bass, Keys.
#[test]
fn a_multitrack_is_filed_routed_and_given_its_chains() {
    let mut session = Session::of(&[("Click", None, Some(0.6)), ("Bass", None, Some(0.5)), ("Keys", None, Some(0.4))]);
    session.prepare();
    // Old Studio, its guide's tracks aside: Guide/Click (its Click Audio),
    // Bass/Bass, Keys/Keys, CLICK + GUIDE BUS, MIX BUS/INST BUS/{BASS,KEYS} BUS.
    assert_eq!(
        session.outline(),
        [
            "Bass",
            "Bass/Bass",
            "Keys",
            "Keys/Keys",
            "Guide",
            "Guide/Click",
            "CLICK + GUIDE BUS",
            "MIX BUS",
            "MIX BUS/INST BUS",
            "MIX BUS/INST BUS/BASS BUS",
            "MIX BUS/INST BUS/KEYS BUS",
        ]
    );
    assert!(session.muted("Guide/Click"), "the file's own click");
    assert_eq!(session.sends("Bass"), [("MIX BUS/INST BUS/BASS BUS".into(), Tap::PostFader, 0)]);
    assert!(!session.state.routing.parent_send(session.named("Bass")));
    assert!(session.state.routing.parent_send(session.named("Bass/Bass")));
    assert_eq!(session.sends("Guide"), [("CLICK + GUIDE BUS".into(), Tap::PostFader, 0)]);
    assert_eq!(session.fx("Bass/Bass"), bypassed(&["FTS EQ", "FTS Comp", "FTS Saturate"]));
    for path in [
        "Bass",
        "Keys",
        "MIX BUS",
        "MIX BUS/INST BUS",
        "MIX BUS/INST BUS/BASS BUS",
        "CLICK + GUIDE BUS",
    ] {
        assert_eq!(session.fx(path), bypassed(&["FTS EQ", "FTS Comp"]), "{path}");
    }
    assert_eq!(session.fx("Guide"), [], "the guide isn't mixed");
    assert_eq!(session.fx("Guide/Click"), []);
    assert_eq!(session.db("Bass/Bass"), 0.0, "nothing to stage: no DI, no drums");
    let chain = session
        .state
        .effects
        .chain(Owner::Track(session.named("Bass/Bass")))
        .expect("its chain");
    assert_eq!(chain.lanes.len(), 1, "a flat list is a chain of one layer");
    assert_eq!(chain.lanes[0].blocks[0].kind.processor().to_string(), "fts:eq");
}

/// Old Studio's scenes showed the drums, the bass or the voices of a
/// prepared song by its template's folders. The window's track views find
/// those folders too, and every folder has its icon.
#[test]
fn a_prepared_song_has_a_view_per_family_and_its_icons() {
    let mut tracks = drum_kit();
    tracks.extend([
        ("Bass", None, Some(0.5)),
        ("Elec Gtr 1", None, Some(0.4)),
        ("Elec Gtr 2", None, Some(0.4)),
        ("Piano", None, Some(0.4)),
        ("Lead Vox", None, Some(0.4)),
        ("BGV 1", None, Some(0.4)),
        ("BGV 2", None, Some(0.4)),
    ]);
    let mut session = Session::of(&tracks);
    session.prepare();
    let views = mixer_view_model::views::presets(&session.state);
    let names: Vec<&str> = views.iter().map(|view| view.name.as_str()).collect();
    assert_eq!(names, ["Overview", "Drums", "Bass", "Guitars", "Keys", "Vocals"]);
    let within = |folder: &str| {
        let folder = session.named(folder);
        let tracks = session.state.tracks.all().iter().map(|track| track.id);
        tracks
            .filter(|id| *id == folder || session.state.tracks.is_within(*id, folder))
            .collect::<Vec<_>>()
    };
    let song = timeline::Timeline::default();
    for (view, folder) in views.iter().zip(["", "Drums", "Bass", "Guitars", "Keys", "Vocals"]).skip(1) {
        assert_eq!(view.arrangement, within(folder), "{}: its tracks and no others", view.name);
        let recalled = song
            .apply(&timeline::TimelineAction::ApplyTrackView {
                layout: Some(view.clone()),
            })
            .expect("recalled");
        let strips = mixer_view_model::strips(&session.state, Some(&recalled));
        let shown = strips.iter().filter(|strip| !strip.hidden_in_mixer).count();
        assert_eq!(shown, view.mixer.len(), "{} in the mixer", view.name);
    }
    for folder in ["Drums", "Drums/Kick", "Drums/Snare", "Bass", "Guitars", "Keys", "Vocals"] {
        assert!(
            session.state.mixer.look(session.named(folder)).icon.is_some(),
            "{folder} has an icon"
        );
    }
}

#[test]
fn preparing_again_changes_nothing() {
    for shape in [
        vec![("Click", None, Some(0.6)), ("Bass", None, Some(0.5)), ("Keys", None, Some(0.4))],
        vec![("Bass DI", None, Some(0.5)), ("Bass Amp", None, Some(0.3))],
        vec![("Piano", None, Some(0.5)), ("Vox", None, Some(0.4))],
        drum_kit(),
    ] {
        let mut session = Session::of(&shape);
        session.prepare();
        let once = session.state.clone();
        let again = session.prepare();
        assert_eq!(again.actions, Vec::<ProjectAction>::new(), "{:?}", shape[0]);
        assert_eq!(session.state, once);
    }
}

/// same-name: two bass tracks share the Bass folder; the DI is staged.
#[test]
fn a_bass_di_is_staged_to_its_reference_level() {
    let mut session = Session::of(&[("Bass DI", None, Some(0.5)), ("Bass Amp", None, Some(0.3))]);
    let prepared = session.prepare();
    assert_eq!(session.outline()[..3], ["Bass", "Bass/Bass DI", "Bass/Bass Amp"]);
    let di = session.state.items.on(session.named("Bass/Bass DI")).next().expect("its item");
    let gain = AudioItem::from_data(&di.data).expect("audio").gain;
    // Its level, as old Studio heard it: the hits' peaks.
    let staging = &golden().mix.gain_staging;
    let audio = hits(0.5);
    let peaks = listen::take_peaks(&audio.source, RATE, 0.0, 16.0, 1024);
    let level = listen::level(&peaks, 1024.0 / 48_000.0, staging).expect("heard");
    assert!(
        (20.0 * gain.log10() - (-10.0 - level)).abs() < 1e-9,
        "-10 dBFS target: {}",
        prepared.notes.join("; ")
    );
    let amp = session.state.items.on(session.named("Bass/Bass Amp")).next().expect("its item");
    assert_eq!(AudioItem::from_data(&amp.data).expect("audio").gain, 1.0, "an amp isn't staged");
}

/// A bass and a kick with effects of their own keep their level: an amp fed
/// 10 dB more is another sound. One switched off, unloaded or that doesn't
/// answer to level (an EQ) is staged as ever.
#[test]
fn a_track_with_an_effect_set_for_its_level_is_not_staged() {
    let amp = || signal::Block::new("1", signal::BlockKind::Signal("bass-channel".into()));
    let block = |name: &str| signal::Block::new("1", signal::BlockKind::Signal(name.into()));
    let off = signal::Block { bypass: true, ..amp() };
    let unloaded = signal::Block { unloaded: true, ..amp() };
    let mut moving = block("eq");
    moving.params.insert("dynrange_1".into(), -6.0);
    let gains = |on: &str, effect: signal::Block| {
        let mut session = Session::of(&[
            ("Bass", None, None),
            ("Bass DI", Some(0), Some(0.5)),
            ("Drums", None, None),
            ("Kick", Some(2), None),
            ("Kick In", Some(3), Some(0.5)),
        ]);
        let owner = Owner::Track(session.named(on));
        let chain = signal::Chain::serial("Its own", vec![effect]);
        let action = effect_chains::EffectsAction {
            owner,
            action: signal::ChainAction::ReplaceChain { chain },
        };
        session.state = session.state.apply(&ProjectAction::Effects(action)).expect("its effect");
        let before = session.state.clone();
        session.prepare();
        ["Bass DI", "Kick In"].map(|name| {
            let track = before.tracks.all().iter().find(|t| t.name == name).expect("there").id;
            let item = session.state.items.on(track).next().expect("its item");
            AudioItem::from_data(&item.data).expect("audio").gain != 1.0
        })
    };
    assert_eq!(gains("Bass/Bass DI", amp()), [false, true]);
    assert_eq!(gains("Bass", amp()), [false, true], "an amp on the bass's folder");
    assert_eq!(gains("Drums/Kick/Kick In", block("comp")), [true, false]);
    assert_eq!(
        gains("Drums/Kick", block("gate")),
        [true, true],
        "a kit's folder is set for the staged level"
    );
    assert_eq!(gains("Bass/Bass DI", moving), [false, true]);
    for effect in [block("eq"), off, unloaded] {
        assert_eq!(gains("Bass/Bass DI", effect.clone()), [true, true], "{effect:?}");
    }
}

/// Waltz: Piano and Vox, and the vocal returns.
#[test]
fn a_lead_vocal_gets_its_returns() {
    let mut session = Session::of(&[("Piano", None, Some(0.5)), ("Vox", None, Some(0.4))]);
    session.prepare();
    assert_eq!(
        session.outline(),
        [
            "Keys",
            "Keys/Piano",
            "Vocals",
            "Vocals/Vox",
            "Vocals/Vox FX",
            "Vocals/Vox FX/Delay",
            "Vocals/Vox FX/Delay/Slap",
            "Vocals/Vox FX/Delay/Short",
            "Vocals/Vox FX/Delay/Long",
            "Vocals/Vox FX/Delay/Throw",
            "Vocals/Vox FX/Verb",
            "Vocals/Vox FX/Verb/Room",
            "Vocals/Vox FX/Verb/Short",
            "Vocals/Vox FX/Verb/Long",
            "Vocals/Vox FX/Verb/Moment",
            "Vocals/Vox FX/Verb/Throw",
            "Vocals/Vox FX/Wide",
            "Vocals/Vox FX/Pitch",
            "Vocals/Vox FX/Pitch/Oct+",
            "Vocals/Vox FX/Pitch/Oct-",
            "MIX BUS",
            "MIX BUS/INST BUS",
            "MIX BUS/INST BUS/KEYS BUS",
            "MIX BUS/VOX BUS",
            "MIX BUS/VOX BUS/LEAD VOX BUS",
        ]
    );
    // Old Studio's levels: Slap -6.7, Short -16.5, Long -28.6, Oct- -29.4 on;
    // the rest muted at -20.
    for (path, db, muted) in [
        ("Vocals/Vox FX/Delay/Slap", -6.7, false),
        ("Vocals/Vox FX/Delay/Short", -20.0, true),
        ("Vocals/Vox FX/Verb/Short", -16.5, false),
        ("Vocals/Vox FX/Verb/Long", -28.6, false),
        ("Vocals/Vox FX/Verb/Room", -20.0, true),
        ("Vocals/Vox FX/Pitch/Oct-", -29.4, false),
        ("Vocals/Vox FX/Wide", -20.0, true),
    ] {
        assert!((session.db(path) - db).abs() < 1e-9, "{path}: {}", session.db(path));
        assert_eq!(session.muted(path), muted, "{path}");
    }
    assert_eq!(session.sends("Vocals/Vox").len(), 12, "the lead feeds every return");
    assert_eq!(session.fx("Vocals/Vox FX/Delay/Slap"), [("FTS Delay".to_string(), true)]);
    assert_eq!(
        session.fx("Vocals/Vox FX/Wide"),
        [("FTS Unison".to_string(), true)],
        "the Unison is the rewrite's (its return muted, as the old engine's was)"
    );
    assert_eq!(
        session.sends("Vocals"),
        [("MIX BUS/VOX BUS/LEAD VOX BUS".into(), Tap::PostFader, 0)]
    );
}

fn drum_kit() -> Vec<(&'static str, Option<usize>, Option<f32>)> {
    vec![
        ("Click", None, Some(0.6)),
        ("Drums", None, None),
        ("Kick", Some(1), None),
        ("In", Some(2), Some(0.5)),
        ("Out", Some(2), Some(0.4)),
        ("Trig", Some(2), Some(0.9)),
        ("Snare", Some(1), None),
        ("Top", Some(6), Some(0.5)),
        ("Bottom", Some(6), Some(0.35)),
        ("Trig", Some(6), Some(0.9)),
        ("OH", Some(1), Some(0.2)),
    ]
}

/// drum-kit: the golden kit, its Process folder, gates keyed by triggers.
#[test]
fn a_kit_becomes_the_golden_kit() {
    let mut session = Session::of(&drum_kit());
    let prepared = session.prepare();
    let drums = session.named("Drums");
    for track in session.state.tracks.all() {
        if track.id == drums || session.state.tracks.is_within(track.id, drums) {
            assert_eq!(session.state.mixer.look(track.id).color, Some(0xef4444), "{}", track.name);
        }
    }
    std::println!("{}", prepared.notes.join("\n"));
    assert_eq!(
        session.outline(),
        [
            "Drums",
            "Drums/Kick",
            "Drums/Kick/Sum",
            "Drums/Kick/Sum/In",
            "Drums/Kick/Sum/Out",
            "Drums/Kick/Sum/Trig",
            "Drums/Kick/Sum/Sample",
            "Drums/Kick/Sub",
            "Drums/Kick/Verb",
            "Drums/Kick/Verb/Room",
            "Drums/Snare",
            "Drums/Snare/Sum",
            "Drums/Snare/Sum/Top",
            "Drums/Snare/Sum/Bottom",
            "Drums/Snare/Sum/Trig",
            "Drums/Snare/Sum/Sample",
            "Drums/Snare/Sum/Fund",
            "Drums/Snare/Verb",
            "Drums/Snare/Verb/Plate",
            "Drums/Snare/Verb/Hall",
            "Drums/Snare/Verb/Nonlin",
            "Drums/Cymbals",
            "Drums/Cymbals/OH",
            "Drums/Process",
            "Drums/Process/Compress",
            "Drums/Process/Compress/Dry",
            "Drums/Process/Compress/Tight",
            "Drums/Process/Compress/Punch",
            "Drums/Process/Compress/Smash",
            "Drums/Process/Compress/Crunch",
            "Drums/Process/FX",
            "Drums/Process/FX/Room Sim",
            "Drums/Process/FX/Verb",
            "Drums/Process/FX/Verb/Wood Room",
            "Drums/Process/FX/Verb/Music Club",
            "Drums/Process/FX/Verb/Stadium",
            "Drums/Process/FX/Verb/RMX 16",
            "Drums/Process/FX/Verb/Nonlin",
            "Drums/Process/FX/Verb/Brick Wall",
            "Drums/Process/Samples",
            "Guide",
            "Guide/Click",
            "CLICK + GUIDE BUS",
            "MIX BUS",
            "MIX BUS/INST BUS",
            "MIX BUS/INST BUS/DRUM BUS",
        ]
    );
    // The triggers key the pieces' gates and one-note tracks, pre-FX into 3/4.
    assert_eq!(
        session.sends("Drums/Kick/Sum/Trig"),
        [("Drums/Kick".into(), Tap::PreFx, 2), ("Drums/Kick/Sub".into(), Tap::PreFx, 2),]
    );
    assert!(!session.muted("Drums/Kick/Sum/Trig"), "unmuted to key");
    assert!(
        !session.state.routing.parent_send(session.named("Drums/Kick/Sum/Trig")),
        "and not heard"
    );
    assert_eq!(session.fx("Drums/Kick")[0].0, "FTS Gate");
    assert_eq!(session.fx("Drums/Kick/Sum/Trig"), [], "a trigger isn't mixed");
    // The returns: the kick's Room at -23, the snare's bank at -20, its
    // first on; Process's all muted.
    assert!((session.db("Drums/Kick/Verb/Room") + 23.0).abs() < 1e-9);
    assert!((session.db("Drums/Snare/Verb/Hall") + 20.0).abs() < 1e-9);
    assert!(!session.muted("Drums/Snare/Verb/Plate"));
    assert!(session.muted("Drums/Snare/Verb/Hall"));
    assert!(session.muted("Drums/Process/Compress/Smash"));
    assert_eq!(session.sends("Drums/Cymbals").len(), 12, "every piece feeds every Process return");
    // Staged: the kick's in to 0 dBFS, its out to -6.2.
    let gain = |path: &str| {
        let item = session.state.items.on(session.named(path)).next().expect("its item");
        20.0 * AudioItem::from_data(&item.data).expect("audio").gain.log10()
    };
    let staging = &golden().mix.gain_staging;
    let heard = |level: f32| {
        listen::level(
            &listen::take_peaks(&hits(level).source, RATE, 0.0, 16.0, 1024),
            1024.0 / 48_000.0,
            staging,
        )
        .expect("heard")
    };
    assert!((gain("Drums/Kick/Sum/In") - (0.0 - heard(0.5))).abs() < 1e-9);
    assert!((gain("Drums/Kick/Sum/Out") - (-6.2 - heard(0.4))).abs() < 1e-9);
    assert_eq!(gain("Drums/Kick/Sum/Trig"), 0.0, "a trigger isn't staged");
    // The kit's folder set to -23 LUFS at its loudest, and heard.
    assert!(session.db("Drums") < 0.0);
    assert!(prepared.notes.iter().any(|n| n.starts_with("Drums: loudest")));
}

/// A mix with its stems: filed, never mixed (old `separation_alone`).
#[test]
fn a_record_and_its_stems_are_left_unmixed() {
    let mut session = Session::of(&[
        ("drums", None, Some(0.5)),
        ("bass", None, Some(0.5)),
        ("vocals", None, Some(0.5)),
        ("other", None, Some(0.5)),
    ]);
    let prepared = session.prepare();
    assert!(prepared.notes.iter().any(|n| n.contains("left unmixed")));
    assert!(session.state.effects.chains().is_empty(), "no chains");
}

#[test]
fn an_empty_project_is_left_empty() {
    let mut session = Session::of(&[]);
    assert_eq!(session.prepare().actions, Vec::<ProjectAction>::new());
}

#[test]
fn items_without_audio_are_not_listened_to() {
    let mut session = Session::of(&[("Bass DI", None, None)]);
    let item = Item::new(ItemId(9), TrackId(1), "midi", 0.0, 4.0);
    session.state = session
        .state
        .apply(&ProjectAction::Item(item::ItemAction::AddItem { item }))
        .expect("an item");
    let prepared = session.prepare();
    assert!(
        prepared.notes.iter().any(|n| n.contains("silent, not staged")),
        "{:?}",
        prepared.notes
    );
}

/// multitrack-click's sections: Intro 0-4 s, Verse 1 4-12, Chorus 1 12-16.
fn with_sections(mut session: Session) -> Session {
    for (id, start, end, name) in [(1, 0.0, 4.0, "Intro"), (2, 4.0, 12.0, "Verse 1"), (3, 12.0, 16.0, "Chorus 1")] {
        let region = marker::Region::new(marker::MarkId(id), start, end, name);
        session.state = session
            .state
            .apply(&ProjectAction::Marker(marker::MarkerAction::AddRegion { region }))
            .expect("a region");
    }
    session
}

fn roles(session: &Session, path: &str) -> Vec<midi_conventions::Role> {
    session
        .state
        .items
        .on(session.named(path))
        .filter_map(|item| midi_conventions::Role::of(&item.data))
        .collect()
}

#[test]
fn a_song_with_sections_gets_its_guide_heard_beside_its_own_click() {
    let mut session = with_sections(Session::of(&[
        ("Click", None, Some(0.6)),
        ("Bass", None, Some(0.5)),
        ("Keys", None, Some(0.4)),
    ]));
    session.prepare();
    let outline = session.outline();
    assert_eq!(
        outline[4..10],
        [
            "Guide",
            "Guide/Click",
            "Guide/Shaker",
            "Guide/Count",
            "Guide/Guide",
            "Guide/Click Audio"
        ],
        "{outline:#?}"
    );
    assert!(session.muted("Guide/Click Audio"), "the file's own click, kept beside it");
    for path in ["Guide/Click", "Guide/Count", "Guide/Guide"] {
        assert!(!session.muted(path), "{path} heard");
        assert_eq!(
            session.blocks(path).iter().map(|b| b.name.clone()).collect::<Vec<_>>(),
            ["FTS Guide"],
            "{path}'s instrument"
        );
    }
    assert!(session.blocks("Guide/Shaker").is_empty(), "a place for a shaker loop, empty");
    use midi_conventions::Role;
    assert_eq!(
        (
            roles(&session, "Guide/Click"),
            roles(&session, "Guide/Count"),
            roles(&session, "Guide/Guide")
        ),
        (vec![Role::Click], vec![Role::Count], vec![Role::Guide])
    );
    assert!((session.db("Guide") - crate::guide::FOLDER_DB).abs() < 1e-9, "the folder at -6 dB");
    let click = session.state.items.on(session.named("Guide/Click")).next().unwrap();
    assert_eq!((click.position, click.length), (0.0, 16.0), "the song's span");
    assert_eq!(
        midi_item::MidiItem::of(click).unwrap().notes.len(),
        32,
        "a beat every half second for 16 s"
    );
}

#[test]
fn a_guide_prepared_again_is_left_as_it_is_and_regenerated_when_the_song_changes() {
    let mut session = with_sections(Session::of(&[("Click", None, Some(0.6)), ("Bass", None, Some(0.5))]));
    session.prepare();
    let once = session.state.clone();
    assert_eq!(session.prepare().actions, Vec::<ProjectAction>::new(), "prepared again: nothing");
    assert_eq!(session.state, once);
    // The chorus made a bar longer: the guide's items written again, only them.
    let chorus = session.state.marks.regions().iter().find(|r| r.name == "Chorus 1").unwrap().id;
    let longer = ProjectAction::Marker(marker::MarkerAction::SetRegionBounds {
        id: chorus,
        start: 12.0,
        end: 18.0,
    });
    session.state = session.state.apply(&longer).expect("a longer chorus");
    let mut next = 9000;
    let actions = crate::guide::regenerate(
        &session.state,
        &mut || {
            next += 1;
            next
        },
        &golden(),
        &session.ears,
    )
    .expect("regenerated");
    assert!(
        actions.iter().all(|a| matches!(a, ProjectAction::Item(_))),
        "items only: {actions:#?}"
    );
    assert_eq!(actions.len(), 6, "three items out, three in");
    session.state = session.state.apply_all(&actions).unwrap();
    let click = session.state.items.on(session.named("Guide/Click")).next().unwrap();
    assert_eq!(click.length, 18.0);
}

#[test]
fn muting_the_guide_mutes_its_generated_tracks_only() {
    let mut session = with_sections(Session::of(&[("Click", None, Some(0.6)), ("Bass", None, Some(0.5))]));
    session.prepare();
    let mute = mute_guide(&session.state, true);
    assert_eq!(mute.len(), 4, "Click, Shaker, Count and Guide");
    session.state = session.state.apply_all(&mute).unwrap();
    assert!(mute_guide(&session.state, true).is_empty(), "muted already");
    assert!(!session.muted("Guide"), "the folder itself as it was");
}

#[test]
fn a_project_without_sections_gets_no_guide() {
    let mut session = Session::of(&[("Bass", None, Some(0.5))]);
    let prepared = session.prepare();
    assert!(prepared.notes.iter().any(|n| n == "no sections: no guide"));
    assert!(!session.outline().iter().any(|p| p.starts_with("Guide")));
}

#[test]
fn family_colours_follow_the_folder_even_for_ambiguous_names() {
    let session = Session::of(&[
        ("Synths", None, None),
        ("Keys", Some(0), None),
        ("Bass", None, None),
        ("Synth", Some(2), None),
        ("Guitars", None, None),
        ("Acoustic", Some(4), None),
        ("DI", Some(5), None),
        ("Electric", Some(4), None),
        ("DI", Some(7), None),
        ("Vocals", None, None),
        ("Lead", Some(9), None),
    ]);
    let palette = golden();
    let state = session.state.apply_all(&family_colours(&session.state, &palette)).unwrap();
    for (id, color) in [(2, 0xa855f7), (4, 0xfacc15), (7, 0x22d3ee), (9, 0x3b82f6)] {
        assert_eq!(state.mixer.look(TrackId(id)).color, Some(color));
    }
    assert_eq!(state.mixer.look(TrackId(11)).color, None);
    assert!(family_colours(&state, &palette).is_empty());
}

#[test]
fn only_a_second_kit_needs_the_acoustic_wrapper() {
    let mut s = Session::of(&[
        ("Kick In", None, Some(0.5)),
        ("Snare Top", None, Some(0.5)),
        ("DRUM REF", None, Some(0.25)),
    ]);
    s.prepare();
    let paths = s.outline();
    assert!(paths.contains(&"REFERENCES/DRUM REF".to_string()), "{paths:?}");
    assert!(paths.contains(&"Drums/Kick/Sum/Sample".to_string()), "{paths:?}");
    assert!(!paths.iter().any(|p| p.contains("Drum Kit")));
    let mut both = Session::of(&[("Kick In", None, Some(0.5)), ("Electronic Kit", None, Some(0.4))]);
    both.prepare();
    assert!(both.outline().iter().any(|p| p == "Drums/Drum Kit/Kick"), "{:?}", both.outline());
}

#[test]
fn samples_lead_controls_only_the_piece_samples() {
    let mut tracks = drum_kit();
    tracks.extend([("Toms", Some(1), None), ("T1", Some(11), Some(0.5)), ("T2", Some(11), Some(0.3))]);
    let mut s = Session::of(&tracks);
    s.prepare();
    let lead = s.named("Drums/Process/Samples");
    assert!(!s.state.routing.parent_send(lead));
    let followers: Vec<_> = s
        .state
        .tracks
        .all()
        .iter()
        .filter(|t| s.state.groups.vca_leads(t.id).contains(&lead))
        .map(|t| s.path(t.id))
        .collect();
    assert_eq!(
        followers,
        [
            "Drums/Kick/Sum/Sample",
            "Drums/Snare/Sum/Sample",
            "Drums/Toms/Tom 1/Sample",
            "Drums/Toms/Tom 2/Sample"
        ]
    );
    for name in ["Kick", "Snare", "Toms", "Cymbals", "Rooms", "Process", "Sample"] {
        assert!(golden().mix.order.shut.iter().any(|n| n == name));
    }
    assert!(s.prepare().actions.is_empty());
}

#[test]
fn lead_layers_share_a_folder_and_keep_their_tracks() {
    let mut s = Session::of(&[
        ("Guitars", None, None),
        ("Electric", Some(0), None),
        ("Lead", Some(1), None),
        ("Amp", Some(2), Some(0.3)),
        ("Lead Harm", Some(1), None),
        ("Harmony", Some(4), Some(0.2)),
        ("Solo", Some(1), None),
        ("Solo DI", Some(6), Some(0.2)),
        ("Guitar FX", Some(1), None),
        ("Echo", Some(8), Some(0.2)),
    ]);
    s.prepare();
    assert_eq!(s.named("Guitars/Electric/Lead/Lead Main"), TrackId(3));
    assert_eq!(s.named("Guitars/Electric/Lead/Lead Harm"), TrackId(5));
    assert_eq!(s.named("Guitars/Electric/FX"), TrackId(9));
    assert!(s.state.mixer.look(s.named("MIX BUS")).hidden_in_arrangement);
    assert!(s.prepare().actions.is_empty());
}

#[test]
fn a_layered_piece_keeps_its_recorded_layers_in_one_sample_folder() {
    let mut s = Session::of(&[
        ("Drums", None, None),
        ("Kick", Some(0), None),
        ("Kick In", Some(1), Some(0.6)),
        ("Close Sample", Some(1), Some(0.4)),
        ("Kick Shot", Some(1), Some(0.3)),
    ]);
    s.prepare();
    let sample = s.named("Drums/Kick/Sum/Sample");
    for id in [TrackId(4), TrackId(5)] {
        assert_eq!(s.state.tracks.get(id).unwrap().parent, Some(sample));
    }
    assert!(s.prepare().actions.is_empty());
}

/// The lighting's and the patch changes' tracks go in one Utility folder,
/// below the music and the chart (#668); preparing again changes nothing,
/// and a song with no such track gets no such folder.
#[test]
fn the_tracks_that_carry_information_go_in_one_utility_folder() {
    let mut song = Session::of(&[
        ("Ignition", None, None),
        ("Looks", Some(0), None),
        ("Kick In", None, Some(0.5)),
        ("Program changes", None, None),
        ("Chart", None, None),
        ("Lead Vocal", None, Some(0.3)),
    ]);
    let mut items = song.state.items.all().to_vec();
    items.push(Item::new(ItemId(1), TrackId(2), "lighting", 0.0, 4.0));
    items.push(Item::new(ItemId(2), TrackId(4), "patch-change", 0.0, 4.0));
    song.state = ProjectState::from_parts(song.state.tracks.all().to_vec(), items);
    let prepared = song.prepare();
    assert!(!prepared.notes.iter().any(|note| note.contains("UNSORTED")), "{:?}", prepared.notes);
    let outline = song.outline();
    let at = |path: &str| {
        outline
            .iter()
            .position(|p| p == path)
            .unwrap_or_else(|| panic!("no {path}: {outline:#?}"))
    };
    assert_eq!(at("Utility/Ignition"), at("Utility") + 1);
    assert_eq!(at("Utility/Ignition/Looks"), at("Utility") + 2);
    assert_eq!(at("Utility/Program changes"), at("Utility") + 3);
    assert!(at("Chart") < at("Utility") && at("Drums") < at("Utility"), "{outline:#?}");
    for path in ["Utility", "Utility/Ignition", "Utility/Ignition/Looks", "Utility/Program changes"] {
        let id = song.named(path);
        assert!(!song.state.mixer.look(id).hidden_in_arrangement, "{path} is seen");
        assert!(song.fx(path).is_empty(), "{path} has no sound to mix");
    }
    assert_eq!(song.prepare().actions, Vec::new());

    let mut plain = Session::of(&[("Kick In", None, Some(0.5))]);
    plain.prepare();
    assert!(
        !plain
            .outline()
            .iter()
            .any(|path| path.starts_with("Utility") && !path.starts_with("UTILITY"))
    );
}

/// One made by hand later is put in the folder that's there, after what's
/// in it; a track with anything else on it stays.
#[test]
fn a_later_information_track_joins_the_utility_folder_there_is() {
    let state = ProjectState::from_parts(
        [
            Track::new(TrackId(1), "Utility"),
            Track {
                parent: Some(TrackId(1)),
                ..Track::new(TrackId(2), "Lights")
            },
            Track::new(TrackId(3), "Patches"),
            Track::new(TrackId(4), "Keys"),
        ],
        [
            Item::new(ItemId(1), TrackId(2), "lighting", 0.0, 1.0),
            Item::new(ItemId(2), TrackId(3), "patch-change", 0.0, 1.0),
            Item::new(ItemId(3), TrackId(4), "patch-change", 0.0, 1.0),
            Item::new(ItemId(4), TrackId(4), "midi", 0.0, 1.0),
        ],
    );
    let actions = utility::gather(&state, &mut || panic!("no new track"));
    let state = state.apply_all(&actions).unwrap();
    let list: Vec<(u64, Option<u64>)> = state.tracks.all().iter().map(|t| (t.id.0, t.parent.map(|p| p.0))).collect();
    assert_eq!(list, [(1, None), (2, Some(1)), (3, Some(1)), (4, None)]);
    assert!(utility::gather(&state, &mut || panic!("no new track")).is_empty());
}
