//! A song's plan for the date: every choice, every refusal, and what a set
//! still needs.

use alloc::{string::ToString, vec, vec::Vec};

use people::{Person, PersonKey};
use song::{PartChart, Placed, Song, SongId, Written};

use super::*;
use crate::{Details, Holder, Lineup, Position, SetlistAction, SetlistId, Setlists, Takes};

fn sunday() -> SetlistId {
    SetlistId("sunday".into())
}

fn path(text: &str) -> RelativePath {
    RelativePath::new(text).expect("a path")
}

/// Know Me has its master chart, Neon Hills only a bass part, Slow River
/// nothing to read and no session.
fn library() -> Library {
    let placed = |song: Song| Placed {
        folder: path(&song.title),
        song,
    };
    let bass = PartChart {
        seat: "bass".into(),
        chart: path("Bass.kf"),
        written: Written::Concert,
        instead: false,
    };
    Library::from_songs([
        placed(Song {
            chart: Some(path("Know Me.kf")),
            ..Song::titled("Know Me")
        }),
        placed(Song {
            parts: vec![bass],
            ..Song::titled("Neon Hills")
        }),
        placed(Song {
            session: None,
            ..Song::titled("Slow River")
        }),
    ])
}

fn run(state: &Setlists, action: SetlistAction) -> Setlists {
    state.apply(&action, &library()).unwrap_or_else(|why| panic!("{action:?}: {why}"))
}

fn refused(state: &Setlists, action: SetlistAction) -> SetlistError {
    state.apply(&action, &library()).expect_err("it's refused")
}

/// A section (entry 1), then the three songs (2, 3, 4).
fn planned() -> Setlists {
    let create = SetlistAction::CreateSetlist {
        id: sunday(),
        name: "Sunday".into(),
        details: Details::default(),
    };
    let pieces = [
        Piece::Section { name: "Top".into() },
        Piece::song(SongId("know-me".into()), ""),
        Piece::song(SongId("neon-hills".into()), ""),
        Piece::song(SongId("slow-river".into()), ""),
    ];
    let add = |piece| SetlistAction::AddEntry {
        setlist: sunday(),
        piece,
        at: None,
    };
    pieces
        .into_iter()
        .map(add)
        .fold(run(&Setlists::default(), create), |state, action| run(&state, action))
}

fn plan(state: &Setlists, entry: u64) -> SongPlan {
    match &state
        .get(&sunday())
        .and_then(|set| set.entry(EntryId(entry)))
        .expect("the entry")
        .piece
    {
        Piece::Song { plan, .. } => plan.clone(),
        Piece::Section { .. } | Piece::Item { .. } => panic!("entry {entry} isn't a song"),
    }
}

fn lead() -> PresetRef {
    PresetRef {
        library: "user".into(),
        path: path("Chains/Lead"),
    }
}

/// Each action on entry `entry`, choosing something.
fn choices(entry: u64) -> Vec<SetlistAction> {
    let (setlist, entry) = (sunday(), EntryId(entry));
    vec![
        SetlistAction::SetEntryTempo {
            setlist: setlist.clone(),
            entry,
            tempo: Some(71.5),
        },
        SetlistAction::SetEntryHears {
            setlist: setlist.clone(),
            entry,
            hears: Hears {
                guide: false,
                tracks: Tracks::Only {
                    groups: vec!["Keys".into()],
                },
                ..Hears::default()
            },
        },
        SetlistAction::SetEntryRig {
            setlist: setlist.clone(),
            entry,
            seat: SeatId::new("guitar"),
            preset: Some(lead()),
        },
        SetlistAction::SetEntryShow {
            setlist: setlist.clone(),
            entry,
            show: ShowChoice::Busk,
        },
        SetlistAction::SetEntryWords {
            setlist: setlist.clone(),
            entry,
            words: Words::LyricsAndTitles,
        },
        SetlistAction::SetEntryCapo {
            setlist: setlist.clone(),
            entry,
            capo: 2,
        },
        SetlistAction::SetEntryCountIn {
            setlist,
            entry,
            bars: Some(1),
        },
    ]
}

#[test]
fn each_choice_changes_its_own_part_of_one_songs_plan() {
    let state = planned();
    assert!(plan(&state, 2).is_default(), "a song added asks for nothing");
    let state = choices(2).into_iter().fold(state, |state, action| run(&state, action));
    let expected = SongPlan {
        album: Default::default(),
        hears: Hears {
            click: true,
            guide: false,
            tracks: Tracks::Only {
                groups: vec!["Keys".into()],
            },
        },
        rigs: vec![SeatRig {
            seat: SeatId::new("guitar"),
            preset: lead(),
        }],
        show: ShowChoice::Busk,
        words: Words::LyricsAndTitles,
        capo: 2,
        count_in: Some(1),
        reference: String::new(),
        stems: Vec::new(),
        patches: Vec::new(),
        timecode: None,
        pad: None,
    };
    assert_eq!(plan(&state, 2), expected);
    assert_eq!(plan(&state, 2).rig(&SeatId::new("guitar")), Some(&lead()));
    assert!(plan(&state, 3).is_default(), "the other songs are as they were");
    let tempo = |state: &Setlists| match &state.get(&sunday()).expect("the set").entries[1].piece {
        Piece::Song { tempo, .. } => *tempo,
        Piece::Section { .. } | Piece::Item { .. } => None,
    };
    assert_eq!(tempo(&state), Some(71.5));
    let back = SetlistAction::SetEntryTempo {
        setlist: sunday(),
        entry: EntryId(2),
        tempo: None,
    };
    assert_eq!(tempo(&run(&state, back)), None);
    // A seat's rig changed, then given back.
    let rig = |preset| SetlistAction::SetEntryRig {
        setlist: sunday(),
        entry: EntryId(2),
        seat: SeatId::new("guitar"),
        preset,
    };
    let clean = PresetRef {
        path: path("Chains/Clean"),
        ..lead()
    };
    let state = run(&state, rig(Some(clean.clone())));
    assert_eq!(plan(&state, 2).rigs.len(), 1);
    assert_eq!(plan(&state, 2).rig(&SeatId::new("guitar")), Some(&clean));
    assert_eq!(plan(&run(&state, rig(None)), 2).rigs, []);
}

#[test]
fn a_choice_is_refused_for_what_isnt_a_song_or_isnt_there() {
    let state = planned();
    for action in choices(1) {
        assert_eq!(refused(&state, action), SetlistError::NotASong { entry: EntryId(1) });
    }
    for action in choices(9) {
        let gone = SetlistError::NoSuchEntry {
            setlist: sunday(),
            entry: EntryId(9),
        };
        assert_eq!(refused(&state, action), gone);
    }
}

#[test]
fn a_choice_is_refused_for_what_it_cant_hold() {
    let state = planned();
    let (setlist, entry) = (sunday, EntryId(2));
    let tempo = |bpm| SetlistAction::SetEntryTempo {
        setlist: setlist(),
        entry,
        tempo: Some(bpm),
    };
    assert_eq!(refused(&state, tempo(0.0)), SetlistError::NotATempo { bpm: 0.0 });
    let capo = |capo| SetlistAction::SetEntryCapo {
        setlist: setlist(),
        entry,
        capo,
    };
    run(&state, capo(CAPO_MAX));
    assert_eq!(refused(&state, capo(CAPO_MAX + 1)), SetlistError::NotACapo { fret: CAPO_MAX + 1 });
    let count = |bars| SetlistAction::SetEntryCountIn {
        setlist: setlist(),
        entry,
        bars: Some(bars),
    };
    run(&state, count(COUNT_IN_MAX));
    assert_eq!(
        refused(&state, count(COUNT_IN_MAX + 1)),
        SetlistError::NotACountIn { bars: COUNT_IN_MAX + 1 }
    );
    for groups in [vec![], vec!["Keys".to_string(), " ".to_string()]] {
        let hears = Hears {
            tracks: Tracks::Only { groups },
            ..Hears::default()
        };
        let action = SetlistAction::SetEntryHears {
            setlist: setlist(),
            entry,
            hears,
        };
        assert_eq!(refused(&state, action), SetlistError::NoTracksNamed);
    }
    let rig = |seat: &str, library: &str| SetlistAction::SetEntryRig {
        setlist: setlist(),
        entry,
        seat: SeatId::new(seat),
        preset: Some(PresetRef {
            library: library.into(),
            ..lead()
        }),
    };
    let kazoo = people::PeopleError::NoSuchSeat {
        seat: SeatId::new("kazoo"),
    };
    assert_eq!(refused(&state, rig("kazoo", "user")), kazoo.into());
    assert_eq!(
        refused(&state, rig("guitar", "my library")),
        SetlistError::NotAnId { id: "my library".into() }
    );
    let one = SeatRig {
        seat: SeatId::new("guitar"),
        preset: lead(),
    };
    let twice = Piece::Song {
        song: SongId("know-me".into()),
        title: String::new(),
        artist: None,
        arrangement: None,
        key: None,
        tempo: None,
        part: None,
        plan: SongPlan {
            rigs: vec![one.clone(), one],
            ..SongPlan::default()
        },
    };
    let add = SetlistAction::AddEntry {
        setlist: setlist(),
        piece: twice,
        at: None,
    };
    assert_eq!(
        refused(&state, add),
        SetlistError::RigTwice {
            seat: SeatId::new("guitar")
        }
    );
}

fn reference(title: &str, at: Option<usize>) -> SetlistAction {
    SetlistAction::AddReferenceSong {
        setlist: sunday(),
        title: title.into(),
        artist: Some("The Band".into()),
        reference: "https://example.com/listen".into(),
        at,
    }
}

#[test]
fn a_reference_song_entry_shows_its_title_when_the_song_is_not_here() {
    let state = run(&planned(), reference(" Paper Boats ", Some(1)));
    let set = state.get(&sunday()).expect("the set");
    let entry = &set.entries[1];
    let Piece::Song {
        song, title, artist, plan, ..
    } = &entry.piece
    else {
        panic!("a song");
    };
    assert_eq!(
        (song.0.as_str(), title.as_str(), artist.as_deref()),
        ("reference:paper-boats", "Paper Boats", Some("The Band"))
    );
    assert_eq!(plan.reference, "https://example.com/listen");
    assert_eq!(entry.id, EntryId(5));
    let missing = Gap::SongNotHere {
        entry: entry.id,
        title: "Paper Boats".into(),
        why: NotHere::NotInLibrary,
    };
    assert!(gaps(set, &library()).contains(&missing));
    // Once a song of that title is made, the entry is it.
    let made = Library::from_songs([Placed {
        folder: path("Paper Boats"),
        song: Song::titled("Paper Boats"),
    }]);
    assert!(!gaps(set, &made).contains(&missing));
}

#[test]
fn a_reference_to_a_song_the_library_has_is_that_song() {
    let state = run(&planned(), reference("know me", None));
    let last = state.get(&sunday()).and_then(|set| set.entries.last()).expect("added");
    let Piece::Song { song, title, artist, .. } = &last.piece else {
        panic!("a song");
    };
    assert_eq!(
        (song.0.as_str(), title.as_str(), artist.as_deref()),
        ("know-me", "Know Me", Some("The Band"))
    );
}

#[test]
fn a_reference_song_is_refused_with_no_title_or_past_the_end() {
    let state = planned();
    assert_eq!(refused(&state, reference(" ", None)), SetlistError::NoName);
    assert_eq!(
        refused(&state, reference("Paper Boats", Some(9))),
        SetlistError::PastTheEnd { at: 9, len: 4 }
    );
}

/// An id holds only a title's ASCII letters: another song's is never taken
/// for it.
#[test]
fn a_reference_is_never_taken_for_another_song() {
    let ids = |titles: &[&str]| {
        let state = titles.iter().fold(planned(), |state, title| run(&state, reference(title, None)));
        let entries = state.get(&sunday()).expect("the set").entries.clone();
        entries[4..]
            .iter()
            .map(|entry| (entry.song().expect("a song").0.clone(), entry.piece.title()))
            .collect::<Vec<_>>()
    };
    let named = |id: &str, title: &str| (id.to_string(), title.to_string());
    assert_eq!(
        ids(&["Know Me 愛"]),
        [named("reference:know-me", "Know Me 愛")],
        "not the library's Know Me"
    );
    assert_eq!(ids(&["KNOW ME!"]), [named("know-me", "Know Me")], "punctuation aside, it is");
    let (love, dream) = (named("reference:song", "愛"), named("reference:song-2", "夢"));
    assert_eq!(ids(&["愛", "夢", "愛"]), [love.clone(), dream, love]);
    // No song can have such an id, whatever the library is given.
    assert!(!SongId("reference:love".into()).is_valid());
    // Nor once that other song joins the library.
    let state = run(&planned(), reference("愛 Love", None));
    let love = Library::from_songs([Placed {
        folder: path("Love"),
        song: Song::titled("Love"),
    }]);
    let missing = gaps(state.get(&sunday()).expect("the set"), &love);
    assert!(
        missing.iter().any(|gap| gap.to_string() == "愛 Love: not in the library"),
        "{missing:?}"
    );
}

fn seated(positions: Vec<Position>) -> Setlist {
    let mut state = planned();
    for (key, name) in [("amy", "Amy"), ("lee", "Lee"), ("tess", "Tess")] {
        state = run(
            &state,
            SetlistAction::PutPerson {
                person: Person::named(key, name),
            },
        );
    }
    let lineup = Lineup {
        positions,
        players: Vec::new(),
    };
    let state = run(&state, SetlistAction::SetLineup { setlist: sunday(), lineup });
    state.get(&sunday()).cloned().expect("the set")
}

fn said(set: &Setlist) -> Vec<String> {
    gaps(set, &library()).iter().map(ToString::to_string).collect()
}

#[test]
fn an_open_seat_is_a_gap() {
    let open = |seat: &str| Position {
        holders: Vec::new(),
        ..Position::held(seat, "amy")
    };
    let from_neon_hills = Position {
        holders: vec![Holder {
            person: PersonKey::new("lee"),
            from: Takes::At { entry: EntryId(3) },
        }],
        ..Position::held("monitors", "lee")
    };
    let set = seated(vec![open("drums"), from_neon_hills, Position::held("foh", "tess")]);
    assert_eq!(
        said(&set),
        [
            "Drums: nobody",
            "Monitors: nobody on 1 of 3 songs",
            "Slow River: no session yet",
            "Drums: 2 of 3 songs have no chart",
        ]
    );
    // A set with a lineup and no songs yet still needs its drummer.
    let empty = Setlist {
        entries: Vec::new(),
        ..seated(vec![open("drums")])
    };
    assert_eq!(said(&empty), ["Drums: nobody"]);
}

#[test]
fn a_part_or_the_master_chart_is_something_to_read() {
    let violin = Position {
        number: 2,
        songs: vec![EntryId(2), EntryId(3)],
        ..Position::held("violin", "amy")
    };
    let set = seated(vec![Position::held("bass", "lee"), violin, Position::held("foh", "tess")]);
    assert_eq!(
        said(&set),
        [
            "Slow River: no session yet",
            "Bass: 1 of 3 songs have no chart",
            "Violin 2: 1 of 2 songs have no chart",
        ],
        "only what each one plays, and FOH reads none"
    );
}

#[test]
fn a_plan_that_asks_for_nothing_isnt_in_an_entrys_json() {
    let song = Piece::song(SongId("know-me".into()), "Know Me");
    let json = serde_json::to_value(&song).expect("it's written");
    assert!(json.get("plan").is_none(), "{json}");
    assert_eq!(serde_json::from_value::<Piece>(json).expect("it reads"), song);
    let hears: Hears = serde_json::from_str(r#"{"click":false,"guide":false,"tracks":{"play":"none"}}"#).expect("it reads");
    assert_eq!(hears, Hears::NOTHING);
}

#[test]
fn album_settings_and_bounds_belong_to_one_occurrence() {
    let state = planned();
    let change = |end, drive| SetlistAction::SetEntryMaster {
        setlist: sunday(),
        entry: EntryId(2),
        part: Some(crate::Part { start: 1.0, end }),
        album: crate::AlbumTrack {
            drive_tenths_db: Some(drive),
            gap_ms: 400,
            ..Default::default()
        },
    };
    let updated = run(&state, change(31.25, -20));
    assert_eq!(plan(&updated, 2).album.gap_ms, 400);
    assert!(plan(&updated, 3).album.is_default());
    assert_eq!(refused(&state, change(1.0, 0)), SetlistError::InvalidMaster);
    assert_eq!(refused(&state, change(2.0, 241)), SetlistError::InvalidMaster);
}

#[test]
fn a_songs_name_leaves_out_the_folder_its_mix_is_in() {
    for (title, name) in [
        ("Shore · Mix", "Shore"),
        ("Another_song Mix", "Another song"),
        ("Shore", "Shore"),
        ("Mix", "Mix"),
        ("Shore · Edited drums", "Shore · Edited drums"),
    ] {
        assert_eq!(crate::song_name(title), name);
    }
}

#[test]
fn a_songs_timecode_is_read_as_its_written_and_nothing_else_is() {
    let at: SongTimecode = "01:02:03;04".parse().expect("drop-frame's too");
    assert_eq!(String::from(at), "01:02:03:04");
    let json = serde_json::to_string(&at).expect("plain data");
    assert_eq!(json, r#""01:02:03:04""#);
    assert_eq!(serde_json::from_str::<SongTimecode>(&json).expect("read back"), at);
    for wrong in [
        "",
        "1",
        "01:00:00",
        "24:00:00:00",
        "01:60:00:00",
        "01:00:00:30",
        "01:00:00:00:00",
        "an hour",
    ] {
        assert_eq!(wrong.parse::<SongTimecode>(), Err(NotATimecode(wrong.into())), "{wrong}");
    }
}
