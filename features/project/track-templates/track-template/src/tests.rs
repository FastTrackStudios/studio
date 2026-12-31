extern crate std;
use std::{
    string::{String, ToString},
    vec::Vec,
};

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
    TrackTemplate {
        name: "Golden".into(),
        tracks,
        metadata: Vec::new(),
    }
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
    let landings = land(
        &golden(),
        [
            (t(1), "Kick In"),
            (t(2), "Kick Out"),
            (t(3), "Snare"),
            (t(4), "Shaker"),
            (t(5), "Bass"),
            (t(6), "Bass DI"),
        ],
    );
    assert_eq!(
        landings,
        [
            (t(1), Landing::Inside(k(2))),
            (t(2), Landing::Inside(k(2))),
            (t(3), Landing::Fill(k(3))),
            (t(4), Landing::Unsorted),
            (t(5), Landing::Inside(k(6))),
            (t(6), Landing::Fill(k(7))),
        ]
    );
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
                    self.effects = self
                        .effects
                        .apply(action, |owner| matches!(owner, Owner::Track(id) if tracks.get(id).is_some()))
                        .expect("allowed");
                }
                Change::Item(action) => panic!("no items here: {action:?}"),
            }
        }
    }

    fn named(&self, name: &str) -> TrackId {
        self.tracks
            .all()
            .iter()
            .find(|track| track.name == name)
            .unwrap_or_else(|| panic!("no {name}"))
            .id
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
    assert_eq!(
        project.outline()[..5],
        ["Click", "Drums", "Drums/Drum Kit", "Drums/Drum Kit/Kick", "Drums/Drum Kit/Snare"]
    );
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
    assert_eq!(
        insert(&golden(), project.song(), Some(t(9)), &mut counter(100)),
        Err(TemplateError::NoSuchTrack { track: t(9) })
    );
}

#[test]
fn organize_puts_each_track_where_its_name_lands() {
    let mut project = Project::with(&["Kick In", "Vox", "Shaker", "Kick Out", "Snare Top", "Click"]);
    let incoming: Vec<TrackId> = (1..=5).map(t).collect();
    let organized = organize(&golden(), project.song(), &incoming, &mut counter(100)).expect("allowed");
    project.run(&organized.changes);
    assert_eq!(
        project.outline(),
        [
            "Click",
            "Drums",
            "Drums/Drum Kit",
            "Drums/Drum Kit/Kick",
            "Drums/Drum Kit/Kick/Kick In",
            "Drums/Drum Kit/Kick/Kick Out",
            "Drums/Drum Kit/Snare Top",
            // Vocals is a group: a folder even for one track.
            "Vocals",
            "Vocals/Vox",
            "UNSORTED",
            "UNSORTED/Shaker",
        ]
    );
    // Snare Top filled Snare: it has its settings, and kept its name.
    let snare = project.named("Snare Top");
    assert_eq!(project.mixer.strip(snare).gain, 0.5);
    assert_eq!(
        project.effects.chain(Owner::Track(snare)).map(|chain| chain.lanes[0].blocks.len()),
        Some(1)
    );
    // Verb wasn't needed, so Vocals' send to it wasn't made.
    assert!(project.routing.sends().is_empty());
}

#[test]
fn organizing_again_changes_nothing() {
    let mut project = Project::with(&["Kick In", "Vox", "Shaker", "Kick Out", "Snare Top"]);
    let all: Vec<TrackId> = project.tracks.all().iter().map(|track| track.id).collect();
    project.run(
        &organize(&golden(), project.song(), &all, &mut counter(100))
            .expect("allowed")
            .changes,
    );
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
    assert_eq!(
        organize(&golden(), project.song(), &[t(9)], &mut counter(100)),
        Err(TemplateError::NoSuchTrack { track: t(9) })
    );
}

#[test]
fn an_incoming_folder_brings_whats_inside_it() {
    let mut project = Project::with(&["Overheads", "OH L", "OH R", "Snare"]);
    project.run(&[
        Change::Track(TrackAction::MoveTrack {
            id: t(2),
            to: 1,
            parent: Some(t(1)),
        }),
        Change::Track(TrackAction::MoveTrack {
            id: t(3),
            to: 2,
            parent: Some(t(1)),
        }),
    ]);
    let organized = organize(&golden(), project.song(), &[t(1), t(4)], &mut counter(100)).expect("allowed");
    project.run(&organized.changes);
    assert_eq!(
        project.outline(),
        [
            "Drums",
            "Drums/Drum Kit",
            "Drums/Drum Kit/Snare",
            "UNSORTED",
            "UNSORTED/Overheads",
            "UNSORTED/Overheads/OH L",
            "UNSORTED/Overheads/OH R"
        ]
    );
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
            for block in track
                .effects
                .iter_mut()
                .flat_map(|chain| chain.lanes.iter_mut())
                .flat_map(|layer| layer.blocks.iter_mut())
            {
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
    let [eq] = chain.lanes[0].blocks.as_slice() else {
        panic!("one block: {chain:?}")
    };
    assert_eq!(
        (eq.name.as_str(), eq.kind.processor().to_string(), eq.params.get("2")),
        ("EQ", "clap:fts.eq".into(), Some(&0.5))
    );
    let written = serde_json::to_value(&TemplateTrack {
        effects: Some(chain.clone()),
        ..TemplateTrack::new("Vox")
    })
    .expect("JSON");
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
    assert_eq!(
        effects(
            template.effects.as_ref().expect("a gate"),
            Owner::Track(snare),
            &project.effects,
            &mut fresh
        ),
        []
    );
}

// ── buses, groups, transparent tracks (the golden template's needs) ──

/// Groups routed to buses as old Studio's golden template routes them:
/// Guitars to GUITAR BUS, Guitars/Electric to ELECTRIC BUS (its child),
/// both inside MIX BUS; Strings holding a transparent Violins.
fn routed() -> TrackTemplate {
    let mut tracks = vec![
        node("Guitars", None, &["gtr", "guitar"]),
        node("Electric", Some(0), &["electric", "egtr"]),
        node("Bass", None, &["bass"]),
        node("MIX BUS", None, &[]),
        node("GUITAR BUS", Some(3), &[]),
        node("ELECTRIC BUS", Some(4), &[]),
        node("BASS BUS", Some(3), &[]),
        node("Strings", None, &["strings"]),
        TemplateTrack {
            transparent: true,
            ..node("Violins", Some(7), &[])
        },
        node("First Violin", Some(8), &["violin 1", "vln1"]),
    ];
    for track in &mut tracks[3..7] {
        track.patterns.clear();
    }
    tracks[0].routes_to = Some(k(4));
    tracks[1].routes_to = Some(k(5));
    tracks[2].routes_to = Some(k(6));
    tracks[2].look.color = Some(0xFA_CC_15);
    tracks[6].aliases = words(&["LOW BUS"]);
    TrackTemplate {
        name: "Routed".into(),
        tracks,
        metadata: Vec::new(),
    }
}

#[test]
fn a_bus_must_be_one_of_its_tracks() {
    let mut template = routed();
    template.tracks[0].routes_to = Some(k(40));
    assert_eq!(template.check(), Err(TemplateError::NoSuchBus { key: k(0), to: k(40) }));
    template.tracks[0].routes_to = Some(k(0));
    assert_eq!(template.check(), Err(TemplateError::NoSuchBus { key: k(0), to: k(0) }));
}

#[test]
fn a_lone_track_still_goes_in_its_group_folder() {
    let landings = land(&routed(), [(t(1), "Bass")]);
    assert_eq!(landings, [(t(1), Landing::Inside(k(2)))], "Bass is a group: a folder, not filled");
}

#[test]
fn the_outermost_placed_track_feeds_its_bus_and_the_bus_is_made() {
    let mut project = Project::with(&["Bass", "Electric Gtr"]);
    let organized = organize(&routed(), project.song(), &[t(1), t(2)], &mut counter(100)).expect("allowed");
    project.run(&organized.changes);
    assert_eq!(
        project.outline(),
        [
            "Guitars",
            "Guitars/Electric Gtr",
            "Bass",
            "Bass/Bass",
            "MIX BUS",
            "MIX BUS/GUITAR BUS",
            "MIX BUS/BASS BUS",
        ]
    );
    let guitars = project.named("Guitars");
    let send = |from: TrackId| project.routing.sends_from(from).map(|send| send.to_track_id()).collect::<Vec<_>>();
    assert_eq!(send(guitars), [Some(project.named("GUITAR BUS"))]);
    assert!(!project.routing.parent_send(guitars), "it feeds its bus instead");
    // Electric is inside Guitars, which feeds a bus: it feeds Guitars, and
    // ELECTRIC BUS isn't made.
    let electric = project.named("Electric Gtr");
    assert_eq!(send(electric), []);
    assert!(project.routing.parent_send(electric));
    assert!(project.tracks.all().iter().all(|track| track.name != "ELECTRIC BUS"));
    // The Bass folder feeds BASS BUS; the track in it its folder; and it took
    // the group's colour.
    let bass = project
        .tracks
        .all()
        .iter()
        .find(|track| track.name == "Bass" && track.parent.is_none())
        .expect("the folder")
        .id;
    assert_eq!(send(bass), [Some(project.named("BASS BUS"))]);
    assert_eq!(project.mixer.look(t(1)).color, Some(0xFA_CC_15));
    let sent = project.routing.sends_from(bass).next().expect("a send");
    assert_eq!((sent.gain, sent.tap), (1.0, Tap::PostFader), "post-fader, at unity");
}

#[test]
fn organizing_with_buses_again_changes_nothing() {
    let mut project = Project::with(&["Bass", "Electric Gtr", "Violin 1"]);
    let all: Vec<TrackId> = project.tracks.all().iter().map(|track| track.id).collect();
    project.run(
        &organize(&routed(), project.song(), &all, &mut counter(100))
            .expect("allowed")
            .changes,
    );
    let once = project.clone();
    let top: Vec<TrackId> = project
        .tracks
        .all()
        .iter()
        .filter(|track| track.parent.is_none())
        .map(|track| track.id)
        .collect();
    let again = organize(&routed(), project.song(), &top, &mut counter(200)).expect("allowed");
    assert_eq!(again.changes, [], "buses found made, by name");
    project.run(&again.changes);
    assert_eq!(project, once);
}

#[test]
fn a_bus_already_there_under_another_name_is_used() {
    let mut project = Project::with(&["MIX BUS", "LOW BUS", "Bass"]);
    project.run(&[Change::Track(TrackAction::MoveTrack {
        id: t(2),
        to: 1,
        parent: Some(t(1)),
    })]);
    let organized = organize(&routed(), project.song(), &[t(3)], &mut counter(100)).expect("allowed");
    project.run(&organized.changes);
    assert_eq!(project.outline(), ["Bass", "Bass/Bass", "MIX BUS", "MIX BUS/LOW BUS"]);
    let folder = project.tracks.all()[0].id;
    assert_eq!(
        project.routing.sends_from(folder).next().and_then(|send| send.to_track_id()),
        Some(t(2)),
        "into LOW BUS"
    );
    assert!(project.tracks.all().iter().all(|track| track.name != "BASS BUS"));
}

#[test]
fn a_transparent_track_makes_no_folder() {
    let mut project = Project::with(&["Violin 1"]);
    let organized = organize(&routed(), project.song(), &[t(1)], &mut counter(100)).expect("allowed");
    project.run(&organized.changes);
    assert_eq!(
        project.outline(),
        ["Strings", "Strings/Violin 1"],
        "First Violin filled, in Strings: no Violins folder"
    );
    let mut added = Project::with(&[]);
    added.run(&insert(&routed(), added.song(), None, &mut counter(100)).expect("allowed"));
    assert!(added.tracks.all().iter().all(|track| track.name != "Violins"));
    assert!(added.outline().contains(&"Strings/First Violin".to_string()));
    // Added whole, only the outermost of Guitars and Electric feeds a bus.
    let electric = added.named("Electric");
    assert!(added.routing.parent_send(electric));
    assert_eq!(added.routing.sends_from(added.named("Guitars")).count(), 1);
}

#[test]
fn json_keeps_the_vocabulary() {
    let mut template = routed();
    template.tracks[0].vocabulary.prefix = Some("GTR".into());
    template.tracks[0].vocabulary.descriptors.insert(
        "MultiMic".into(),
        vec![Descriptor {
            name: "DI".into(),
            patterns: words(&["di"]),
            exclude: Vec::new(),
        }],
    );
    template.metadata = vec![TemplateField {
        name: "Performer".into(),
        patterns: words(&["Cody"]),
        exclude: Vec::new(),
    }];
    let json = serde_json::to_string(&template).expect("writes");
    assert_eq!(serde_json::from_str::<TrackTemplate>(&json).expect("reads"), template);
    let short: TemplateTrack = serde_json::from_str(r#"{"name":"Kick"}"#).expect("reads");
    assert!(short.vocabulary.inherit_prefix, "prefixes pass on unless it says");
}

#[test]
fn a_template_track_saved_with_slots_reads_as_the_chain_it_would_save_now() {
    let mut track = serde_json::to_value(TemplateTrack::new("Vocal")).unwrap();
    // As a template saved before chains: its effects a list of slots, `fx`.
    track["fx"] = serde_json::json!([
        {"id": 1, "effect": "fts:eq", "name": "EQ", "params": [{"index": 2, "value": 0.25}]},
        {"id": 2, "effect": "fts:comp", "name": "Comp", "enabled": false},
        {"id": 3, "effect": "ReaEQ"}
    ]);
    let old: TemplateTrack = serde_json::from_value(track).expect("the old form reads");
    let chain = old.effects.clone().expect("a chain");
    let blocks: Vec<(&str, &str, bool)> = chain.lanes[0]
        .blocks
        .iter()
        .map(|b| (b.id.as_str(), b.name.as_str(), b.bypass))
        .collect();
    assert_eq!(
        blocks,
        [("1", "EQ", false), ("2", "Comp", true)],
        "the slot whose effect isn't format:id left out"
    );
    assert_eq!(chain.lanes[0].blocks[0].params.get("2"), Some(&0.25));
    let saved = serde_json::to_value(&old).unwrap();
    assert!(
        saved.get("fx").is_none() && saved.get("effects").is_some(),
        "saved as a chain: {saved}"
    );
    assert_eq!(serde_json::from_value::<TemplateTrack>(saved).unwrap(), old);
}

// ── chosen tracks filed, the rest left alone ──────────────────────────

/// `project` after filing `chosen`: every track with its folder, in order.
fn filed(project: &mut Project, chosen: &[u64]) -> Vec<(String, Option<String>)> {
    let mut next = 100;
    let chosen: Vec<TrackId> = chosen.iter().map(|n| t(*n)).collect();
    let changes = file(&golden(), project.song(), &chosen, &mut || {
        next += 1;
        next
    })
    .expect("filed");
    for change in &changes {
        match change {
            Change::Track(action) => project.tracks = project.tracks.apply(action).expect("a track change"),
            Change::Mixer(MixerAction::SetColor { .. } | MixerAction::SetIcon { .. }) => {}
            other => panic!("only tracks and looks: {other:?}"),
        }
    }
    let name = |id: TrackId| project.tracks.get(id).expect("there").name.clone();
    project
        .tracks
        .all()
        .iter()
        .map(|track| (track.name.clone(), track.parent.map(name)))
        .collect()
}

fn at(name: &str, folder: Option<&str>) -> (String, Option<String>) {
    (name.to_string(), folder.map(ToString::to_string))
}

#[test]
fn filing_a_selection_leaves_the_other_tracks_where_they_are() {
    let mut project = Project::with(&["Piano", "Kick In", "Snare Top", "Choir", "Snare"]);
    assert_eq!(
        filed(&mut project, &[2, 3]),
        [
            at("Piano", None),
            at("Drums", None),
            at("Drum Kit", Some("Drums")),
            at("Kick In", Some("Drum Kit")),
            at("Snare Top", Some("Drum Kit")),
            at("Choir", None),
            at("Snare", None),
        ]
    );
    // The folder is there now: the one left goes in it, after what's there.
    let after = filed(&mut project, &[5]);
    assert_eq!(after[5], at("Snare", Some("Drum Kit")));
    assert_eq!(after.len(), 7, "no second folder: {after:?}");
}

#[test]
fn filing_again_changes_nothing_and_a_name_that_matches_nothing_stays() {
    let mut project = Project::with(&["Whistle", "Kick", "Vocal"]);
    let once = filed(&mut project, &[1, 2, 3]);
    assert_eq!(once[0], at("Whistle", None), "matched nothing: left alone");
    let mut never = || panic!("nothing is made");
    let ids: Vec<TrackId> = project.tracks.all().iter().map(|track| track.id).collect();
    assert_eq!(file(&golden(), project.song(), &ids, &mut never), Ok(Vec::new()));
}

#[test]
fn a_folder_filed_takes_what_is_in_it_along() {
    let mut project = Project::with(&["Vocal", "Piano", "Low", "High"]);
    for id in [3, 4] {
        project.tracks = project
            .tracks
            .apply(&TrackAction::MoveTrack {
                id: t(id),
                to: id as u32 - 1,
                parent: Some(t(2)),
            })
            .expect("inside");
    }
    project.tracks = project
        .tracks
        .apply(&TrackAction::RenameTrack {
            id: t(2),
            name: "Kick".into(),
        })
        .expect("renamed");
    let after = filed(&mut project, &[2]);
    assert_eq!(
        after[1..],
        [
            at("Drums", None),
            at("Drum Kit", Some("Drums")),
            at("Kick", Some("Drum Kit")),
            at("Low", Some("Kick")),
            at("High", Some("Kick")),
        ]
    );
}

// ── the players' ears ─────────────────────────────────────────────────

const DRUMMER: Channels = Channels { start: 2, count: 2 };

/// A click only the drummer hears, through a bus of theirs on outputs 3
/// and 4, inside a folder that's heard nowhere else.
fn with_a_click() -> Project {
    let mut project = Project::with(&["Players", "Click", "Drummer"]);
    let into = |id: u64, to: u32| {
        Change::Track(TrackAction::MoveTrack {
            id: t(id),
            to,
            parent: Some(t(1)),
        })
    };
    let routing = [
        RoutingAction::SetParentSend { track: t(1), on: false },
        RoutingAction::SetParentSend { track: t(3), on: false },
        RoutingAction::SetParentSend { track: t(2), on: false },
        RoutingAction::SetOutputAudience {
            outputs: DRUMMER,
            audience: Audience::Ears,
        },
        RoutingAction::AddSend {
            send: Send {
                gain: 0.5,
                ..Send::new(SendId(1), t(3), Destination::Hardware { outputs: DRUMMER })
            },
        },
        RoutingAction::AddSend {
            send: Send::to_track(SendId(2), t(2), t(3)),
        },
        RoutingAction::SetEarsOnly { track: t(2), on: true },
    ];
    project.run(&[into(2, 1), into(3, 2)]);
    project.run(&routing.map(Change::Routing));
    project
}

#[test]
fn a_template_keeps_the_click_in_the_players_ears() {
    let project = with_a_click();
    let template = capture("Click", &[t(1)].into(), project.song());
    let saved: TrackTemplate = serde_json::from_str(&serde_json::to_string(&template).expect("JSON")).expect("read back");
    assert_eq!(saved, template);
    let mut other = Project::with(&["Band"]);
    other.run(&insert(&saved, other.song(), None, &mut counter(100)).expect("allowed"));
    let ears = other.routing.ears();
    assert_eq!((&ears.tracks[..], &ears.outputs[..]), (&[other.named("Click")][..], &[DRUMMER][..]));
    let heard = other
        .routing
        .sends_from(other.named("Drummer"))
        .next()
        .expect("the drummer's outputs");
    assert_eq!((heard.to, heard.gain), (Destination::Hardware { outputs: DRUMMER }, 0.5));
    assert_eq!(other.routing.reaches_house(&other.tracks), None);
}

#[test]
fn outputs_the_house_is_on_stay_the_houses_and_get_no_click() {
    let template = capture("Click", &[t(1)].into(), with_a_click().song());
    let mut other = Project::with(&["Band"]);
    let on_both = Channels { start: 3, count: 1 };
    other.run(&[Change::Routing(RoutingAction::AddSend {
        send: Send::new(SendId(1), t(1), Destination::Hardware { outputs: on_both }),
    })]);
    other.run(&insert(&template, other.song(), None, &mut counter(100)).expect("allowed"));
    assert_eq!(other.routing.ears().outputs, []);
    assert_eq!(
        other.routing.ears().tracks,
        [other.named("Click")],
        "heard by nobody rather than by everybody"
    );
    assert_eq!(other.routing.sends_from(other.named("Drummer")).count(), 0);
}

#[test]
fn a_click_saved_without_the_folder_it_was_heard_through_isnt_the_houses() {
    let mut project = with_a_click();
    // Heard through its folder now, not through the drummer's bus.
    project.run(
        &[
            RoutingAction::RemoveSend { id: SendId(2) },
            RoutingAction::SetParentSend { track: t(2), on: true },
        ]
        .map(Change::Routing),
    );
    let template = capture("Click", &[t(2)].into(), project.song());
    let mut other = Project::with(&["Band"]);
    other.run(&insert(&template, other.song(), None, &mut counter(100)).expect("allowed"));
    let click = other.named("Click");
    assert!(!other.routing.parent_send(click));
    assert_eq!(other.routing.ears().tracks, [click]);
}

#[test]
fn a_file_of_ones_own_brings_no_word_of_the_ears() {
    let written = serde_json::to_string(&TemplateTrack::new("Vox")).expect("JSON");
    assert!(!written.contains("ears"), "{written}");
}

#[test]
fn filing_a_click_leaves_it_in_the_players_ears() {
    let mut project = with_a_click();
    let template = TrackTemplate {
        name: "Guide".into(),
        tracks: vec![node("Guide", None, &[]), node("Click", Some(0), &["click"])],
        metadata: Vec::new(),
    };
    let organized = organize(&template, project.song(), &[t(2)], &mut counter(100)).expect("allowed");
    project.run(&organized.changes);
    assert_eq!(project.outline().last().map(String::as_str), Some("Guide/Click"));
    assert!(!project.routing.parent_send(t(2)));
    assert_eq!(project.routing.sends_from(t(2)).count(), 1, "the drummer's");
}
