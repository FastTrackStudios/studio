use people::PersonKey;
use setlist::{Details, Entry, EntryId, Holder, Lineup, Piece, Position, Setlist, SetlistId, Takes, Transition};
use song::{Library, PartChart, Placed, RelativePath, Song, SongId, Written};
use song_key::Key;

use super::*;

fn path(text: &str) -> RelativePath {
    RelativePath::new(text).expect("a path inside the folder")
}

const D: Key = Key::major(2);

fn part(seat: &str, chart: &str, written: Written, instead: bool) -> PartChart {
    PartChart {
        seat: seat.into(),
        chart: path(chart),
        written,
        instead,
    }
}

/// "Know Me" in D, with its master rhythm chart and the given parts.
fn know_me(parts: Vec<PartChart>) -> Song {
    Song {
        key: Some(D),
        chart: Some(path("Know Me.kf")),
        parts,
        ..Song::titled("Know Me")
    }
}

fn kinds(charts: &[ChartFor]) -> Vec<ChartKind> {
    charts.iter().map(|chart| chart.kind.clone()).collect()
}

fn seat(name: &str) -> ChartKind {
    ChartKind::Part { seat: name.into() }
}

const NONE: [&str; 0] = [];

#[test]
fn everyone_gets_the_master_rhythm_chart_in_the_sets_key() {
    let song = know_me(vec![part("bass", "Bass.kf", Written::Concert, false)]);
    let charts = charts_for(&song, None, &NONE);
    assert_eq!(
        charts,
        [ChartFor {
            kind: ChartKind::MasterRhythm,
            label: "Master Rhythm".into(),
            chart: path("Know Me.kf"),
            concert_key: Some(D),
            written_key: Some(D),
        }]
    );
    assert_eq!(kinds(&charts_for(&song, None, &["guitar"])), [ChartKind::MasterRhythm]);
    let in_e = charts_for(&song, Some(Key::major(4)), &["guitar"]);
    assert_eq!(
        (in_e[0].concert_key, in_e[0].written_key),
        (Some(Key::major(4)), Some(Key::major(4)))
    );
}

#[test]
fn a_part_chart_comes_as_well_as_the_master() {
    let song = know_me(vec![
        part("bass", "Bass.kf", Written::Concert, false),
        part("keys", "Keys.kf", Written::Concert, false),
    ]);
    let charts = charts_for(&song, None, &["bass"]);
    assert_eq!(kinds(&charts), [ChartKind::MasterRhythm, seat("bass")]);
    assert_eq!(charts[1].label, "Bass");
    assert_eq!(charts[1].chart, path("Bass.kf"));
    assert_eq!((charts[1].concert_key, charts[1].written_key), (Some(D), Some(D)));
}

#[test]
fn a_part_chart_instead_replaces_the_master_unless_another_seat_needs_it() {
    let song = know_me(vec![part("sax", "Alto.kf", Written::Eb, true)]);
    assert_eq!(kinds(&charts_for(&song, None, &["sax"])), [seat("sax")]);
    // On BGV as well, with no part of its own: the master rhythm chart too.
    assert_eq!(
        kinds(&charts_for(&song, None, &["sax", "bgv"])),
        [ChartKind::MasterRhythm, seat("sax")]
    );
}

#[test]
fn a_transposing_instrument_reads_its_own_key() {
    let song = know_me(vec![
        part("trumpet", "Trumpet.kf", Written::Bb, false),
        part("sax", "Alto.kf", Written::Eb, false),
        part("horn", "Horn.kf", Written::F, false),
    ]);
    let charts = charts_for(&song, None, &["trumpet", "sax", "horn"]);
    let written: Vec<&str> = charts
        .iter()
        .filter_map(|chart| chart.written_key.map(|key| key.root_name()))
        .collect();
    // Concert D: master D, B♭ trumpet E, E♭ alto B, F horn A.
    assert_eq!(written, ["D", "E", "B", "A"]);
    assert!(charts.iter().all(|chart| chart.concert_key == Some(D)));
    // The entry's key wins over the song's: concert E♭, a B♭ trumpet reads F.
    let in_eb = charts_for(&song, Some(Key::major(3)), &["trumpet"]);
    assert_eq!(in_eb[1].written_key.map(|key| key.root_name()), Some("F"));
}

#[test]
fn a_written_key_is_spelled_with_the_fewest_accidentals() {
    // Concert E for a B♭ instrument is F♯ (6 sharps), not G♭... a tie,
    // which goes sharp; concert A♭ is B♭ (2 flats); a minor key stays minor.
    assert_eq!(transposed(Key::major(4), 2).root_name(), "F#");
    assert_eq!(transposed(Key::major(8), 2).root_name(), "Bb");
    assert_eq!(
        transposed(Key::minor(7), 9),
        Key {
            root: 4,
            minor: true,
            sharps: true
        }
    );
    assert_eq!(transposed(Key::major(1), 2).root_name(), "Eb");
}

#[test]
fn no_key_known_reads_in_no_key() {
    let song = Song {
        key: None,
        ..know_me(vec![part("trumpet", "Trumpet.kf", Written::Bb, false)])
    };
    let charts = charts_for(&song, None, &["trumpet"]);
    assert!(
        charts
            .iter()
            .all(|chart| chart.concert_key.is_none() && chart.written_key.is_none())
    );
}

#[test]
fn a_song_with_no_chart_gives_nothing() {
    let song = Song {
        chart: None,
        ..know_me(Vec::new())
    };
    assert_eq!(charts_for(&song, None, &["bass"]), []);
    // Its part charts still go to their seats.
    let song = Song {
        chart: None,
        ..know_me(vec![part("bass", "Bass.kf", Written::Concert, false)])
    };
    assert_eq!(kinds(&charts_for(&song, None, &["bass"])), [seat("bass")]);
}

#[test]
fn a_seat_is_named_from_the_vocabulary_else_its_id_as_words() {
    assert_eq!(seat_label("bass"), "Bass");
    assert_eq!(seat_label("acoustic-guitar"), "Acoustic");
    assert_eq!(seat_label("alto-sax"), "Alto sax");
    assert_eq!(seat_label(""), "");
}

// ── a set ───────────────────────────────────────────────────────────────

fn entry(id: u64, piece: Piece) -> Entry {
    Entry {
        id: EntryId(id),
        piece,
        notes: String::new(),
        colour: None,
        transition: Transition::Stop,
    }
}

fn sam() -> PersonKey {
    PersonKey::new("sam")
}

fn lee() -> PersonKey {
    PersonKey::new("lee")
}

/// Know Me (1), a section (2), Drive (3, in E), Gone (4, not in the
/// library). Sam plays bass all set, and sax on Drive only; trumpet is
/// Sam's until Drive, then Lee's.
fn set() -> Setlist {
    let sax = Position {
        songs: vec![EntryId(3)],
        ..Position::held("sax", "sam")
    };
    let trumpet = Position {
        holders: vec![
            Holder {
                person: sam(),
                from: Takes::Start,
            },
            Holder {
                person: lee(),
                from: Takes::At { entry: EntryId(3) },
            },
        ],
        ..Position::held("trumpet", "sam")
    };
    Setlist {
        id: SetlistId("sunday".into()),
        name: "Sunday".into(),
        details: Details {
            lineup: Lineup {
                positions: vec![Position::held("bass", "sam"), sax, trumpet],
                players: Vec::new(),
            },
            ..Details::default()
        },
        entries: vec![
            entry(1, Piece::song(SongId("know-me".into()), "Know Me")),
            entry(2, Piece::Section { name: "Top Set".into() }),
            entry(
                3,
                Piece::Song {
                    song: SongId("drive".into()),
                    title: "Drive".into(),
                    artist: None,
                    arrangement: None,
                    key: Some(Key::major(4)),
                    tempo: None,
                    part: None,
                    plan: setlist::SongPlan::default(),
                },
            ),
            entry(4, Piece::song(SongId("gone".into()), "Gone")),
        ],
    }
}

fn library() -> Library {
    let drive = Song {
        chart: Some(path("Drive.kf")),
        key: Some(D),
        parts: vec![
            part("sax", "Drive - Alto.kf", Written::Eb, true),
            part("trumpet", "Drive - Trumpet.kf", Written::Bb, false),
        ],
        ..Song::titled("Drive")
    };
    let know_me = know_me(vec![
        part("bass", "Bass.kf", Written::Concert, false),
        part("sax", "Alto.kf", Written::Eb, true),
    ]);
    Library::from_songs([
        Placed {
            folder: path("Know Me"),
            song: know_me,
        },
        Placed {
            folder: path("Drive"),
            song: drive,
        },
    ])
}

#[test]
fn a_seat_played_on_some_songs_or_handed_over_is_theirs_only_there() {
    let set = set();
    assert_eq!(seats_of(&set, EntryId(1), &sam()), ["bass", "trumpet"]);
    assert_eq!(seats_of(&set, EntryId(3), &sam()), ["bass", "sax"]);
    assert_eq!(seats_of(&set, EntryId(3), &lee()), ["trumpet"]);
    assert_eq!(seats_of(&set, EntryId(1), &lee()), Vec::<String>::new());
    assert_eq!(seats_of(&set, EntryId(9), &sam()), Vec::<String>::new());
}

#[test]
fn a_person_gets_their_seats_charts_song_by_song() {
    let got = set_for(&set(), &library(), Some(&sam()));
    let entries: Vec<u64> = got.iter().map(|song| song.entry.0).collect();
    assert_eq!(entries, [1, 3, 4]);
    // Know Me: bass as well as the master; not on sax there.
    assert_eq!(kinds(&got[0].charts), [ChartKind::MasterRhythm, seat("bass")]);
    assert_eq!(got[0].folder, Some(path("Know Me")));
    // Drive in E: bass needs the master; the alto part, in D♭ (5 flats, not C♯'s 7).
    assert_eq!(kinds(&got[1].charts), [ChartKind::MasterRhythm, seat("sax")]);
    assert_eq!(got[1].charts[1].written_key.map(|key| key.root_name()), Some("Db"));
    // Gone isn't in the library: nothing to send, not a panic.
    assert_eq!(
        (got[2].song.0.as_str(), got[2].folder.as_ref(), got[2].charts.len()),
        ("gone", None, 0)
    );
    // Lee takes trumpet at Drive: its part, in F#, beside the master.
    let lee_got = set_for(&set(), &library(), Some(&lee()));
    assert_eq!(kinds(&lee_got[0].charts), [ChartKind::MasterRhythm]);
    assert_eq!(kinds(&lee_got[1].charts), [ChartKind::MasterRhythm, seat("trumpet")]);
    assert_eq!(lee_got[1].charts[1].written_key.map(|key| key.root_name()), Some("F#"));
}

#[test]
fn everyone_gets_the_master_alone() {
    let got = set_for(&set(), &library(), None);
    let charts: Vec<Vec<ChartKind>> = got.iter().map(|song| kinds(&song.charts)).collect();
    assert_eq!(charts, [vec![ChartKind::MasterRhythm], vec![ChartKind::MasterRhythm], vec![]]);
    assert_eq!(got[1].charts[0].concert_key, Some(Key::major(4)));
}
