use crate::model::{
    Chart, JoinCode, JoinCodeError, Library, Open, Reading, Set, Show, Song, TRANSPOSE_MAX, followed, key_moved, key_of, transposed,
};

const CHART: &str = "Steady Ground\n#G 4/4 72bpm\n\nVS 4\nG C Em D\n";

fn song(entry: u64, title: &str) -> Song {
    Song {
        entry,
        title: title.into(),
        charts: vec![Chart {
            label: "Master Rhythm".into(),
            text: CHART.into(),
            page: chart::ChartPage::default(),
            tempo: tempo_map::TempoMap::default(),
        }],
    }
}

fn library() -> Library {
    Library {
        sets: vec![
            Set {
                id: "sunday".into(),
                name: "Sunday".into(),
                when: None,
                songs: vec![song(1, "Steady Ground"), song(2, "Paper Boats")],
            },
            Set {
                id: "thursday".into(),
                name: "Thursday".into(),
                when: None,
                songs: vec![song(7, "Harbor Lights"), song(2, "Paper Boats")],
            },
        ],
    }
}

#[test]
fn a_set_is_stepped_through_and_stays_inside_it() {
    let library = library();
    let open = Open::default();
    assert_eq!(open.next(&library), Open { set: 0, song: 1 });
    assert_eq!(open.next(&library).next(&library), Open { set: 0, song: 1 }, "the last song stays");
    assert_eq!(open.previous(), open, "the first song stays");
    assert_eq!(
        open.next(&library).song(&library).map(|song| song.title.as_str()),
        Some("Paper Boats")
    );
}

#[test]
fn a_transpose_stays_within_an_octave() {
    let reading = Reading::default();
    assert_eq!(reading.transposed(2).transpose, 2);
    assert_eq!(reading.transposed(100).transpose, TRANSPOSE_MAX);
    assert_eq!(reading.transposed(-100).transpose, -TRANSPOSE_MAX);
}

#[test]
fn a_part_that_isnt_there_reads_the_master_chart() {
    let song = song(1, "Steady Ground");
    let reading = Reading {
        part: 3,
        ..Reading::default()
    };
    assert_eq!(reading.chart(&song).map(|chart| chart.label.as_str()), Some("Master Rhythm"));
}

#[test]
fn keys_move_by_semitones_with_the_fewest_accidentals() {
    let g = key_of(CHART).expect("the chart names its key");
    assert_eq!(key_moved(&g, 2).map(|key| key.short_name()), Some("A".to_owned()));
    assert_eq!(key_moved(&g, 1).map(|key| key.short_name()), Some("Ab".to_owned()));
    assert_eq!(key_moved(&g, -7).map(|key| key.short_name()), Some("C".to_owned()));
}

#[test]
fn transposing_moves_the_chords_and_the_key_and_nothing_else() {
    let up = transposed(CHART, 2);
    assert!(up.contains("#A"), "the key line moves: {up}");
    assert!(up.contains("A D F#m E"), "the chords move: {up}");
    assert!(up.starts_with("Steady Ground\n"), "the title stays: {up}");
    assert_eq!(transposed(CHART, 0), CHART);
    assert_eq!(
        transposed("VS 4\nG C\n", 3),
        "VS 4\nBb Eb\n",
        "with no key line, from the key its chords imply"
    );
}

#[test]
fn a_join_code_reads_from_a_link_or_two_words() {
    let code = JoinCode {
        address: "stage.local:47711".into(),
        pass: "s3cret".into(),
    };
    assert_eq!(JoinCode::parse("keyflow://join?at=stage.local:47711&pass=s3cret"), Ok(code.clone()));
    assert_eq!(
        JoinCode::parse("https://keyflow.fasttrackstudio.app/join?pass=s3cret&at=stage.local:47711"),
        Ok(code.clone())
    );
    assert_eq!(JoinCode::parse("  stage.local:47711   s3cret \n"), Ok(code.clone()));
    assert_eq!(JoinCode::parse(&code.link()), Ok(code));
    assert_eq!(JoinCode::parse("stage.local"), Err(JoinCodeError::Incomplete));
    assert_eq!(JoinCode::parse("keyflow://join?at=stage.local"), Err(JoinCodeError::Incomplete));
}

#[test]
fn a_followed_show_opens_its_song_in_the_set_it_names() {
    let library = library();
    let show = |setlist: Option<&str>, entry| Show {
        setlist: setlist.map(str::to_owned),
        entry: Some(entry),
        ..Show::default()
    };
    assert_eq!(followed(&library, &show(Some("thursday"), 2)), Some(Open { set: 1, song: 1 }));
    assert_eq!(followed(&library, &show(Some("sunday"), 2)), Some(Open { set: 0, song: 1 }));
    assert_eq!(
        followed(&library, &show(None, 7)),
        Some(Open { set: 1, song: 0 }),
        "no set named: any set holding it"
    );
    assert_eq!(
        followed(&library, &show(Some("sunday"), 7)),
        Some(Open { set: 1, song: 0 }),
        "a set that hasn't it: another that has"
    );
    assert_eq!(followed(&library, &show(None, 99)), None);
    assert_eq!(followed(&library, &Show::default()), None);
}
