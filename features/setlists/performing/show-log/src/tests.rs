use alloc::string::String;
use alloc::vec::Vec;
use alloc::{format, vec};

use super::*;
use crate::report::report;
use crate::watch::{Section, Seen, Watch, cause};

fn every_kind() -> Vec<Kind> {
    let odd = "a\tb\\t\nc\r\\";
    let mut kinds = vec![
        Kind::Set { name: odd.into() },
        Kind::Action {
            name: "perform.next_song".into(),
            by: String::new(),
            refused: None,
        },
        Kind::Action {
            name: odd.into(),
            by: odd.into(),
            refused: Some(odd.into()),
        },
        Kind::Song {
            entry: 7,
            title: odd.into(),
        },
        Kind::Section { name: odd.into(), pass: 3 },
        Kind::Place {
            seconds: 0.1 + 0.2,
            speed: 1.05,
        },
        Kind::Device { lost: true },
        Kind::Device { lost: false },
        Kind::Tempo(TEMPO),
        Kind::Bar(Bar {
            load: 31.25,
            over: 1,
            late: 2,
            waited: 3,
            reads: 4,
        }),
        Kind::Marker {
            id: u64::MAX,
            name: odd.into(),
        },
        Kind::Call {
            text: odd.into(),
            by: String::new(),
        },
        Kind::ShowMode { on: true },
        Kind::ShowMode { on: false },
        Kind::Lost { lines: 12 },
        Kind::End,
        Kind::Other {
            line: "smoke\tstage left\t3".into(),
        },
    ];
    kinds.extend(Cause::ALL.map(|cause| Kind::Gap { count: 2, cause }));
    kinds
}

fn lines(kinds: Vec<Kind>) -> Vec<Line> {
    (0..)
        .zip(kinds)
        .map(|(at, kind)| Line {
            frame: at * 48_000,
            wall: 1_000 * at as i64,
            kind,
        })
        .collect()
}

fn file(lines: &[Line]) -> String {
    let mut text = format!("{HEADER}\n");
    for line in lines {
        text += &write_line(line);
        text.push('\n');
    }
    text
}

#[test]
fn every_line_reads_back_as_it_was_written() {
    let lines = lines(every_kind());
    let read = read_lines(&file(&lines)).expect("a log");
    assert_eq!(read.lines, lines);
    assert_eq!(read.truncated_at, None);
}

#[test]
fn a_line_as_text_is_one_line() {
    for line in lines(every_kind()) {
        assert!(!write_line(&line).contains(['\n', '\r']), "{line:?}");
    }
}

#[test]
fn a_file_cut_anywhere_reads_back_to_its_last_whole_line() {
    let lines = lines(every_kind());
    let text = file(&lines);
    for cut in (HEADER.len() + 1..text.len()).filter(|cut| text.is_char_boundary(*cut)) {
        let read = read_lines(&text[..cut]).expect("its first line is whole");
        let whole = text[..cut].matches('\n').count() - 1;
        assert_eq!(read.lines, lines[..whole], "cut at {cut}");
        let short = !text[..cut].ends_with('\n');
        assert_eq!(read.truncated_at.is_some(), short, "cut at {cut}");
        if let Some(at) = read.truncated_at {
            assert!(text[..at].ends_with('\n'));
        }
    }
}

#[test]
fn what_isnt_a_log_is_none() {
    for text in ["", "show-log", "show-log\t2\n", "Dear diary\n0\t0\tend\n"] {
        assert_eq!(read_lines(text), None, "{text:?}");
    }
}

/// A verse and a chorus of 8 s each, a bar 2 s.
fn sections() -> Vec<Section> {
    [("Verse", 0.0), ("Chorus", 8.0)]
        .map(|(name, start)| Section {
            start,
            end: start + 8.0,
            name: name.into(),
        })
        .into()
}

fn seen(frame: u64, at: f64) -> Seen<'static> {
    Seen {
        frame,
        rate: 1_000,
        song: (1, "Opener"),
        at,
        speed: 1.0,
        bar: (at / 2.0) as u32,
        tempo: Tempo {
            bar: (at / 2.0) as u32 as f64 * 2.0,
            ..TEMPO
        },
        lost: false,
        gaps: 0,
    }
}

const TEMPO: Tempo = Tempo {
    bar: 0.0,
    bpm: 120.0,
    beats: 4,
    unit: 4,
};

#[test]
fn the_tempo_is_said_where_it_changes_and_wherever_the_song_was_put() {
    let mut watch = Watch::default();
    let mut tempos = |seen: Seen<'_>| {
        let said = watch.look(&seen, sections, || None);
        said.into_iter()
            .filter_map(|kind| match kind {
                Kind::Tempo(tempo) => Some((tempo.bar, tempo.bpm)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(tempos(seen(0, 0.0)), [(0.0, 120.0)]);
    assert_eq!(tempos(seen(2_100, 2.1)), [], "a bar like the last");
    let mut slower = seen(3_000, 3.0);
    slower.tempo.bpm = 90.0;
    assert_eq!(tempos(slower), [], "in the middle of a bar");
    let mut next = seen(4_010, 4.01);
    next.tempo.bpm = 90.0;
    assert_eq!(tempos(next), [(4.0, 90.0)]);
    assert_eq!(tempos(seen(5_000, 0.5)), [(0.0, 120.0)], "put back");
    let stands = Seen {
        speed: 0.0,
        ..seen(6_000, 1.5)
    };
    assert_eq!(tempos(stands), []);
}

/// What a watch says of each look, the bars' health and their tempo left out.
fn said(watch: &mut Watch, seen: Seen<'_>) -> Vec<Kind> {
    let mut said = watch.look(&seen, sections, || Some(Bar::default()));
    said.retain(|kind| !matches!(kind, Kind::Bar(_) | Kind::Tempo(_)));
    said
}

fn section(name: &str, pass: u32) -> Kind {
    Kind::Section { name: name.into(), pass }
}

fn place(seconds: f64, speed: f64) -> Kind {
    Kind::Place { seconds, speed }
}

#[test]
fn a_song_played_through_is_its_place_and_its_sections() {
    let mut watch = Watch::default();
    let begun = Kind::Song {
        entry: 1,
        title: "Opener".into(),
    };
    assert_eq!(said(&mut watch, seen(500, 0.0)), [begun, place(0.0, 1.0), section("Verse", 1)]);
    for ms in (510..8_490).step_by(10) {
        assert_eq!(said(&mut watch, seen(ms, (ms - 500) as f64 / 1_000.0)), [], "at {ms}");
    }
    assert_eq!(said(&mut watch, seen(8_500, 8.0)), [section("Chorus", 1)]);
    let stands = Seen {
        speed: 0.0,
        ..seen(9_500, 9.0)
    };
    assert_eq!(said(&mut watch, stands), [place(9.0, 0.0)]);
}

#[test]
fn a_vamp_counts_its_passes_and_a_jump_says_where_it_went() {
    let mut watch = Watch::default();
    said(&mut watch, seen(0, 0.0));
    said(&mut watch, seen(7_990, 7.99));
    assert_eq!(said(&mut watch, seen(8_010, 0.01)), [place(0.01, 1.0), section("Verse", 2)]);
    assert_eq!(said(&mut watch, seen(9_000, 8.0)), [place(8.0, 1.0), section("Chorus", 1)]);
    let faster = Seen {
        speed: 1.05,
        ..seen(9_100, 8.1)
    };
    assert_eq!(said(&mut watch, faster), [place(8.1, 1.05)]);
}

#[test]
fn the_next_song_counts_its_own_sections() {
    let mut watch = Watch::default();
    said(&mut watch, seen(0, 0.0));
    let next = Seen {
        song: (2, "Closer"),
        ..seen(1_000, 0.0)
    };
    let begun = Kind::Song {
        entry: 2,
        title: "Closer".into(),
    };
    assert_eq!(said(&mut watch, next), [begun, place(0.0, 1.0), section("Verse", 1)]);
}

#[test]
fn health_is_asked_for_once_a_bar_and_at_a_gap() {
    let mut watch = Watch::default();
    let bar = Bar {
        load: 40.0,
        over: 1,
        ..Bar::default()
    };
    let mut asked = 0;
    let mut bars = 0;
    for ms in (0..8_000).step_by(10) {
        let said = watch.look(&seen(ms, ms as f64 / 1_000.0), sections, || {
            asked += 1;
            Some(bar)
        });
        bars += said.iter().filter(|kind| matches!(kind, Kind::Bar(_))).count();
    }
    assert_eq!((asked, bars), (4, 4));
    let gap = Seen {
        gaps: 2,
        ..seen(8_000 - 5, 7.995)
    };
    let mut of_it = watch.look(&gap, sections, || Some(bar));
    of_it.retain(|kind| !matches!(kind, Kind::Tempo(_)));
    let expected = Kind::Gap {
        count: 2,
        cause: Cause::LateBlock,
    };
    assert_eq!(of_it, [expected, Kind::Bar(bar)]);
}

#[test]
fn an_unplugged_card_is_one_line_and_one_gap() {
    let mut watch = Watch::default();
    said(&mut watch, seen(0, 0.0));
    let gone = |frame, at| Seen {
        lost: true,
        gaps: 1,
        ..seen(frame, at)
    };
    let gap = Kind::Gap {
        count: 1,
        cause: Cause::DeviceLost,
    };
    assert_eq!(said(&mut watch, gone(100, 0.1)), [Kind::Device { lost: true }, gap]);
    assert_eq!(said(&mut watch, gone(200, 0.2)), []);
    let back = Seen { gaps: 1, ..seen(300, 0.3) };
    assert_eq!(said(&mut watch, back), [Kind::Device { lost: false }]);
}

#[test]
fn a_gaps_cause_is_what_went_wrong_nearest_to_it() {
    let bar = |over, late, waited, reads| Bar {
        load: 0.0,
        over,
        late,
        waited,
        reads,
    };
    let said = [
        (true, bar(1, 1, 1, 1), Cause::DeviceLost),
        (false, bar(1, 1, 1, 1), Cause::DiskLate),
        (false, bar(1, 1, 1, 0), Cause::WorkerWaited),
        (false, bar(1, 1, 0, 0), Cause::LateBlock),
        (false, bar(0, 1, 1, 0), Cause::LateWake),
        (false, bar(0, 0, 1, 0), Cause::Unknown),
    ];
    for (lost, bar, expected) in said {
        assert_eq!(cause(lost, &bar), expected, "{lost} {bar:?}");
    }
}

#[test]
fn a_report_says_each_songs_length_sections_and_gaps() {
    let song = |entry, title: &str| Kind::Song {
        entry,
        title: title.into(),
    };
    let bar = |load| Kind::Bar(Bar { load, ..Bar::default() });
    let show = report(&lines(vec![
        Kind::Set { name: "Friday".into() },
        song(1, "Opener"),
        section("Verse", 1),
        section("Verse", 2),
        section("Chorus", 1),
        bar(20.0),
        song(2, "Closer"),
        Kind::Gap {
            count: 2,
            cause: Cause::LateBlock,
        },
        bar(90.0),
        Kind::Action {
            name: "track.add_track".into(),
            by: "Ann".into(),
            refused: Some("the show is on".into()),
        },
        Kind::End,
    ]));
    assert_eq!((show.set.as_str(), show.seconds, show.ended), ("Friday", 10.0, true));
    assert_eq!((show.fullest, show.refused, show.lost_lines), (90.0, 1, 0));
    let songs: Vec<_> = show
        .songs
        .iter()
        .map(|song| (song.title.as_str(), song.seconds, song.gaps, song.fullest))
        .collect();
    assert_eq!(songs, [("Opener", 5.0, 0, 20.0), ("Closer", 4.0, 2, 90.0)]);
    assert_eq!(show.songs[0].sections, [("Verse".into(), 2), ("Chorus".into(), 1)]);
    let gaps: Vec<_> = show.gaps.iter().map(|gap| (gap.at, gap.song.as_str(), gap.count)).collect();
    assert_eq!(gaps, [(7_000, "Closer", 2)]);
    assert_eq!(report(&[]), Default::default());
}

#[test]
fn a_line_as_json_says_its_kind_beside_its_time() {
    let line = Line {
        frame: 3,
        wall: 4,
        kind: section("Verse", 1),
    };
    let json = serde_json::to_value(&line).expect("json");
    assert_eq!(
        json,
        serde_json::json!({"frame": 3, "wall": 4, "kind": "section", "name": "Verse", "pass": 1})
    );
    assert_eq!(serde_json::from_value::<Line>(json).expect("back"), line);
}
