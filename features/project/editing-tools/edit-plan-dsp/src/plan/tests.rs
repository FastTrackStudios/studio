//! The old planner's tests (`rhythm-editing/src/plan/tests.rs` at
//! `6985ad98f`), their fixtures and expectations unchanged: the general
//! planner with [`PlanPreset::drums`] plans a kit as the drum planner did.

use editing::PlanRequest;
use editing::plan::{BarLine, Heard, Note, Plan, PlayedEvent, Reason, Section, Settings, Zone, ZoneKind};

use crate::preset::PlanPreset;

/// The planner as old Studio ran it: with the drums' knowledge.
fn plan(request: &PlanRequest) -> Plan {
    super::plan(request, &PlanPreset::drums())
}

/// 160 bpm, 4/4, bar 1 at 1.5 s: a beat is 0.375 s, a 16th 93.75 ms.
const BEAT: f64 = 0.375;

fn bars(n: i32) -> Vec<BarLine> {
    (1..=n)
        .map(|bar| BarLine {
            bar,
            at: 1.5 + f64::from(bar - 1) * 4.0 * BEAT,
            beats: 4,
            unit: 4,
            beat: BEAT,
        })
        .collect()
}

/// Bar `bar`, beat `beat` (1-based, fractional) in seconds.
fn at(bar: i32, beat: f64) -> f64 {
    1.5 + f64::from(bar - 1) * 4.0 * BEAT + (beat - 1.0) * BEAT
}

fn hit(id: &str, class: &str, time: f64) -> PlayedEvent {
    PlayedEvent {
        id: id.to_owned(),
        class: class.to_owned(),
        take: "t1".to_owned(),
        time,
        peak_db: -20.0,
        heard: Heard::Both,
        flags: Vec::new(),
    }
}

fn note(class: &str, time: f64) -> Note {
    Note {
        time,
        class: class.to_owned(),
        velocity: 100,
    }
}

fn request(hits: Vec<PlayedEvent>, notes: Vec<Note>) -> PlanRequest {
    PlanRequest {
        hits,
        notes,
        bars: bars(8),
        beats: Vec::new(),
        sections: vec![Section {
            name: "VS".into(),
            from: 1.5,
            to: at(9, 1.0),
        }],
        zones: Vec::new(),
        settings: Settings::default(),
    }
}

fn target(plan: &Plan, id: &str) -> f64 {
    plan.hits.iter().find(|p| p.id == id).map(|p| p.target).expect(id)
}

fn reason(plan: &Plan, id: &str) -> Reason {
    plan.hits.iter().find(|p| p.id == id).map(|p| p.reason.clone()).expect(id)
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.0005
}

/// A backbeat played `lean` late, with 8th-note kicks.
fn groove(bar: i32, lean: f64, out: &mut Vec<PlayedEvent>) {
    for (i, b) in [1.0, 1.5, 2.5, 3.0, 3.5, 4.5].iter().enumerate() {
        out.push(hit(&format!("k{bar}.{i}"), "Kick", at(bar, *b) + lean));
    }
    out.push(hit(&format!("s{bar}.2"), "Snare", at(bar, 2.0) + lean));
    out.push(hit(&format!("s{bar}.4"), "Snare", at(bar, 4.0) + lean));
}

#[test]
fn a_late_bar_is_corrected_before_its_lines_are_chosen() {
    // 55 ms late: past half a 16th, so the nearest line is the next one.
    let mut hits = Vec::new();
    for bar in 1..=4 {
        groove(bar, 0.055, &mut hits);
    }
    let p = plan(&request(hits, Vec::new()));
    assert!(close(target(&p, "s2.2"), at(2, 2.0)), "snare on 2, not the 16th after");
    assert!(close(target(&p, "k3.1"), at(3, 1.5)));
    let lean = p.leans.iter().find(|l| l.bar == 2 && l.half == 0).unwrap();
    assert!((lean.lean - 0.055).abs() < 0.006, "lean {}", lean.lean);
}

#[test]
fn the_lean_changes_bar_to_bar() {
    let mut hits = Vec::new();
    groove(1, -0.040, &mut hits);
    groove(2, -0.040, &mut hits);
    groove(3, 0.060, &mut hits);
    groove(4, 0.060, &mut hits);
    let p = plan(&request(hits, Vec::new()));
    for bar in 1..=4 {
        assert!(close(target(&p, &format!("s{bar}.4")), at(bar, 4.0)), "bar {bar}");
        assert!(close(target(&p, &format!("k{bar}.5")), at(bar, 4.5)), "bar {bar}");
    }
}

#[test]
fn half_time_anchors_on_three() {
    let mut hits = Vec::new();
    for bar in 1..=4 {
        hits.push(hit(&format!("k{bar}"), "Kick", at(bar, 1.0) + 0.050));
        hits.push(hit(&format!("s{bar}"), "Snare", at(bar, 3.0) + 0.050));
        hits.push(hit(&format!("k{bar}b"), "Kick", at(bar, 2.75) + 0.050));
    }
    let p = plan(&request(hits, Vec::new()));
    for bar in 1..=4 {
        assert!(close(target(&p, &format!("s{bar}")), at(bar, 3.0)));
        assert!(close(target(&p, &format!("k{bar}b")), at(bar, 2.75)));
    }
}

#[test]
fn a_stroke_goes_to_its_written_note_one_to_one() {
    // Two kicks a 16th apart, one note written: the first takes the note,
    // the played double goes a 16th after it, not onto the same line.
    let hits = vec![
        hit("a", "Kick", at(2, 1.5) + 0.010),
        hit("b", "Kick", at(2, 1.75) + 0.005),
        hit("s", "Snare", at(2, 2.0)),
    ];
    let notes = vec![note("Kick", at(2, 1.5)), note("Snare", at(2, 2.0))];
    let p = plan(&request(hits, notes));
    assert!(close(target(&p, "a"), at(2, 1.5)));
    assert_eq!(reason(&p, "a"), Reason::Midi);
    assert!(close(target(&p, "b"), at(2, 1.75)));
    assert_ne!(target(&p, "a"), target(&p, "b"));
}

#[test]
fn the_written_note_wins_over_a_nearer_line_within_reach() {
    // Played 60 ms early of its note, which sits a 16th after the nearest
    // line: the note, as the chart says.
    let hits = vec![hit("k", "Kick", at(3, 2.5) - 0.060)];
    let notes = vec![note("Kick", at(3, 2.5))];
    let p = plan(&request(hits, notes));
    assert!(close(target(&p, "k"), at(3, 2.5)));
}

#[test]
fn strokes_never_cross() {
    let hits = vec![
        hit("a", "Kick", at(2, 1.0) + 0.040),
        hit("b", "Kick", at(2, 1.0) + 0.060),
        hit("c", "Kick", at(2, 1.25) + 0.010),
    ];
    let p = plan(&request(hits, Vec::new()));
    let (a, b, c) = (target(&p, "a"), target(&p, "b"), target(&p, "c"));
    assert!(a < b && b < c, "{a} {b} {c}");
}

#[test]
fn unisons_ride_their_lead() {
    let hits = vec![
        // Snare first, kick 15 ms after: the snare leads.
        hit("s1", "Snare", at(2, 2.0) + 0.012),
        hit("k1", "Kick", at(2, 2.0) + 0.027),
        // Kick 5 ms before the snare: struck together, the kick leads.
        hit("k2", "Kick", at(2, 4.0) - 0.020),
        hit("s2", "Snare", at(2, 4.0) - 0.015),
        // A kick 35 ms under a snare: it rides the snare, just before.
        hit("k3", "Kick", at(3, 2.0) - 0.030),
        hit("s3", "Snare", at(3, 2.0) + 0.005),
    ];
    let p = plan(&request(hits, Vec::new()));
    assert!(close(target(&p, "s1"), at(2, 2.0)));
    assert_eq!(reason(&p, "k1"), Reason::Rides("s1".into()));
    assert!(close(target(&p, "k1"), at(2, 2.0) + 0.015));
    assert!(close(target(&p, "k2"), at(2, 4.0)));
    assert_eq!(p.rides.get("s2").map(String::as_str), Some("k2"));
    assert!(close(target(&p, "s3"), at(3, 2.0)));
    assert!(close(target(&p, "k3"), at(3, 2.0) - 0.035));
    assert!(!p.targets.contains_key("k3"), "a rider has no cut of its own");
}

#[test]
fn flams_and_graces_ride() {
    let mut grace = hit("g", "Snare", at(2, 2.0) - 0.040);
    grace.peak_db = -32.0;
    let hits = vec![
        grace,
        hit("main", "Snare", at(2, 2.0) + 0.004),
        // A same-drum stroke 20 ms after: the flam's second stroke.
        hit("f1", "Tom 1", at(2, 3.0) + 0.006),
        hit("f2", "Tom 1", at(2, 3.0) + 0.026),
    ];
    let p = plan(&request(hits, Vec::new()));
    assert_eq!(reason(&p, "g"), Reason::Grace("main".into()));
    assert!(close(target(&p, "g"), at(2, 2.0) - 0.044));
    assert_eq!(reason(&p, "f2"), Reason::Rides("f1".into()));
    assert!(close(target(&p, "f2"), at(2, 3.0) + 0.020));
}

#[test]
fn a_seam_double_rides_the_first_take() {
    let mut new = hit("new", "Kick", at(3, 1.0) + 0.008);
    new.take = "t2".into();
    let hits = vec![hit("old", "Kick", at(3, 1.0) - 0.004), new, {
        let mut h = hit("next", "Kick", at(3, 1.5));
        h.take = "t2".into();
        h
    }];
    let p = plan(&request(hits, Vec::new()));
    assert_eq!(reason(&p, "new"), Reason::SeamDouble);
    assert_eq!(p.rides.get("new").map(String::as_str), Some("old"));
    assert!(close(target(&p, "old"), at(3, 1.0)));
}

#[test]
fn a_double_kick_run_takes_consecutive_sixteenths_in_order() {
    // Eight strokes, 30 ms late and uneven, the third and fourth close
    // enough that nearest-line would double one line and skip the next.
    let offs = [0.030, 0.040, 0.075, 0.020, 0.035, 0.028, 0.044, 0.031];
    let mut hits: Vec<PlayedEvent> = offs
        .iter()
        .enumerate()
        .map(|(i, o)| hit(&format!("r{i}"), "Kick", at(4, 3.0 + 0.25 * i as f64) + o))
        .collect();
    hits.push(hit("s2", "Snare", at(4, 2.0) + 0.030));
    hits.push(hit("s4", "Snare", at(4, 4.0) + 0.030));
    let p = plan(&request(hits, Vec::new()));
    // The stroke under the snare on 4 rides it, just after.
    assert_eq!(reason(&p, "r4"), Reason::Rides("s4".into()));
    assert!(close(target(&p, "r4"), at(4, 4.0) + 0.005));
    for i in (0..offs.len()).filter(|i| *i != 4) {
        assert!(
            close(target(&p, &format!("r{i}")), at(4, 3.0 + 0.25 * i as f64)),
            "stroke {i} at {}",
            target(&p, &format!("r{i}"))
        );
    }
    assert!(close(target(&p, "s4"), at(4, 4.0)), "the bar's snares stay exact");
}

#[test]
fn sixteenth_triplets_are_chosen_from_the_spacing() {
    // Six strokes a sixth of a beat apart (about 0.17 beat) on beat 3.
    let mut hits: Vec<PlayedEvent> = (0..6)
        .map(|i| hit(&format!("t{i}"), "Tom 1", at(5, 3.0 + f64::from(i) / 6.0) + 0.006))
        .collect();
    hits.push(hit("s2", "Snare", at(5, 2.0)));
    let p = plan(&request(hits, Vec::new()));
    for i in 0..6 {
        assert!(close(target(&p, &format!("t{i}")), at(5, 3.0 + f64::from(i) / 6.0)), "stroke {i}");
    }
}

#[test]
fn a_lone_triplet_note_is_the_chart_written_loosely() {
    // Unbreakable bar 61: the chart has a kick on the triplet, the kick
    // was played between; it goes to the 16th (1.75).
    let hits = vec![
        hit("k1", "Kick", at(2, 1.0)),
        hit("k", "Kick", at(2, 1.71)),
        hit("s", "Snare", at(2, 2.0)),
    ];
    let notes = vec![
        note("Kick", at(2, 1.0)),
        note("Kick", at(2, 1.0 + 2.0 / 3.0)),
        note("Snare", at(2, 2.0)),
    ];
    let p = plan(&request(hits, notes));
    assert!(close(target(&p, "k"), at(2, 1.75)), "{}", target(&p, "k"));
}

#[test]
fn a_triplet_figure_in_the_chart_is_kept() {
    // Two triplet notes in the bar (Unbreakable bar 78): the strokes go to
    // them, though a 16th is nearer one of them.
    let hits = vec![
        hit("a", "Kick", at(2, 3.62)),
        hit("b", "Kick", at(2, 4.28)),
        hit("s", "Snare", at(2, 2.0)),
    ];
    let notes = vec![note("Kick", at(2, 3.0 + 2.0 / 3.0)), note("Kick", at(2, 4.0 + 1.0 / 3.0))];
    let p = plan(&request(hits, notes));
    assert!(close(target(&p, "a"), at(2, 3.0 + 2.0 / 3.0)));
    assert!(close(target(&p, "b"), at(2, 4.0 + 1.0 / 3.0)));
}

#[test]
fn a_stroke_at_a_bar_line_leans_as_the_bar_it_lands_in() {
    // Unbreakable bars 115-116: bar 1 played 40 ms late, bar 2 20 ms
    // early; the kick just before bar 2 is its downbeat, not a 16th early.
    let mut hits = Vec::new();
    groove(1, 0.040, &mut hits);
    for (i, b) in [1.5, 1.75, 2.5, 2.75, 3.5].iter().enumerate() {
        hits.push(hit(&format!("n{i}"), "Kick", at(2, *b) - 0.020));
    }
    hits.push(hit("s2", "Snare", at(2, 2.0) - 0.020));
    hits.push(hit("s4", "Snare", at(2, 4.0) - 0.020));
    hits.push(hit("down", "Kick", at(2, 1.0) - 0.022));
    let p = plan(&request(hits, Vec::new()));
    assert!(close(target(&p, "down"), at(2, 1.0)), "{}", target(&p, "down"));
}

#[test]
fn a_fill_is_left_as_played_unless_asked() {
    let hits = vec![hit("t", "Tom 1", at(2, 3.1)), hit("s", "Snare", at(2, 2.0))];
    let mut req = request(hits, Vec::new());
    req.zones.push(Zone {
        start: at(2, 3.0),
        end: at(3, 1.0),
        kind: ZoneKind::Fill,
        grid: None,
    });
    let p = plan(&req);
    assert_eq!(reason(&p, "t"), Reason::Kept);
    assert!(close(target(&p, "t"), at(2, 3.1)));
    req.settings.plan_fills = true;
    let p = plan(&req);
    assert!(close(target(&p, "t"), at(2, 3.0)));
    assert!(p.doubts.iter().any(|d| d.id == "t"), "the fill is one question");
    req.zones[0].grid = Some(24);
    let p = plan(&req);
    assert_eq!(reason(&p, "t"), Reason::FillGrid(24));
}

#[test]
fn false_doubles_are_removed_not_moved() {
    let mut double = hit("d", "Snare", at(2, 2.0) + 0.035);
    double.heard = Heard::Key;
    double.peak_db = -30.0;
    let mut loud_mic = hit("m", "Snare", at(2, 4.0) + 0.035);
    loud_mic.heard = Heard::Both;
    loud_mic.peak_db = -30.0;
    let mut bleed = hit("b", "Tom 4", at(3, 1.0) + 0.004);
    bleed.heard = Heard::Signal;
    bleed.peak_db = -36.0;
    bleed.flags = vec!["unsure".into()];
    let mut flagged = hit("f", "Kick", at(3, 2.5));
    flagged.flags = vec!["false-double".into()];
    let hits = vec![
        hit("s", "Snare", at(2, 2.0)),
        double,
        hit("s4", "Snare", at(2, 4.0)),
        loud_mic,
        hit("t3", "Tom 3", at(3, 1.0)),
        bleed,
        flagged,
    ];
    let p = plan(&request(hits, Vec::new()));
    for id in ["d", "b", "f"] {
        assert!(p.remove.iter().any(|r| r == id), "{id} removed");
        assert_eq!(reason(&p, id), Reason::FalseDouble);
        assert!(!p.targets.contains_key(id));
    }
    // Heard by its mic too: a real stroke (a flam), not removed.
    assert!(!p.remove.iter().any(|r| r == "m"));
}

#[test]
fn a_tie_between_lines_is_a_doubt_with_both() {
    // Exactly between two 16ths, no chart, no lean to say.
    let hits = vec![
        hit("k", "Kick", at(2, 1.375)),
        hit("s2", "Snare", at(2, 2.0)),
        hit("s4", "Snare", at(2, 4.0)),
    ];
    let p = plan(&request(hits, Vec::new()));
    let d = p.doubts.iter().find(|d| d.id == "k").expect("a doubt");
    assert!(close(d.candidates[0], target(&p, "k")));
    let other = if close(d.candidates[0], at(2, 1.25)) {
        at(2, 1.5)
    } else {
        at(2, 1.25)
    };
    assert!(close(d.candidates[1], other));
}

#[test]
fn the_answer_is_in_an_applys_shape() {
    let mut hits = Vec::new();
    groove(1, 0.020, &mut hits);
    let p = plan(&request(hits.clone(), Vec::new()));
    assert_eq!(p.hits.len(), hits.len());
    let leaders = p
        .hits
        .iter()
        .filter(|h| !matches!(h.reason, Reason::Rides(_) | Reason::FalseDouble | Reason::Kept))
        .count();
    assert_eq!(p.targets.len(), leaders);
    let text = serde_json::to_string(&p).unwrap();
    assert_eq!(serde_json::from_str::<Plan>(&text).unwrap(), p);
}

/// Nothing depends on drum vocabulary: two tracks of a plain click, one
/// (`Click A`, class `Accent`) on 2 and 4 and one (`Click B`, class `Tick`)
/// on 8ths, the whole take 55 ms late. A preset naming `Accent` as the
/// beat's mark plans it as the drums preset plans a snare and kicks; with
/// no preset knowledge, nothing says where the beat is and the late
/// accents go to the 16th after.
#[test]
fn a_click_with_its_own_accent_class_is_planned_like_a_backbeat() {
    let mut hits = Vec::new();
    for bar in 1..=4 {
        for (i, b) in [1.0, 1.5, 2.5, 3.0, 3.5, 4.5].iter().enumerate() {
            hits.push(hit(&format!("b{bar}.{i}"), "Tick", at(bar, *b) + 0.055));
        }
        hits.push(hit(&format!("a{bar}.2"), "Accent", at(bar, 2.0) + 0.055));
        hits.push(hit(&format!("a{bar}.4"), "Accent", at(bar, 4.0) + 0.055));
    }
    let req = request(hits, Vec::new());
    let click = PlanPreset {
        backbeat: vec!["accent".to_owned()],
        ..PlanPreset::plain()
    };
    let p = super::plan(&req, &click);
    assert!(close(target(&p, "a2.2"), at(2, 2.0)), "the accent on 2");
    assert!(close(target(&p, "b3.1"), at(3, 1.5)));
    let lean = p.leans.iter().find(|l| l.bar == 2 && l.half == 0).unwrap();
    assert!((lean.lean - 0.055).abs() < 0.006, "lean {}", lean.lean);
    // The drums preset knows no `Accent`: nothing anchors the beat.
    let unanchored = super::plan(&req, &PlanPreset::drums());
    assert!(!close(target(&unanchored, "a2.2"), at(2, 2.0)));
}

/// Where every stroke lands: its target, or as far from its leader as played.
fn lands(plan: &Plan, hits: &[PlayedEvent], id: &str) -> f64 {
    let time = |id: &str| hits.iter().find(|h| h.id == id).unwrap().time;
    let mut at = id;
    while let Some(next) = plan.rides.get(at) {
        at = next;
    }
    plan.targets.get(at).map_or(time(id), |line| time(id) + line - time(at))
}

#[test]
fn two_drums_near_one_line_never_meet_or_cross() {
    // A tom and a kick around beat 3, from a flam to nearly a sixteenth apart.
    for apart in [0.05, 0.08, 0.11, 0.14, 0.17, 0.20, 0.23] {
        for from in [2.90, 2.95, 3.0, 3.05] {
            let mut hits = Vec::new();
            (1..=4).for_each(|bar| groove(bar, 0.0, &mut hits));
            hits.retain(|h| (h.time - at(3, 3.0)).abs() > 0.2);
            hits.push(hit("tom", "Tom 1", at(3, from)));
            hits.push(hit("kick", "Kick", at(3, from + apart)));
            hits.sort_by(|a, b| a.time.total_cmp(&b.time));
            let plan = plan(&request(hits.clone(), Vec::new()));
            let gap = lands(&plan, &hits, "kick") - lands(&plan, &hits, "tom");
            assert!(gap >= 0.0139, "{apart} beats apart from {from}: {:.1} ms apart after", gap * 1000.0);
        }
    }
}

#[test]
fn a_double_is_a_32nd_apart_and_loose_sixteenths_are_not() {
    // Two kicks from beat 3 on: how far apart, and the line the second is on.
    for (apart, line) in [(0.11, 0.125), (0.14, 0.125), (0.16, 0.125), (0.20, 0.25), (0.27, 0.25)] {
        let mut hits = Vec::new();
        (1..=4).for_each(|bar| groove(bar, 0.0, &mut hits));
        hits.retain(|h| (h.time - at(3, 3.0)).abs() > 0.2);
        hits.push(hit("one", "Kick", at(3, 3.01)));
        hits.push(hit("two", "Kick", at(3, 3.01 + apart)));
        hits.sort_by(|a, b| a.time.total_cmp(&b.time));
        let plan = plan(&request(hits.clone(), Vec::new()));
        let (one, two) = (lands(&plan, &hits, "one"), lands(&plan, &hits, "two"));
        assert!((one - at(3, 3.0)).abs() < 0.002, "{apart}: the first at {one:.4}");
        assert!(
            (two - at(3, 3.0 + line)).abs() < 0.002,
            "{apart}: the second {:.1} ms after",
            (two - one) * 1000.0
        );
    }
}

/// Bar 3 with three kicks from beat 2.5 into a snare on 3, played these
/// ms after 2.5: each stroke's line, in beats after 2.5.
fn lick(played: [f64; 4], notes: Vec<Note>) -> Vec<f64> {
    let mut hits = Vec::new();
    (1..=5).for_each(|bar| groove(bar, 0.0, &mut hits));
    hits.retain(|h| (h.time - at(3, 2.75)).abs() > 0.45 * BEAT);
    for (k, ms) in played.iter().enumerate() {
        hits.push(hit(
            &format!("q{k}"),
            if k == 3 { "Snare" } else { "Kick" },
            at(3, 2.5) + ms / 1000.0,
        ));
    }
    hits.sort_by(|a, b| a.time.total_cmp(&b.time));
    let plan = plan(&request(hits.clone(), notes));
    (0..4)
        .map(|k| (lands(&plan, &hits, &format!("q{k}")) - at(3, 2.5)) / BEAT)
        .collect()
}

#[test]
fn three_quick_kicks_into_a_snare_are_a_figure_and_the_snare_keeps_its_beat() {
    let sixth = 1.0 / 6.0;
    let step = BEAT * 1000.0;
    // Played as people do: hurried, dragged, the middle early.
    for loose in [[0.0; 4], [5.0, 10.0, -20.0, -15.0], [-12.0, -5.0, -14.0, -20.0]] {
        let played = [0.0, sixth, 2.0 * sixth, 0.5].map(|at| at * step);
        let played = [0, 1, 2, 3].map(|k| played[k] + loose[k]);
        for notes in [Vec::new(), vec![note("Kick", at(3, 2.5)), note("Snare", at(3, 3.0))]] {
            let lines = lick(played, notes);
            for (line, meant) in lines.iter().zip([0.0, sixth, 2.0 * sixth, 0.5]) {
                assert!((line - meant).abs() < 0.003, "{loose:?}: {lines:?}");
            }
        }
    }
    // A sixteenth and two thirty-seconds, played so, stay so.
    let lines = lick([0.0, 0.125, 0.25, 0.5].map(|at| at * step), Vec::new());
    for (line, meant) in lines.iter().zip([0.0, 0.125, 0.25, 0.5]) {
        assert!((line - meant).abs() < 0.003, "{lines:?}");
    }
}

#[test]
fn a_stroke_on_its_written_note_is_never_the_one_moved_aside() {
    // A tom played three quarters of a sixteenth before the snare's beat,
    // both nearest it; the snare is written there, the tom nowhere.
    for early in [0.10, 0.12] {
        let mut hits = Vec::new();
        (1..=5).for_each(|bar| groove(bar, 0.0, &mut hits));
        hits.retain(|h| (h.time - at(3, 2.0)).abs() > 0.2);
        hits.push(hit("tom", "Tom 1", at(3, 2.0 - early)));
        hits.push(hit("snare", "Snare", at(3, 2.04)));
        hits.sort_by(|a, b| a.time.total_cmp(&b.time));
        let plan = plan(&request(hits.clone(), vec![note("Snare", at(3, 2.0))]));
        assert!((lands(&plan, &hits, "snare") - at(3, 2.0)).abs() < 0.001, "{early}");
    }
}

#[test]
fn a_written_note_past_another_drums_stroke_pulls_nothing() {
    // Two kicks and a snare from beat 3 on, each played this late, ms; the
    // part has the second kick where the snare was played.
    let lines = |late: [f64; 3], notes: Vec<Note>| {
        let mut hits = Vec::new();
        (1..=5).for_each(|bar| groove(bar, 0.0, &mut hits));
        hits.retain(|h| (h.time - at(3, 3.25)).abs() > 0.45 * BEAT);
        for (k, class) in ["Kick", "Kick", "Snare"].iter().enumerate() {
            hits.push(hit(&format!("q{k}"), class, at(3, 3.0 + 0.25 * k as f64) + late[k] / 1000.0));
        }
        hits.sort_by(|a, b| a.time.total_cmp(&b.time));
        let plan = plan(&request(hits.clone(), notes));
        [0, 1, 2].map(|k| ((lands(&plan, &hits, &format!("q{k}")) - at(3, 3.0)) / BEAT * 4.0 * 100.0).round() / 100.0)
    };
    assert_eq!(lines([12.0, 22.0, -20.0], vec![note("Kick", at(3, 3.5))]), [0.0, 1.0, 2.0]);
    // With the snare written after it, both were only early: the part wins.
    let part = vec![note("Kick", at(3, 3.5)), note("Snare", at(3, 3.75))];
    assert_eq!(lines([0.0, 40.0, 25.0], part), [0.0, 2.0, 3.0]);
}

#[test]
fn a_flam_between_two_drums_is_not_spread_over_two_lines() {
    // A kick 35 ms before a tom, the line before nearest the kick, and the
    // tom nearer its own.
    for early in [0.045, 0.050] {
        let mut hits = Vec::new();
        (1..=5).for_each(|bar| groove(bar, 0.0, &mut hits));
        hits.retain(|h| (h.time - at(3, 2.5)).abs() > 0.45 * BEAT);
        let tom = at(3, 2.5) - early + 0.030;
        hits.extend([hit("kick", "Kick", tom - 0.035), hit("tom", "Tom 1", tom)]);
        hits.sort_by(|a, b| a.time.total_cmp(&b.time));
        let played = plan(&request(hits.clone(), Vec::new()));
        let gap = lands(&played, &hits, "tom") - lands(&played, &hits, "kick");
        assert!((gap - 0.035).abs() < 0.001, "{early}: {:.1} ms apart after", gap * 1000.0);
        assert!((lands(&played, &hits, "tom") - at(3, 2.5)).abs() < 0.001, "{early}: the tom leads");
        // The part has the kick: it goes there, and the tom keeps its line.
        let part = plan(&request(hits.clone(), vec![note("Kick", at(3, 2.25))]));
        assert!(
            (lands(&part, &hits, "kick") - at(3, 2.25)).abs() < 0.001,
            "{early}: the kick as written"
        );
        assert!(
            (lands(&part, &hits, "tom") - at(3, 2.5)).abs() < 0.001,
            "{early}: the tom on its line"
        );
    }
}

/// 120 bpm for two beats of every bar, 90 for the other two: a hit near each
/// beat goes to that beat, not to a quarter of the bar.
#[test]
fn beats_of_a_bar_the_tempo_changes_in_are_where_they_are() {
    let lengths = [0.5, 0.5, 60.0 / 90.0, 60.0 / 90.0];
    let bar: f64 = lengths.iter().sum();
    let mut beats = vec![1.0];
    for n in 0..32 {
        beats.push(beats[n] + lengths[n % 4]);
    }
    let hits: Vec<PlayedEvent> = beats[..32]
        .iter()
        .enumerate()
        .map(|(n, at)| hit(&format!("h{n}"), if n % 2 == 0 { "Kick" } else { "Snare" }, at + 0.006))
        .collect();
    let uneven = PlanRequest {
        bars: (0..8)
            .map(|n| BarLine {
                bar: n + 1,
                at: 1.0 + f64::from(n) * bar,
                beats: 4,
                unit: 4,
                beat: bar / 4.0,
            })
            .collect(),
        beats: beats.clone(),
        sections: Vec::new(),
        settings: Settings::default(),
        ..request(hits, Vec::new())
    };
    let plan = plan(&uneven);
    for (n, at) in beats[..32].iter().enumerate() {
        let to = target(&plan, &format!("h{n}"));
        assert!((to - at).abs() < 0.007, "beat {n} is at {at}, sent to {to}");
    }
}

#[test]
fn repeated_kick_pattern_breaks_a_close_call_after_the_lean() {
    let mut hits = Vec::new();
    for bar in 1..=3 {
        for slot in [0, 5, 8, 12] {
            let sixteenths = if bar == 2 && slot == 5 { 4.49 } else { f64::from(slot) };
            hits.push(hit(&format!("{bar}-{slot}"), "Kick", at(bar, 1.0 + sixteenths / 4.0)));
        }
    }
    let result = plan(&request(hits, Vec::new()));
    assert!(close(target(&result, "2-5"), at(2, 2.25)));
}

#[test]
fn only_strokes_strictly_inside_the_gap_are_visited() {
    let times: Vec<_> = (0..10_000).map(|i| (i / 2) as f64).collect();
    let probes = std::cell::Cell::new(0);
    let at = |time: &f64| {
        probes.set(probes.get() + 1);
        *time
    };
    let near = super::strictly_between(&times, 4000., 4002., at);
    assert_eq!(near, &[4001., 4001.]);
    assert!(probes.get() < 32);
    assert!(super::strictly_between(&times, 4000., 4000., at).is_empty());
    assert!(super::strictly_between(&times, 5001., 5010., at).is_empty());
}
