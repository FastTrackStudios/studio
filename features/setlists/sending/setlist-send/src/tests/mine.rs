//! What a musician's page lists: each song, their charts, the key they read.

use crate::mine;
use people::PersonKey;
use setlist::{Details, Entry, EntryId, Lineup, Piece, Position, Setlist, SetlistId, Setlists, Transition};
use song::{Library, PartChart, Placed, RelativePath, Song, SongId, Written};
use song_key::Key;

fn path(text: &str) -> RelativePath {
    RelativePath::new(text).expect("a path inside the folder")
}

fn entry(id: u64, piece: Piece) -> Entry {
    Entry {
        id: EntryId(id),
        piece,
        notes: String::new(),
        colour: None,
        transition: Transition::Stop,
    }
}

/// Know Me (in D), a section, Drive (played in E), Gone (not in the
/// library). Sam plays sax all set.
fn set() -> Setlist {
    Setlist {
        id: SetlistId("sunday".into()),
        name: "Sunday".into(),
        details: Details {
            lineup: Lineup {
                positions: vec![Position::held("sax", "sam")],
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
                    artist: Some("The Band".into()),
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
    let know_me = Song {
        key: Some(Key::major(2)),
        chart: Some(path("Know Me.kf")),
        ..Song::titled("Know Me")
    };
    let drive = Song {
        key: Some(Key::major(2)),
        chart: Some(path("Drive.kf")),
        parts: vec![PartChart {
            seat: "sax".into(),
            chart: path("Drive - Alto.kf"),
            written: Written::Eb,
            instead: false,
        }],
        ..Song::titled("Drive")
    };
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
fn each_song_in_order_with_the_charts_its_player_gets() {
    let sam = PersonKey::new("sam");
    let songs = mine::songs(&set(), &library(), Some(&sam));
    let titles: Vec<&str> = songs.iter().map(|song| song.title.as_str()).collect();
    assert_eq!(titles, ["Know Me", "Drive", "Gone"]);
    assert_eq!(songs.iter().map(|song| song.n).collect::<Vec<_>>(), [0, 1, 2]);

    // Know Me: the master rhythm chart, in the song's key.
    assert_eq!(songs[0].key.as_deref(), Some("D"));
    assert_eq!(songs[0].charts.len(), 1);
    assert!(songs[0].charts[0].master);
    assert_eq!(songs[0].charts[0].path, Some(path("Know Me/Know Me.kf")));

    // Drive, played in E: the master in E, and the alto part read in Db
    // (a major sixth up, with the fewest accidentals).
    assert_eq!(songs[1].key.as_deref(), Some("E"));
    assert_eq!(songs[1].artist.as_deref(), Some("The Band"));
    let labels: Vec<&str> = songs[1].charts.iter().map(|chart| chart.label.as_str()).collect();
    assert_eq!(labels, ["Master Rhythm", "Sax"]);
    assert_eq!(songs[1].charts[0].reads_in.as_deref(), Some("E"));
    let alto = &songs[1].charts[1];
    assert!(!alto.master);
    assert_eq!(alto.path, Some(path("Drive/Drive - Alto.kf")));
    assert_eq!(alto.written.map(|key| key.root), Some(1));
    assert_eq!(alto.reads_in.as_deref(), Some("Db"));

    // Gone isn't in the library: listed, with nothing to open.
    assert!(songs[2].charts.is_empty());
}

#[test]
fn a_song_with_no_chart_file_has_its_sessions_chart_as_master() {
    let library = Library::from_songs([Placed {
        folder: path("Know Me"),
        song: Song::titled("Know Me"),
    }]);
    let songs = mine::songs(&set(), &library, Some(&PersonKey::new("sam")));
    let master = &songs[0].charts[0];
    assert!(master.master && master.session);
    assert_eq!(master.path, None);
}

#[test]
fn everyones_link_gets_the_master_charts() {
    let songs = mine::songs(&set(), &library(), None);
    let labels: Vec<Vec<&str>> = songs
        .iter()
        .map(|song| song.charts.iter().map(|chart| chart.label.as_str()).collect())
        .collect();
    assert_eq!(labels, [vec!["Master Rhythm"], vec!["Master Rhythm"], vec![]]);
}

#[test]
fn the_page_says_who_it_is_for_and_what_they_play() {
    let sam = PersonKey::new("sam");
    assert_eq!(
        mine::who(&set(), &Setlists::default(), Some(&sam)),
        ("sam".to_owned(), vec!["Sax".to_owned()])
    );
    assert_eq!(mine::who(&set(), &Setlists::default(), None).0, "Everyone");
}
