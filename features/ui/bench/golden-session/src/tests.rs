#[path = "../rebuild/mod.rs"]
#[allow(dead_code, reason = "the build example reads what the test doesn't")]
mod rebuild;

use std::collections::BTreeSet;

use super::*;

/// The committed fixture opens with no audio anywhere: Unbreakable's
/// tracks and items, its sections, and peaks for every file an active take
/// plays (the middle and coarse levels).
#[test]
fn the_committed_fixture_opens_and_every_played_file_has_its_peaks() {
    let project = project();
    assert_eq!(
        project.tracks.all().len(),
        164,
        "the band's 139 less its second guide and its old Reference folder (its track into REFERENCES), the keys and synths' 5, the orchestra's 22"
    );
    let top: Vec<&str> = project
        .tracks
        .all()
        .iter()
        .filter(|track| track.parent.is_none())
        .map(|track| track.name.as_str())
        .collect();
    assert_eq!(
        top,
        [
            "Guide",
            "Drums",
            "Bass",
            "Electric GTR",
            "Keys",
            "Synth",
            "Orchestra",
            "REFERENCES",
            "UTILITY BUS",
            "MIX BUS"
        ],
        "laid out as the owner does: one references folder"
    );
    assert_eq!(project.items.all().len(), 25_523);
    assert_eq!(project.tempo.bpm, 160.0);
    let sections: Vec<&str> = project
        .marks
        .regions()
        .iter()
        .filter(|region| region.lane == Some(1) && region.end <= 277.5)
        .map(|region| region.name.as_str())
        .collect();
    assert_eq!(sections.first(), Some(&"IN"));
    assert_eq!(sections.last(), Some(&"OUT"));
    let played = played_media(&project);
    assert_eq!(played.len(), 143);
    for id in &played {
        let peaks = peaks(id).unwrap_or_else(|| panic!("{id} has its peaks"));
        assert_eq!(peaks.levels.len(), 2, "{id}: the middle and coarse levels");
        assert!(peaks.levels.iter().all(|level| !level.pairs.is_empty()), "{id}");
    }
    assert!(peaks("Media/no such file.wav").is_none());
}

/// The kit's own tracks are there with their comps: every kit mic's edit
/// (1,402 slices) on its own track.
#[test]
fn the_drum_edit_is_there_mic_by_mic() {
    let project = project();
    let named = |name: &str| {
        project
            .tracks
            .all()
            .iter()
            .filter(|track| track.name == name)
            .map(|track| track.id)
            .collect::<Vec<_>>()
    };
    for mic in [
        "In", "Out", "Top", "Bottom", "T1", "T2", "T3", "T4", "OHs", "Hi Hat", "Ride", "Rooms",
    ] {
        let track = *named(mic).first().unwrap_or_else(|| panic!("a track {mic}"));
        assert_eq!(project.items.on(track).count(), 1_402, "{mic}");
    }
}

/// A peak file's path keeps the id's folders, its `..` dropped.
#[test]
fn a_peak_file_is_kept_under_its_media_id() {
    let folder = Path::new("/f");
    assert_eq!(peaks_path(folder, "Media/Kick.wav"), Path::new("/f/Peaks/Media/Kick.wav.reapeaks"));
    assert_eq!(
        peaks_path(folder, "../set in stone/Media/44-In.wav"),
        Path::new("/f/Peaks/set in stone/Media/44-In.wav.reapeaks")
    );
}

/// On a machine with the source, the committed fixture is what the
/// importer makes of it today, byte for byte; elsewhere this says why it
/// didn't look. (About a minute: it copies and opens a 455 MB session.)
#[test]
fn the_committed_fixture_is_what_the_importer_makes_today() {
    let source = rebuild::source();
    if !source.is_file() {
        eprintln!(
            "skipped: the golden source isn't on this machine ({}); set {SOURCE_ENV} to check against it",
            source.display()
        );
        return;
    }
    let scratch = std::env::temp_dir().join(format!("golden-check-{}", std::process::id()));
    let built = rebuild::rebuild(&source, &scratch);
    let _ = std::fs::remove_dir_all(&scratch);
    let built = built.unwrap_or_else(|why| panic!("{why}"));
    let committed = session_text_in(&fixture_folder()).expect("the committed session text");
    assert!(
        built.text == committed,
        "the session text differs from the importer's: run `just golden` and look at what changed"
    );
    let going_home = std::fs::read_to_string(fixture_folder().join(rebuild::GOING_HOME)).expect("the committed Going Home");
    assert!(
        built.going_home == going_home,
        "Going Home differs from his score without its lyrics: run `just golden`"
    );
    let harmony = std::fs::read_to_string(fixture_folder().join(rebuild::harmony::FILE)).expect("the committed harmony");
    assert!(built.harmony == harmony, "the harmony differs: run `just golden`");
    for (id, bytes) in &built.peaks {
        let committed = std::fs::read(peaks_path(&fixture_folder(), id)).unwrap_or_default();
        assert!(*bytes == committed, "{id}'s peaks differ: run `just golden`");
    }
}

/// The keys and synths: tracks in their folders, an item a section where
/// each plays, the built-in synth with its patch named and awaiting a pack,
/// and the lanes the MIDI editor shows (velocities, the pedal, the mod
/// wheel, the filter).
#[test]
fn the_keys_and_synths_are_midi_with_their_lanes() {
    use midi_item::{Body, Message, MidiItem};
    let project = project();
    let named = |name: &str| {
        project
            .tracks
            .all()
            .iter()
            .find(|track| track.name == name)
            .unwrap_or_else(|| panic!("a track {name}"))
            .clone()
    };
    let (keys, synth) = (named("Keys"), named("Synth"));
    for (part, folder, patch) in [
        ("Piano", &keys, "Grand Piano"),
        ("Pad", &synth, "Warm Pad"),
        ("Arp", &synth, "Pluck Arp"),
    ] {
        let track = named(part);
        assert_eq!(track.parent, Some(folder.id), "{part} is in its folder");
        let chain = project
            .effects
            .chain(effect_chains::Owner::Track(track.id))
            .unwrap_or_else(|| panic!("{part} has its instrument"));
        let block = &chain.lanes[0].blocks[0];
        assert_eq!(block.kind, signal::BlockKind::Signal("synth".into()));
        assert_eq!(block.name, format!("{patch} {}", rebuild::AWAITING));
    }
    let contents = |part: &str| -> Vec<MidiItem> {
        let track = named(part).id;
        project
            .items
            .on(track)
            .map(|item| MidiItem::from_data(&item.data).expect("a MIDI item"))
            .collect()
    };
    let controllers = |items: &[MidiItem], number: u8| -> usize {
        items
            .iter()
            .flat_map(|item| item.events.values())
            .filter(
                |event| matches!(event.body, Body::Channel { message: Message::Controller { controller, .. }, .. } if controller == number),
            )
            .count()
    };
    let (piano, pad, arp) = (contents("Piano"), contents("Pad"), contents("Arp"));
    use rebuild::keys::{Kind, kind, sections};
    let kinds: Vec<Kind> = sections(&project).iter().map(|(name, ..)| kind(name)).collect();
    assert_eq!(kinds.len(), 14, "IN to OUT");
    assert_eq!(pad.len(), 14, "the pad plays every section");
    assert_eq!(
        piano.len(),
        kinds.iter().filter(|kind| **kind != Kind::Solo).count(),
        "the piano sits out the solos"
    );
    assert_eq!(
        arp.len(),
        kinds
            .iter()
            .filter(|kind| matches!(kind, Kind::Chorus | Kind::Solo | Kind::Outro))
            .count(),
        "the arp: the choruses, the solos, the outro"
    );
    assert!(controllers(&piano, 64) > 300, "a pedal change a bar");
    assert!(controllers(&pad, 1) >= 42, "the mod wheel, three points a section");
    assert!(controllers(&arp, 74) >= 18, "the filter");
    let velocities: BTreeSet<u8> = piano
        .iter()
        .flat_map(|item| item.notes.values().map(|note| note.velocity))
        .collect();
    assert!(velocities.len() > 10, "velocities vary: {velocities:?}");
    assert!(
        piano.iter().all(|item| item
            .events
            .values()
            .any(|event| event.body == Body::Key { sharps: -1, minor: true })),
        "each item says D minor"
    );
}

/// The harmony reads back as it was written, and D minor's chords are
/// what its scale builds.
#[test]
fn the_harmony_reads_as_it_was_written() {
    use rebuild::harmony::{Quality, from_text, in_d_minor, to_text};
    let chords = vec![
        in_d_minor(2),
        in_d_minor(10),
        in_d_minor(7),
        in_d_minor(0),
        in_d_minor(1),
        in_d_minor(4),
    ];
    assert_eq!(
        chords.iter().map(|chord| chord.name()).collect::<Vec<_>>(),
        ["Dm", "Bb", "Gm", "C", "Am", "Edim"],
        "C# is the dominant's"
    );
    assert_eq!(from_text(&to_text(&chords)).unwrap(), chords);
    assert_eq!(
        in_d_minor(3).quality,
        Quality::Minor,
        "E flat, off the scale, is read as its neighbour's chord"
    );
    let committed = std::fs::read_to_string(fixture_folder().join(rebuild::harmony::FILE)).expect("the committed harmony");
    assert_eq!(from_text(&committed).unwrap().len(), rebuild::harmony::bars());
}

mod orchestra {
    use midi_item::{Body, MidiItem, NotationKind};
    use spelling::Spelling;

    use super::*;

    /// Every MIDI item on track `name` in the region named `region`, in time order.
    fn items_of(name: &str, region: &str) -> Vec<(f64, MidiItem)> {
        let project = project();
        let track = project
            .tracks
            .all()
            .iter()
            .find(|track| track.name == name)
            .unwrap_or_else(|| panic!("a track {name}"))
            .id;
        let region = project
            .marks
            .regions()
            .iter()
            .find(|r| r.name.starts_with(region))
            .unwrap_or_else(|| panic!("a region {region}"))
            .clone();
        let mut items: Vec<(f64, MidiItem)> = project
            .items
            .on(track)
            .filter(|item| item.position >= region.start - 1e-6 && item.position < region.end)
            .map(|item| (item.position, MidiItem::from_data(&item.data).expect("a MIDI item")))
            .collect();
        items.sort_by(|a, b| a.0.total_cmp(&b.0));
        items
    }

    fn customs(items: &[(f64, MidiItem)], name: &str) -> Vec<Vec<String>> {
        items
            .iter()
            .flat_map(|(_, item)| item.notation.values().flatten())
            .filter(|n| n.kind == NotationKind::Custom && n.name == name)
            .map(|n| n.values.clone())
            .collect()
    }

    fn marks(items: &[(f64, MidiItem)], kind: NotationKind) -> BTreeSet<String> {
        items
            .iter()
            .flat_map(|(_, item)| item.notation.values().flatten())
            .filter(|n| n.kind == kind)
            .map(|n| n.name.clone())
            .collect()
    }

    /// The tracks in score order, in their folders, each with its
    /// placeholder; every instrument on the list plays in the Ode, in
    /// several items.
    #[test]
    fn every_instrument_has_its_track_and_plays_the_ode() {
        let project = project();
        let names: Vec<&str> = project.tracks.all().iter().map(|track| track.name.as_str()).collect();
        let at = |name: &str| names.iter().position(|n| *n == name).unwrap_or_else(|| panic!("a track {name}"));
        let order: Vec<usize> = rebuild::orchestra::ORCHESTRA.iter().map(|(_, name, _)| at(name)).collect();
        assert!(order.windows(2).all(|pair| pair[0] < pair[1]), "score order");
        for (folder, name, _) in rebuild::orchestra::ORCHESTRA {
            let track = &project.tracks.all()[at(name)];
            let parent = track.parent.and_then(|id| project.tracks.get(id)).map(|t| t.name.as_str());
            assert_eq!(
                parent,
                Some(if folder.is_empty() { "Orchestra" } else { folder }),
                "{name}'s folder"
            );
            let chain = project.effects.chain(effect_chains::Owner::Track(track.id)).expect("an instrument");
            assert!(chain.lanes[0].blocks[0].name.ends_with(rebuild::AWAITING), "{name} awaits its pack");
            if name == "Harp" {
                continue;
            }
            let items = items_of(name, "Ode to Joy");
            assert!(items.len() >= 2, "{name} plays the Ode in several items: {}", items.len());
            assert!(items.iter().any(|(_, item)| !item.notes.is_empty()), "{name} has notes");
        }
    }

    /// What the MIDI editor has to show: slurs, triplets, articulations,
    /// dynamics, two voices on a staff (divisi), the key change.
    #[test]
    fn the_ode_carries_its_notation() {
        let violins = items_of("Violin 1", "Ode to Joy");
        assert!(customs(&violins, "score.slur").iter().any(|v| v[0] == "start"), "slurs");
        let seconds = items_of("Violin 2", "Ode to Joy");
        let triplets = customs(&seconds, "score.tuplet");
        assert!(
            triplets.len() >= 8 * 12 && triplets.iter().all(|v| v == &["3", "2"]),
            "eighth triplets, bars 9 to 16: {}",
            triplets.len()
        );
        assert!(marks(&items_of("Bassoon", "Ode to Joy"), NotationKind::Articulation).contains("staccato"));
        assert!(marks(&items_of("Trumpet", "Ode to Joy"), NotationKind::Articulation).contains("marcato"));
        assert!(marks(&items_of("Cello", "Ode to Joy"), NotationKind::Articulation).contains("fermata"));
        assert!(
            marks(&items_of("Timpani", "Ode to Joy"), NotationKind::Ornament).contains("tremolo"),
            "the timpani's rolls"
        );
        assert!(
            customs(&items_of("Horns", "Ode to Joy"), "score.voice").iter().any(|v| v == &["2"]),
            "the horns in two voices"
        );
        let dynamics: BTreeSet<String> = violins
            .iter()
            .flat_map(|(_, item)| item.events.values())
            .filter_map(|event| match &event.body {
                Body::Notation { notation } if notation.kind == NotationKind::Dynamic => Some(notation.name.clone()),
                _ => None,
            })
            .collect();
        assert!(["p", "mf", "ff"].iter().all(|level| dynamics.contains(*level)), "{dynamics:?}");
        let words: Vec<String> = seconds
            .iter()
            .flat_map(|(_, item)| item.events.values())
            .filter_map(|event| match &event.body {
                Body::Notation { notation } if notation.kind == NotationKind::Text => Some(notation.name.clone()),
                _ => None,
            })
            .collect();
        assert!(
            words.contains(&"div.".to_owned()) && words.contains(&"unis.".to_owned()),
            "{words:?}"
        );
        // The key change: the last phrase is in F major, and so is the song's key there.
        let last = &violins.last().expect("the last phrase").1;
        assert!(
            last.events
                .values()
                .any(|event| event.body == Body::Key { sharps: -1, minor: false })
        );
        let project = project();
        let keys: Vec<(u8, bool)> = project
            .key
            .changes()
            .iter()
            .map(|change| (change.key.root, change.key.minor))
            .collect();
        assert!(
            keys.windows(2).any(|pair| pair == [(2, false), (5, false)]),
            "D major, then F major: {keys:?}"
        );
    }

    /// A transposing instrument's written notes sound at concert pitch,
    /// spelt as they sound: the clarinet's first note (written E) is the
    /// D under the flute's F♯; the horns' first (written E) sound A.
    #[test]
    fn transposing_instruments_sound_at_concert_pitch() {
        let first = |name: &str| {
            let items = items_of(name, "Ode to Joy");
            let (_, item) = items.first().expect("an item").clone();
            *item
                .notes
                .values()
                .min_by_key(|note| (note.start, std::cmp::Reverse(note.pitch)))
                .expect("a note")
        };
        let clarinet = first("Clarinet");
        assert_eq!((clarinet.pitch, clarinet.spelling), (62, Spelling::parse("D")));
        let horn = first("Horns");
        assert_eq!((horn.pitch, horn.spelling), (69, Spelling::parse("A")));
        let flute = first("Flute");
        assert_eq!((flute.pitch, flute.spelling), (78, Spelling::parse("F#")));
    }

    /// His arrangement, after the Ode: its region and tempo, on the
    /// instruments it uses (the harp too); kept without its lyrics.
    #[test]
    fn going_home_is_his_arrangement_without_its_words() {
        let project = project();
        let region = project
            .marks
            .regions()
            .iter()
            .find(|r| r.name == "Going Home")
            .expect("its region")
            .clone();
        let ode = project
            .marks
            .regions()
            .iter()
            .find(|r| r.name.starts_with("Ode to Joy"))
            .expect("the Ode")
            .clone();
        assert!(region.start > ode.end && ode.start > 277.5, "after the song, then after the Ode");
        assert!(
            (project.tempo.tempo_at(time::Seconds(region.start + 1.0)) - 77.0).abs() < 1e-6
                && (project.tempo.tempo_at(time::Seconds(ode.start + 1.0)) - 120.0).abs() < 1e-6
                && (project.tempo.tempo_at(time::Seconds(100.0)) - 160.0).abs() < 1e-6,
            "the song at 160, the Ode at 120, Going Home at 77"
        );
        for name in ["Flute", "Trumpet", "Horns", "Harp", "Violin 1", "Contrabass", "Timpani"] {
            assert!(!items_of(name, "Going Home").is_empty(), "{name} plays Going Home");
        }
        let kept = std::fs::read_to_string(fixture_folder().join(rebuild::GOING_HOME)).expect("kept");
        assert!(
            !kept.contains("<lyric ") && !kept.contains("<lyric>") && !kept.contains("<text>"),
            "no lyric text kept"
        );
        assert!(
            customs(&items_of("Trumpet", "Going Home"), "score.part").len() > 10,
            "three trumpet parts on one track, each note marked"
        );
    }

    /// The fanfare between the song and the Ode changes meter, and the
    /// tempo map says so bar by bar; the song is in D minor.
    #[test]
    fn the_fanfare_changes_meter_and_the_song_has_its_key() {
        use tempo_map::TimeSignature;
        let project = project();
        let fanfare = project
            .marks
            .regions()
            .iter()
            .find(|r| r.name == "Fanfare")
            .expect("its region")
            .clone();
        let meters: Vec<(u32, u32)> = project
            .tempo
            .points()
            .iter()
            .filter(|point| point.at >= fanfare.start - 1e-6 && point.at < fanfare.end - 1e-6)
            .filter_map(|point| point.signature)
            .map(|TimeSignature { numerator, denominator }| (numerator, denominator))
            .collect();
        assert_eq!(meters, [(4, 4), (3, 4), (2, 4), (6, 8), (4, 4)]);
        let song_key = *project.key.changes().first().expect("a key");
        assert_eq!(
            (song_key.at, song_key.key.root, song_key.key.minor),
            (1.5, 2, true),
            "D minor from the song's start"
        );
        let violins = items_of("Violin 1", "Fanfare");
        assert!(marks(&violins, NotationKind::Ornament).contains("tremolo"), "the strings' tremolo");
        assert!(
            customs(&items_of("Flute", "Fanfare"), "score.slur").len() >= 6,
            "the woodwinds' arpeggios slurred"
        );
    }

    /// Lyrics come out whole, and nothing named like them goes.
    #[test]
    fn lyrics_are_taken_out_whole() {
        let text =
            "<note><lyric number=\"1\"><text>Go</text></lyric><lyric><text>ing</text></lyric></note><lyric-font name=\"verse\"/><lyric/>";
        assert_eq!(rebuild::without_lyrics(text), "<note></note><lyric-font name=\"verse\"/>");
    }
}

/// The orchestra session: the Ode alone on the golden session's 17
/// instrument tracks, in their folders and colours, from the start.
mod orchestra_session {
    use super::*;

    /// It opens: 22 tracks (the Orchestra folder, its four family folders
    /// and the 17 instruments), every instrument but the harp playing, the Ode's
    /// region from 0, its tempo and key.
    #[test]
    fn the_committed_orchestra_opens_with_every_instrument_playing_the_ode() {
        let project = orchestra();
        let tracks = project.tracks.all();
        assert_eq!(tracks.len(), 22);
        assert_eq!(
            tracks
                .iter()
                .filter(|track| track.parent.is_none())
                .map(|track| track.name.as_str())
                .collect::<Vec<_>>(),
            ["Orchestra"]
        );
        for (_, name, _) in rebuild::orchestra::ORCHESTRA {
            let track = tracks
                .iter()
                .find(|track| track.name == name)
                .unwrap_or_else(|| panic!("a track {name}"));
            // The Ode is orchestrated without a harp (Going Home has one): its track is there, tacet.
            assert_eq!(project.items.on(track.id).count() >= 1, name != "Harp", "{name}");
        }
        assert_eq!(
            project.items.all().len(),
            48,
            "an item a phrase (8 bars) where each instrument plays in it (the brass all three)"
        );
        let regions: Vec<(&str, f64)> = project
            .marks
            .regions()
            .iter()
            .map(|region| (region.name.as_str(), region.start))
            .collect();
        assert_eq!(regions, [("Ode to Joy (Beethoven, orchestrated here)", 0.0)]);
        assert_eq!(project.tempo.points().first().map(|point| point.bpm), Some(120.0));
    }

    /// The committed session is what the scores make today, byte for byte,
    /// on every machine (it needs no source).
    #[test]
    fn the_committed_orchestra_is_what_the_ode_makes_today() {
        let built = rebuild::orchestra_session::from_fixture(&fixture_folder()).unwrap_or_else(|why| panic!("{why}"));
        let committed = std::fs::read_to_string(orchestra_folder().join(ORCHESTRA_FILE)).expect("the committed orchestra session");
        assert!(
            session_text::to_text(&built) == committed,
            "the orchestra session differs from what the Ode makes: run `just golden`"
        );
    }
}

/// The Chart panel's chart reads, as the panel reads it (`chart_editing`):
/// every section on the ruler in order with its bars (named as a chart
/// names them: `VS 1` is Verse 1, the gaps between are bars), the
/// harmony's chords on the song's bars, the orchestra's meters. It once
/// read as nothing: "Section Custom("Bars") has 26 parsed measures but
/// header specifies 1", the Ode's region name's comma ending its header.
#[test]
fn the_chart_panel_shows_every_section_with_its_bars_and_chords() {
    let project = project();
    let text = chart_editing::chart_text(&project, rebuild::chart::TITLE).expect("the song has a chart");
    let page =
        chart_editing::page_of(&text, &project.tempo, rebuild::chart::TITLE).unwrap_or_else(|why| panic!("the chart reads: {why}\n{text}"));
    assert_eq!(page.title, "Unbreakable");
    assert_eq!(page.key.as_deref(), Some("Dm"));
    assert_eq!(page.count_in, 1, "the bar before IN");
    let sections: Vec<(&str, usize)> = page
        .sections
        .iter()
        .map(|section| (section.name.as_str(), section.bars.len()))
        .collect();
    assert_eq!(
        sections,
        [
            ("Intro", 8),
            ("Verse 1", 32),
            ("PRE-CH 1", 8),
            ("Chorus 1", 8),
            ("POST-CH", 4),
            ("Verse 2", 16),
            ("PRE-CH 2", 8),
            ("Chorus 2", 16),
            ("Solo", 8),
            ("Breakdown", 20),
            ("Solo", 16),
            ("PRE-CH 3", 8),
            ("Chorus 3", 16),
            ("Outro", 16),
            ("Bars", 2),
            ("Fanfare", 8),
            ("Bars", 1),
            ("Ode to Joy Beethoven orchestrated here", 24),
            ("Bars", 1),
            ("Going Home", 87),
        ],
        "{text}"
    );
    // The song's bars carry the harmony, bar for bar.
    let kept = std::fs::read_to_string(fixture_folder().join(rebuild::harmony::FILE)).expect("the harmony");
    let harmony = rebuild::harmony::from_text(&kept).expect("it reads");
    let chords = |bar: &chart::PageBar| {
        let symbols = bar.slots.iter().filter_map(|slot| match &slot.kind {
            chart::SlotKind::Chord { symbol, .. } => Some(symbol.as_str()),
            _ => None,
        });
        symbols.collect::<Vec<_>>().join(" ")
    };
    let song: Vec<String> = page
        .sections
        .iter()
        .take(14)
        .flat_map(|section| &section.bars)
        .map(chords)
        .collect();
    let expected: Vec<String> = harmony.iter().map(|chord| chord.name()).collect();
    assert_eq!(song, expected, "{text}");
    // The Fanfare's meters, as its tempo map has them.
    let fanfare: Vec<(u8, u8)> = page.sections[15].bars.iter().map(|bar| bar.meter).collect();
    assert_eq!(fanfare, [(4, 4), (3, 4), (3, 4), (2, 4), (6, 8), (6, 8), (6, 8), (4, 4)]);
    assert!(
        page.sections
            .iter()
            .flat_map(|section| &section.bars)
            .all(|bar| bar.lyric.is_none()),
        "his session has no lyrics"
    );
}
