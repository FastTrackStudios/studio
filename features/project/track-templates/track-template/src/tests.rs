extern crate std;
use std::{string::{String, ToString}, vec::Vec};


use super::*;

fn k(n: u32) -> TemplateKey {
    TemplateKey(n)
}

fn t(n: u64) -> TrackId {
    TrackId(n)
}

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|word| word.to_string()).collect()
}

fn node(name: &str, parent: Option<u32>, patterns: &[&str]) -> TemplateTrack {
    TemplateTrack {
        parent: parent.map(k),
        patterns: words(patterns),
        ..TemplateTrack::new(name)
    }
}

/// A small golden template, shaped as old Studio's:
///
/// 0 Drums (container)
///   1 Drum Kit (kit, acoustic)  2 Kick  3 Snare
///   4 Electronic Kit (808, electronic)  5 Kick (only under a match)
/// 6 Bass (not "drum")  7 Bass DI  8 Bass Amp
/// 9 Vocals, sending to 10 Verb
/// 11 Guitars (gtr)
fn golden() -> TrackTemplate {
    let mut tracks = vec![
        node("Drums", None, &[]),
        node("Drum Kit", Some(0), &["kit", "acoustic"]),
        node("Kick", Some(1), &["kick", "kik", "bd"]),
        node("Snare", Some(1), &["snare", "sn"]),
        node("Electronic Kit", Some(0), &["808", "electronic"]),
        TemplateTrack {
            requires_parent_match: true,
            ..node("Kick", Some(4), &["kick"])
        },
        TemplateTrack {
            exclude: words(&["drum"]),
            ..node("Bass", None, &["bass"])
        },
        node("Bass DI", Some(6), &["di"]),
        node("Bass Amp", Some(6), &["amp"]),
        node("Vocals", None, &["vox", "vocal", "vocals"]),
        node("Verb", None, &["verb"]),
        node("Guitars", None, &["gtr", "guitar"]),
    ];
    tracks[3].look.color = Some(0x00_FF_00);
    tracks[3].strip.gain = 0.5;
    let mut gate = signal::Block::new("1", signal::BlockKind::Signal("gate".into()));
    gate.name = "Gate".into();
    gate.params.insert("1".into(), 0.75);
    tracks[3].effects = Some(signal::Chain::serial("template", vec![gate]));
    tracks[9].sends = vec![TemplateSend {
        to: k(10),
        gain: 0.25,
        pan: 0.0,
        muted: false,
        tap: Tap::PostFader,
    }];
    tracks[10].parent_send = true;
    TrackTemplate { name: "Golden".into(), tracks }
}

fn path(template: &TrackTemplate, name: &str) -> Option<Vec<u32>> {
    template.find(name).map(|path| path.iter().map(|key| key.0).collect())
}

// ── the template itself ───────────────────────────────────────────────

#[test]
fn a_template_is_checked() {
    assert_eq!(golden().check(), Ok(()));
    assert_eq!(TrackTemplate::default().check(), Err(TemplateError::Empty));
    let mut unnamed = golden();
    unnamed.tracks[2].name = " ".into();
    assert_eq!(unnamed.check(), Err(TemplateError::EmptyName { key: k(2) }));
    let mut late = golden();
    late.tracks[1].parent = Some(k(3));
    assert_eq!(late.check(), Err(TemplateError::FolderAfter { key: k(1) }));
    let mut nowhere = golden();
    nowhere.tracks[9].sends[0].to = k(40);
    assert_eq!(nowhere.check(), Err(TemplateError::NoSuchSend { key: k(9), to: k(40) }));
}

#[test]
fn display_order_is_each_folder_then_whats_in_it() {
    let order: Vec<u32> = golden().in_order().iter().map(|key| key.0).collect();
    assert_eq!(order, [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]);
}

// ── matching (monarchy's rule) ────────────────────────────────────────

#[test]
fn a_name_lands_at_its_deepest_match() {
    let golden = golden();
    assert_eq!(path(&golden, "Kick In"), Some(vec![0, 1, 2]));
    assert_eq!(path(&golden, "Snare Top"), Some(vec![0, 1, 3]));
    assert_eq!(path(&golden, "Bass DI"), Some(vec![6, 7]));
    assert_eq!(path(&golden, "Bass"), Some(vec![6]));
}

/// The old parser's own example: "808 Kick" is Electronic Kit → Kick (two
/// on the path match), not Drum Kit → Kick (one).
#[test]
fn at_equal_depth_the_path_matching_more_wins() {
    assert_eq!(path(&golden(), "808 Kick"), Some(vec![0, 4, 5]));
}

/// "John Crunch" doesn't match Drums just because Drums has no patterns.
#[test]
fn a_container_matches_only_through_its_children() {
    assert_eq!(path(&golden(), "John Crunch"), None);
    assert_eq!(path(&golden(), "Drums"), None);
}

#[test]
fn an_exclusion_stops_a_match() {
    assert_eq!(path(&golden(), "Bass Drum"), None);
}

#[test]
fn a_track_needing_its_folder_to_match_waits_for_it() {
    let mut golden = golden();
    // Take the acoustic kick away: a plain "Kick" can't reach the
    // electronic one, whose folder doesn't match it.
    golden.tracks[2].patterns = words(&["zzz"]);
    assert_eq!(path(&golden, "Kick"), None);
    assert_eq!(path(&golden, "Electronic Kick"), Some(vec![0, 4, 5]));
}

#[test]
fn top_tracks_are_tried_by_priority_and_the_first_kept() {
    let mut golden = golden();
    assert_eq!(path(&golden, "Bass Gtr"), Some(vec![6]), "the same depth: the first");
    golden.tracks[11].priority = 1;
    assert_eq!(path(&golden, "Bass Gtr"), Some(vec![11]), "higher priority first");
}

// ── landing ───────────────────────────────────────────────────────────

#[test]
fn one_fills_several_share_a_folder_none_is_unsorted() {
    let landings = land(&golden(), [(t(1), "Kick In"), (t(2), "Kick Out"), (t(3), "Snare"), (t(4), "Shaker"), (t(5), "Bass"), (t(6), "Bass DI")]);
    assert_eq!(landings, [
        (t(1), Landing::Inside(k(2))),
        (t(2), Landing::Inside(k(2))),
        (t(3), Landing::Fill(k(3))),
        (t(4), Landing::Unsorted),
        (t(5), Landing::Inside(k(6))),
        (t(6), Landing::Fill(k(7))),
    ]);
}

// ── adding and organising, run through the contracts ──────────────────

#[derive(Debug, Clone, PartialEq)]
struct Project {
    tracks: Tracks,
    mixer: Mixer,
    routing: Routing,
    effects: EffectChains,
}

impl Project {
    fn with(names: &[&str]) -> Project {
        Project {
            tracks: Tracks::from_tracks(names.iter().enumerate().map(|(n, name)| Track::new(t(n as u64 + 1), *name))),
            mixer: Mixer::default(),
            routing: Routing::default(),
            effects: EffectChains::default(),
        }
    }

    fn song(&self) -> Song<'_> {
        Song {
            tracks: &self.tracks,
            mixer: &self.mixer,
            routing: &self.routing,
            effects: &self.effects,
        }
    }

    fn run(&mut self, changes: &[Change]) {
        for change in changes {
            match change {
                Change::Track(action) => self.tracks = self.tracks.apply(action).expect("allowed"),
                Change::Mixer(action) => self.mixer = self.mixer.apply(&self.tracks, action).expect("allowed"),
                Change::Routing(action) => self.routing = self.routing.apply(&self.tracks, action).expect("allowed"),
                Change::Effects(action) => {
                    let tracks = &self.tracks;
                    self.effects = self.effects.apply(action, |owner| matches!(owner, Owner::Track(id) if tracks.get(id).is_some())).expect("allowed");
                }
            }
        }
    }

    fn named(&self, name: &str) -> TrackId {
        self.tracks.all().iter().find(|track| track.name == name).unwrap_or_else(|| panic!("no {name}")).id
    }

    /// Each track as `name` or `folder/name`, in order.
    fn outline(&self) -> Vec<String> {
        self.tracks
            .all()
            .iter()
            .map(|track| {
                let mut name = track.name.clone();
                let mut at = track.parent;
                while let Some(parent) = at {
                    let folder = self.tracks.get(parent).expect("there");
                    name = std::format!("{}/{name}", folder.name);
                    at = folder.parent;
                }
                name
            })
            .collect()
    }
}

fn counter(start: u64) -> impl FnMut() -> u64 {
    let mut next = start;
    move || {
        next += 1;
        next
    }
}

#[test]
fn insert_adds_every_track_with_its_settings_at_the_bottom() {
    let mut project = Project::with(&["Click"]);
    let mut fresh = counter(100);
    let changes = insert(&golden(), project.song(), None, &mut fresh).expect("allowed");
    project.run(&changes);
    assert_eq!(project.outline()[..5], ["Click", "Drums", "Drums/Drum Kit", "Drums/Drum Kit/Kick", "Drums/Drum Kit/Snare"]);
    assert_eq!(project.tracks.len(), 13);
    let snare = project.tracks.all()[4].id;
    assert_eq!(project.mixer.strip(snare).gain, 0.5);
    assert_eq!(project.mixer.look(snare).color, Some(0x00_FF_00));
    let gate = &project.effects.chain(Owner::Track(snare)).expect("its chain").lanes[0].blocks[0];
    assert_eq!((gate.name.as_str(), gate.params.get("1")), ("Gate", Some(&0.75)));
    assert_ne!(gate.id, "1", "a fresh block id");
    let vocals = project.named("Vocals");
    let send = project.routing.sends_from(vocals).next().expect("the template's send");
    assert_eq!((send.to_track_id(), send.gain), (Some(project.named("Verb")), 0.25));
}

#[test]
fn insert_is_refused_where_a_top_track_is_already_there() {
    let project = Project::with(&["drums"]);
    let refused = insert(&golden(), project.song(), None, &mut counter(100));
    assert_eq!(refused, Err(TemplateError::NameTaken { name: "Drums".into() }));
    // Inside a folder it's another place.
    assert!(insert(&golden(), project.song(), Some(t(1)), &mut counter(100)).is_ok());
    assert_eq!(insert(&golden(), project.song(), Some(t(9)), &mut counter(100)), Err(TemplateError::NoSuchTrack { track: t(9) }));
}

#[test]
fn organize_puts_each_track_where_its_name_lands() {
    let mut project = Project::with(&["Kick In", "Vox", "Shaker", "Kick Out", "Snare Top", "Click"]);
    let incoming: Vec<TrackId> = (1..=5).map(t).collect();
    let organized = organize(&golden(), project.song(), &incoming, &mut counter(100)).expect("allowed");
    project.run(&organized.changes);
    assert_eq!(project.outline(), [
        "Click",
        "Drums",
        "Drums/Drum Kit",
        "Drums/Drum Kit/Kick",
        "Drums/Drum Kit/Kick/Kick In",
        "Drums/Drum Kit/Kick/Kick Out",
        "Drums/Drum Kit/Snare Top",
        "Vox",
        "UNSORTED",
        "UNSORTED/Shaker",
    ]);
    // Snare Top filled Snare: it has its settings, and kept its name.
    let snare = project.named("Snare Top");
    assert_eq!(project.mixer.strip(snare).gain, 0.5);
    assert_eq!(project.effects.chain(Owner::Track(snare)).map(|chain| chain.lanes[0].blocks.len()), Some(1));
    // Verb wasn't needed, so Vocals' send to it wasn't made.
    assert!(project.routing.sends().is_empty());
}

#[test]
fn organizing_again_changes_nothing() {
    let mut project = Project::with(&["Kick In", "Vox", "Shaker", "Kick Out", "Snare Top"]);
    let all: Vec<TrackId> = project.tracks.all().iter().map(|track| track.id).collect();
    project.run(&organize(&golden(), project.song(), &all, &mut counter(100)).expect("allowed").changes);
    let once = project.clone();
    let all: Vec<TrackId> = project.tracks.all().iter().map(|track| track.id).collect();
    let again = organize(&golden(), project.song(), &all, &mut counter(200)).expect("allowed");
    assert_eq!(again.changes, [], "every folder found made, every track in its place");
    project.run(&again.changes);
    assert_eq!(project, once);
}

#[test]
fn organizing_some_leaves_the_rest_alone() {
    let mut project = Project::with(&["Kick In", "Keys", "Bass DI"]);
    let organized = organize(&golden(), project.song(), &[t(3)], &mut counter(100)).expect("allowed");
    project.run(&organized.changes);
    assert_eq!(project.outline(), ["Kick In", "Keys", "Bass", "Bass/Bass DI"]);
    assert_eq!(organize(&golden(), project.song(), &[t(9)], &mut counter(100)), Err(TemplateError::NoSuchTrack { track: t(9) }));
}

#[test]
fn an_incoming_folder_brings_whats_inside_it() {
    let mut project = Project::with(&["Overheads", "OH L", "OH R", "Snare"]);
    project.run(&[Change::Track(TrackAction::MoveTrack { id: t(2), to: 1, parent: Some(t(1)) }), Change::Track(TrackAction::MoveTrack {
        id: t(3),
        to: 2,
        parent: Some(t(1)),
    })]);
    let organized = organize(&golden(), project.song(), &[t(1), t(4)], &mut counter(100)).expect("allowed");
    project.run(&organized.changes);
    assert_eq!(project.outline(), ["Drums", "Drums/Drum Kit", "Drums/Drum Kit/Snare", "UNSORTED", "UNSORTED/Overheads", "UNSORTED/Overheads/OH L", "UNSORTED/Overheads/OH R"]);
}

#[test]
fn a_captured_template_adds_back_the_same_tracks() {
    let mut project = Project::with(&[]);
    project.run(&insert(&golden(), project.song(), None, &mut counter(100)).expect("allowed"));
    let drums = [project.named("Drums")].into();
    let captured = capture("Kit", &drums, project.song());
    assert_eq!(captured.tracks.len(), 6);
    assert_eq!(captured.tracks[3].strip.gain, 0.5);
    assert_eq!(captured.tracks[3].patterns, ["Snare"], "matched by its name");
    let mut copy = Project::with(&[]);
    copy.run(&insert(&captured, copy.song(), None, &mut counter(500)).expect("allowed"));
    let recaptured = capture("Kit", &[copy.named("Drums")].into(), copy.song());
    let without_ids = |template: &TrackTemplate| {
        let mut template = template.clone();
        for track in &mut template.tracks {
            for block in track.effects.iter_mut().flat_map(|chain| chain.lanes.iter_mut()).flat_map(|layer| layer.blocks.iter_mut()) {
                block.id = String::new();
            }
            if let Some(chain) = &mut track.effects {
                chain.name = String::new();
            }
        }
        template
    };
    assert_eq!(without_ids(&recaptured), without_ids(&captured));
}

#[test]
fn json_reads_as_written() {
    let golden = golden();
    let json = serde_json::to_string(&golden).expect("writes");
    assert_eq!(serde_json::from_str::<TrackTemplate>(&json).expect("reads"), golden);
    let short: TemplateTrack = serde_json::from_str(r#"{"name":"Kick","patterns":["kick"]}"#).expect("reads");
    assert!(short.parent_send);
    assert_eq!(short.strip, Strip::default());
}

#[test]
fn a_template_saved_before_chains_reads_its_slots_as_a_chain() {
    let old = r#"{"name": "Vox", "patterns": ["vox"], "fx": [{"id": 4, "effect": "clap:fts.eq", "name": "EQ", "params": [{"index": 2, "value": 0.5}]}, {"id": 5, "effect": "not an id", "name": "Gone"}]}"#;
    let track: TemplateTrack = serde_json::from_str(old).expect("an old template track");
    let chain = track.effects.expect("its effects");
    let [eq] = chain.lanes[0].blocks.as_slice() else { panic!("one block: {chain:?}") };
    assert_eq!((eq.name.as_str(), eq.kind.processor().to_string(), eq.params.get("2")), ("EQ", "clap:fts.eq".into(), Some(&0.5)));
    let written = serde_json::to_value(&TemplateTrack { effects: Some(chain.clone()), ..TemplateTrack::new("Vox") }).expect("JSON");
    assert!(written.get("fx").is_none() && written.get("effects").is_some(), "{written}");
    let back: TemplateTrack = serde_json::from_value(written).expect("read back");
    assert_eq!(back.effects, Some(chain));
}

#[test]
fn a_template_adds_only_the_blocks_a_track_hasnt() {
    let mut project = Project::with(&[]);
    project.run(&insert(&golden(), project.song(), None, &mut counter(100)).expect("allowed"));
    let snare = project.named("Snare");
    let template = golden().tracks[3].clone();
    let mut fresh = counter(900);
    assert_eq!(effects(template.effects.as_ref().expect("a gate"), Owner::Track(snare), &project.effects, &mut fresh), []);
}

