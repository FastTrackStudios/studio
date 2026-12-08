//! A song of a show kept as one session, with a light show of its own
//! besides (the recital's Out Of The Black): laid into the show where its
//! marker is, its lights play there as they play on their own, through each
//! session's tempo map. Both sessions are written here, as text.

use std::collections::BTreeMap;

use lighting_item::{Clip, ClipContent, ClipId, Edit, Lane, LaneId, LightingItem};
use palette::Target;
use project::ProjectAction;

/// The light show: 159 bpm with a bar of 3/4 at 27.17 s, an Ignition folder
/// with a Wash track, a Reference track, its sections.
const LIGHT_SHOW: &str = r#"version 1
tempo {bpm 159, signature 4/4}
tempo-changes (
    {at 27.17, bpm 159, signature 3/4}
    {at 28.30207547169811, bpm 159, signature 4/4}
)
tracks (
    {id 1, name Ignition}
    {id 2, name Wash, parent 1}
    {id 3, name Reference}
)
regions (
    {id 1, start 0, end 12, name intro}
    {id 2, start 12, end 40, name verse}
)
"#;

/// The show: its first song at 120 bpm, the light show's song from its
/// marker at 100 s on the light show's clock, then a song at 60.
const SHOW: &str = r#"version 1
tempo {bpm 120, signature 4/4}
tempo-changes (
    {at 100, bpm 159}
    {at 127.17, bpm 159, signature 3/4}
    {at 128.30207547169811, bpm 159, signature 4/4}
    {at 140, bpm 60}
)
tracks (
    {id 1, name "SONG REFERENCE"}
)
markers (
    {id 1, at 0, name "First Song"}
    {id 2, at 99, name "SONG END"}
    {id 3, at 100, name "Out Of The Black"}
    {id 4, at 140, name "SONG END"}
)
"#;

/// Red on the Wash fading in over two beats, from 3 s for 16 beats across
/// the 3/4 bar.
fn light_show() -> project::ProjectState {
    let lane = LaneId(1);
    let mut lights = LightingItem {
        lanes: vec![Lane {
            target: Some(Target::Group("Wash".into())),
            ..Lane::new(lane, "Wash")
        }],
        clips: BTreeMap::new(),
    };
    let cue = ClipContent::Cue {
        list: show::CueListId(1),
        cue: show::CueId(1),
    };
    lights = lights
        .apply(&Edit::AddClip {
            clip: Clip {
                fade_in: 2.0,
                ..Clip::new(ClipId(1), lane, 0.0, 16.0, cue)
            },
        })
        .unwrap();
    let project = session_text::from_text(LIGHT_SHOW).expect("the light show reads");
    project
        .apply_all(&[ProjectAction::Item(item::ItemAction::AddItem {
            item: lights.item(item::ItemId(1), track::TrackId(2), 20.0, 12.0),
        })])
        .expect("its lighting item")
}

/// What the lights play at `at`: each lighting item's contributions,
/// through the project's tempo map (to a billionth: 100 s on, a beat's
/// float differs in its fourteenth place).
fn lit_at(project: &project::ProjectState, at: f64) -> Vec<String> {
    project
        .items
        .all()
        .iter()
        .filter_map(|item| Some((item, LightingItem::from_data(&item.data)?)))
        .flat_map(|(item, read)| read.contributions(item, time::Seconds(at), &project.tempo, &|_| None))
        .map(|c| {
            format!(
                "{:?} {:?} {:?} {:?} {:.9} {:.9} {:.9}",
                c.path, c.content, c.target, c.blend, c.at, c.phase, c.level
            )
        })
        .collect()
}

#[test]
fn a_light_show_laid_into_its_show_plays_there_as_it_plays_alone() {
    let (show, song) = (session_text::from_text(SHOW).expect("the show reads"), light_show());
    let part = setlist_import::show::part_of(&show, "Out Of The Black").expect("the show marks it");
    assert_eq!((part.start, part.end), (100.0, 140.0));
    let laid = setlist_import::show::lay_in(&show, &song, part.start).expect("its clock is the show's there");
    let mut lit = 0;
    for n in 0..800 {
        let t = f64::from(n) * 0.05;
        let own = lit_at(&song, t);
        assert_eq!(lit_at(&laid.project, part.start + t), own, "at {t} s into the song");
        lit += usize::from(!own.is_empty());
    }
    // 16 beats at 159 bpm, one of its bars 3/4: 6 s of the item's 12.
    assert_eq!(lit, 121, "the cue plays its 16 beats");
    // And the session, written and read back, still plays them.
    let again = session_text::from_text(&session_text::to_text(&laid.project)).expect("the show with it reads back");
    assert_eq!(lit_at(&again, part.start + 21.0), lit_at(&song, 21.0));
}

/// The song progress bar for a part of a show: its stretch across the
/// whole bar, its own sections, the fill how far through the part.
#[test]
fn a_part_of_a_show_fills_the_progress_bar_by_its_own_stretch() {
    let (show, song) = (session_text::from_text(SHOW).expect("the show reads"), light_show());
    let part = setlist_import::show::part_of(&show, "Out Of The Black").expect("the show marks it");
    let show = setlist_import::show::lay_in(&show, &song, part.start).expect("laid").project;
    let on_bar = setlist_bar::model::on_the_bar(&show, Some(((part.start, part.end), "Out Of The Black")));
    let bar = progress_view_model::song(&on_bar);
    assert_eq!((bar.start, bar.end), (100.0, 140.0), "the part, not the show");
    let sections: Vec<(&str, f64, f64)> = bar.sections.iter().map(|s| (s.name.as_str(), s.from, s.to)).collect();
    assert_eq!(sections, [("intro", 0.0, 0.3), ("verse", 0.3, 1.0)], "its sections across the bar");
    let halfway = progress_view_model::place(&bar, 120.0);
    assert!(
        (halfway.through_song - 0.5).abs() < 1e-9,
        "20 s into its 40: half full ({})",
        halfway.through_song
    );
}

/// A show as the recital's REAPER project has it: tracks named by family
/// (`VOX - `, `SYNTHS - `…), REAPER's default colours (one set by hand), a
/// folder opened and never closed, every track with an item.
const SHOW_TRACKS: &str = r#"<REAPER_PROJECT 0.1 "7.0" 1700000000
  TEMPO 120 4 4
  MARKER 1 0 "First Song" 0 0 0 B "" 0
  MARKER 2 10 "SONG END" 0 0 0 B "" 0
  <TRACK
    NAME "SONG REFERENCE Reference +G:REFERENCE"
    PEAKCOL 16738740
    <ITEM
      POSITION 0
      LENGTH 10
      NAME "SONG REFERENCE Reference +G:REFERENCE"
      <SOURCE MIDI
        HASDATA 1 960 QN
        E 0 90 3c 60
        E 960 80 3c 00
      >
    >
  >
  <TRACK
    NAME "VOX - Lead"
    PEAKCOL 8388863
    <ITEM
      POSITION 0
      LENGTH 10
      NAME "VOX - Lead"
      <SOURCE MIDI
        HASDATA 1 960 QN
        E 0 90 3c 60
        E 960 80 3c 00
      >
    >
  >
  <TRACK
    NAME "SYNTHS - PADS"
    PEAKCOL 16711680
    <ITEM
      POSITION 0
      LENGTH 10
      NAME "SYNTHS - PADS"
      <SOURCE MIDI
        HASDATA 1 960 QN
        E 0 90 3c 60
        E 960 80 3c 00
      >
    >
  >
  <TRACK
    NAME "BASS - SUB"
    PEAKCOL 16777471
    <ITEM
      POSITION 0
      LENGTH 10
      NAME "BASS - SUB"
      <SOURCE MIDI
        HASDATA 1 960 QN
        E 0 90 3c 60
        E 960 80 3c 00
      >
    >
  >
  <TRACK
    NAME "DRUMS - KICK"
    PEAKCOL 16711680
    <ITEM
      POSITION 0
      LENGTH 10
      NAME "DRUMS - KICK"
      <SOURCE MIDI
        HASDATA 1 960 QN
        E 0 90 3c 60
        E 960 80 3c 00
      >
    >
  >
  <TRACK
    NAME "[Group] Ghosts +G:GHOSTS"
    ISBUS 1 1
  >
>
"#;

#[test]
fn a_show_is_organised_as_old_studio_prepared_it() {
    let show = setlist_import::session::from_rpp(SHOW_TRACKS, std::path::Path::new("/here"))
        .unwrap()
        .project;
    let (organised, _) = studio::setlist_import::organised(&show).expect("prepared");
    let tracks = organised.tracks.all();
    let named = |name: &str| {
        tracks
            .iter()
            .find(|t| t.name == name)
            .unwrap_or_else(|| panic!("{name} in {:?}", tracks.iter().map(|t| &t.name).collect::<Vec<_>>()))
    };
    // Each filed under its family's folder, the family coloured.
    let family = |name: &str| {
        let mut at = named(name);
        while let Some(parent) = at.parent {
            at = tracks.iter().find(|t| t.id == parent).unwrap();
        }
        at.name.clone()
    };
    assert_eq!(
        [
            family("VOX - Lead"),
            family("SYNTHS - PADS"),
            family("BASS - SUB"),
            family("DRUMS - KICK")
        ],
        ["Vocals", "Synths", "Bass", "Drums"]
    );
    let colour = |name: &str| organised.mixer.look(named(name).id).color;
    assert!(colour("VOX - Lead").is_some() && colour("Vocals").is_some(), "coloured by family");
    assert_ne!(colour("Vocals"), colour("Synths"));
    // The families in the template's order, top to bottom.
    let top: Vec<&str> = tracks.iter().filter(|t| t.parent.is_none()).map(|t| t.name.as_str()).collect();
    let place = |name: &str| {
        top.iter()
            .position(|t| *t == name)
            .unwrap_or_else(|| panic!("{name} at the top level: {top:?}"))
    };
    assert!(
        place("Drums") < place("Bass") && place("Bass") < place("Synths") && place("Synths") < place("Vocals"),
        "{top:?}"
    );
    // Every track of the show kept.
    for (name, _) in [
        ("SONG REFERENCE Reference +G:REFERENCE", 0),
        ("VOX - Lead", 0),
        ("SYNTHS - PADS", 0),
        ("BASS - SUB", 0),
        ("DRUMS - KICK", 0),
    ] {
        named(name);
    }
}
