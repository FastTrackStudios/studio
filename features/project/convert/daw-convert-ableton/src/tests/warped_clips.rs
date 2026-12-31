//! A warped clip keeps its beats on the timeline's through every tempo
//! change. The fixture is JT's recital set cut down to She's American: its
//! drums (one warped clip, 116 bpm audio, across the step to 95 at beat
//! 1182.75 and the ramp back to 116 over beats 1224..1264) and its vocals
//! (three clips, split at the steps), with the set's tempo automation.

use rpp::types::ReaperProject;

fn fixture() -> String {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/ableton/shes-american-stems.als")
        .to_string_lossy()
        .into_owned()
}

/// Seconds to `beat` through the tempo the converter wrote: each point
/// held until the next, as the engine plays it.
fn written_seconds(project: &ReaperProject, beat: f64) -> f64 {
    let envelope = project.tempo_envelope.as_ref().expect("a tempo envelope");
    let mut points: Vec<(f64, f64)> = envelope.points.iter().map(|p| (p.position, p.tempo)).collect();
    if points.first().is_none_or(|p| p.0 > 0.0) {
        points.insert(0, (0.0, project.properties.tempo.map_or(120.0, |t| t.0)));
    }
    let (mut seconds, mut beats) = (0.0, 0.0);
    for (i, &(at, bpm)) in points.iter().enumerate() {
        let next = points.get(i + 1).map_or(f64::INFINITY, |p| p.0);
        let span = (next - at) * bpm / 60.0;
        if beats + span >= beat {
            return at + (beat - beats) * 60.0 / bpm;
        }
        (seconds, beats) = (next, beats + span);
    }
    seconds
}

/// Where on the timeline an item plays `source` seconds of its audio:
/// through its stretch markers (rate 1), else its offset and rate.
fn timeline_seconds(item: &rpp::types::Item, source: f64) -> f64 {
    let take = &item.takes[0];
    let markers = &take.stretch_markers;
    if markers.is_empty() {
        let rate = take.playrate.as_ref().map_or(1.0, |p| p.rate);
        return item.position + (source - take.slip_offset) / rate;
    }
    let i = markers.partition_point(|m| m.source_position <= source).clamp(1, markers.len() - 1);
    let (a, b) = (&markers[i - 1], &markers[i]);
    let u = (source - a.source_position) / (b.source_position - a.source_position);
    item.position + a.position + u * (b.position - a.position)
}

/// Every half beat of every clip of `stem` plays where its beat is on the
/// timeline, within 1 ms. Returns how many items the clips became.
fn beats_hold(stem: &str) -> usize {
    let set = ableton::read_live_set(fixture()).expect("the fixture reads");
    let rpp = crate::ableton_to_rpp(&fixture()).expect("it converts");
    let project = ReaperProject::from_rpp_project(&rpp::parse_rpp_file(&rpp).expect("it parses")).expect("it decodes");
    let track = set
        .audio_tracks
        .iter()
        .find(|t| t.common.effective_name == stem)
        .expect("the stem's track");
    let items = &project.tracks.iter().find(|t| t.name == stem).expect("its converted track").items;
    assert_eq!(items.len(), track.arrangement_clips.len(), "one item per clip");
    for (clip, item) in track.arrangement_clips.iter().zip(items) {
        let loops = clip.common.loop_settings.as_ref().expect("loop settings");
        let content = loops.loop_start;
        let beats = clip.common.current_end - clip.common.current_start;
        let mut along = 0.0;
        while along <= beats {
            let source = ableton::tempo::sample_seconds(&clip.warp_markers, content + along).expect("warp markers");
            let played = timeline_seconds(item, source);
            let wanted = written_seconds(&project, clip.common.time + along);
            assert!(
                (played - wanted).abs() < 1e-3,
                "{stem}: clip beat {:.2} (arrangement beat {:.2}) plays at {played:.4} s, its beat is at {wanted:.4} s",
                content + along,
                clip.common.time + along,
            );
            along += 0.5;
        }
    }
    items.len()
}

#[test]
fn a_warped_clip_follows_the_tempo_through_the_step_and_the_ramp() {
    assert_eq!(beats_hold("Drums"), 1, "the drums stay one item");
}

#[test]
fn stems_split_at_the_steps_follow_the_ramp_too() {
    assert_eq!(beats_hold("Vocals"), 3);
}

#[test]
fn a_clip_at_one_speed_keeps_one_rate() {
    let rpp = crate::ableton_to_rpp(&fixture()).expect("it converts");
    let project = ReaperProject::from_rpp_project(&rpp::parse_rpp_file(&rpp).expect("it parses")).expect("it decodes");
    let vocals = &project.tracks.iter().find(|t| t.name == "Vocals").expect("vocals").items;
    // The first vocal clip ends at the step: 116 bpm audio at 116 bpm.
    let take = &vocals[0].takes[0];
    assert!(take.stretch_markers.is_empty(), "no stretch markers: {:?}", take.stretch_markers);
    assert!(take.playrate.as_ref().is_none_or(|p| (p.rate - 1.0).abs() < 1e-6));
}

#[test]
fn only_re_pitch_moves_the_pitch() {
    for (mode, keeps) in [(0, true), (1, true), (2, true), (3, false), (4, true), (6, true)] {
        assert_eq!(crate::keeps_pitch(mode), keeps, "warp mode {mode}");
    }
}

#[test]
fn a_complex_pro_clip_keeps_its_pitch() {
    let set = ableton::read_live_set(fixture()).expect("the fixture reads");
    let drums = set.audio_tracks.iter().find(|t| t.common.effective_name == "Drums").expect("drums");
    assert_eq!(drums.arrangement_clips[0].warp_mode, 6, "the fixture's drums are Complex Pro");
    let rpp = crate::ableton_to_rpp(&fixture()).expect("it converts");
    let project = ReaperProject::from_rpp_project(&rpp::parse_rpp_file(&rpp).expect("it parses")).expect("it decodes");
    for stem in ["Drums", "Vocals"] {
        for item in &project.tracks.iter().find(|t| t.name == stem).expect("the stem").items {
            let take = &item.takes[0];
            if !take.stretch_markers.is_empty() || take.playrate.as_ref().is_some_and(|p| (p.rate - 1.0).abs() > 1e-6) {
                assert!(
                    take.playrate.as_ref().is_some_and(|p| p.preserve_pitch),
                    "{stem}: a stretched item keeps its pitch"
                );
            }
        }
    }
}

/// The set with a 7/4 stretch and a single 5/4 bar: every bar line after them
/// is where Live has it, counted through the points the converter wrote.
#[test]
fn bar_numbers_hold_after_a_seven_four_stretch_and_a_five_four_bar() {
    let sig = |numerator, denominator| ableton::TimeSignature { numerator, denominator };
    let mut set = ableton::read_live_set(fixture()).expect("the fixture reads");
    // 4/4 to beat 1192, seven bars of 7/4 to 1241, 4/4, a 5/4 bar at 1269.
    set.time_signature_automation = vec![
        (0.0, sig(4, 4)),
        (1192.0, sig(7, 4)),
        (1241.0, sig(4, 4)),
        (1269.0, sig(5, 4)),
        (1274.0, sig(4, 4)),
    ];
    let text = crate::set_to_rpp(&set);
    let project = ReaperProject::from_rpp_project(&rpp::parse_rpp_file(&text).expect("it parses")).expect("it decodes");
    let points = &project.tempo_envelope.as_ref().expect("a tempo envelope").points;
    let map = ableton::tempo::TempoMap::of(&set);
    // Count the bars from the written points alone.
    let (mut lines, mut beat) = (Vec::new(), 0.0);
    while beat < 1290.0 {
        lines.push(beat);
        let at = written_seconds(&project, beat);
        assert!(
            (at - map.seconds_at(beat)).abs() < 1e-3,
            "beat {beat}: {at} against {}",
            map.seconds_at(beat)
        );
        let (numerator, denominator) = points
            .iter()
            .filter(|point| point.position <= at + 1e-3)
            .filter_map(rpp::types::TempoTimePoint::time_signature)
            .next_back()
            .expect("a signature from the start");
        beat += f64::from(numerator) * 4.0 / f64::from(denominator);
    }
    let bar_of = |beat: f64| lines.iter().position(|line| *line == beat).map(|n| n + 1);
    assert_eq!(bar_of(1192.0), Some(299));
    assert_eq!(bar_of(1241.0), Some(306), "seven bars of seven");
    assert_eq!(bar_of(1269.0), Some(313));
    assert_eq!(bar_of(1274.0), Some(314), "one bar of five");
    assert_eq!(bar_of(1278.0), Some(315));
}

/// A real ramp (the fixture's own is a staircase already): said, and every
/// beat of it where Live plays it.
#[test]
fn a_ramp_is_named_in_the_notes_and_followed_beat_by_beat() {
    assert_eq!(crate::ableton_notes(&fixture()).expect("the fixture reads"), [""; 0]);
    let mut set = ableton::read_live_set(fixture()).expect("the fixture reads");
    let point = |time, value| ableton::AutomationPoint {
        time,
        value,
        curve_control_1: None,
        curve_control_2: None,
    };
    set.tempo_automation = vec![point(0.0, 100.0), point(16.0, 100.0), point(24.0, 140.0)];
    assert_eq!(
        crate::notes(&set),
        ["the tempo ramp from 100.00 to 140.00 bpm over beats 16.00 to 24.00 is a step a beat"]
    );
    let text = crate::set_to_rpp(&set);
    let project = ReaperProject::from_rpp_project(&rpp::parse_rpp_file(&text).expect("it parses")).expect("it decodes");
    let map = ableton::tempo::TempoMap::of(&set);
    for beat in 0..40 {
        let (at, live) = (written_seconds(&project, f64::from(beat)), map.seconds_at(f64::from(beat)));
        assert!((at - live).abs() < 1e-3, "beat {beat}: {at} against {live}");
    }
}
