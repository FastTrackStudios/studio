use super::*;

fn scenario() -> Scenario {
    Scenario {
        tracks: 10,
        items_per_track: 4,
        processors: 3,
        weight: Weight::Medium,
        sends: 1,
        folder_size: 4,
        live: 2,
        live_instrument: Some(0),
        seconds: 8.0,
        folder_processors: 1,
        master_processors: 2,
    }
}

#[test]
fn a_scenario_makes_what_its_numbers_say() {
    let (actions, layout) = scenario().actions(&["a.wav".into(), "b.wav".into()]);
    assert_eq!(layout.tracks.len(), 10);
    assert_eq!(layout.folders.len(), 3, "folders of 4: 4 + 4 + 2");
    assert_eq!(layout.returns.len(), RETURNS);
    assert_eq!(layout.items, 40);
    assert_eq!(
        layout.effects,
        10 * 3 + RETURNS + 3 + 2 + 1,
        "each track's, a reverb per return and per folder, two on the master, the synth"
    );
    assert_eq!(layout.sends, 10);
    assert!(layout.instrument.is_some());
    let armed = actions
        .iter()
        .filter(|a| matches!(a, ProjectAction::Mixer(MixerAction::SetRecordArm { armed: true, .. })))
        .count();
    assert_eq!(armed, 2, "the first two tracks are live");
}

#[test]
fn every_id_is_its_own() {
    let (_, layout) = scenario().actions(&["a.wav".into()]);
    let mut ids: Vec<u64> = layout
        .tracks
        .iter()
        .chain(&layout.folders)
        .chain(&layout.returns)
        .chain(&layout.instrument)
        .map(|t| t.0)
        .collect();
    let all = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), all);
}

#[test]
fn a_medium_chain_takes_turns() {
    assert_eq!(
        (0..4).map(|n| Weight::Medium.effect(n)).collect::<Vec<_>>(),
        ["fts:eq", "fts:comp", "fts:eq", "fts:comp"]
    );
    assert_eq!(Weight::named("heavy"), Some(Weight::Heavy));
    assert_eq!(Weight::named("feather"), None);
}

#[test]
fn a_result_line_is_one_line_of_json_and_says_its_share_of_the_deadline() {
    let report = Report {
        case: "mix".into(),
        deadline_us: 2_000.0,
        worst_us: 1_000.0,
        p999_us: 500.0,
        per_core: vec![0.5, 0.25],
        ..Report::default()
    };
    let line = report.line();
    assert!(!line.contains('\n'));
    let back: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!(back["case"], "mix");
    assert_eq!(back["per_core"][1], 0.25);
    assert_eq!(report.of_deadline(), (0.5, 0.25));
}

#[test]
fn media_extents_are_how_far_each_file_is_read() {
    let (actions, _) = Scenario {
        items_per_track: 3,
        ..scenario()
    }
    .actions(&["a.wav".into(), "b.wav".into()]);
    let mut project = project::ProjectState::default();
    for action in actions {
        match action {
            ProjectAction::Item(add) => project.items = project.items.apply(&add).unwrap(),
            ProjectAction::Track(add) => project.tracks = project.tracks.apply(&add).unwrap(),
            _ => {}
        }
    }
    let extents = media_extents(&project, false);
    assert_eq!(media_extents(&project, true), extents, "no comps: everything sounds");
    assert_eq!(extents.keys().cloned().collect::<Vec<_>>(), ["a.wav", "b.wav"]);
    // Items 8/3 s long, from the start of their files.
    assert!(extents.values().all(|s| (s - 8.0 / 3.0).abs() < 1e-9), "{extents:?}");
}
