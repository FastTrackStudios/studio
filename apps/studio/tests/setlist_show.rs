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
        lanes: vec![Lane { target: Some(Target::Group("Wash".into())), ..Lane::new(lane, "Wash") }],
        clips: BTreeMap::new(),
    };
    let cue = ClipContent::Cue { list: show::CueListId(1), cue: show::CueId(1) };
    lights = lights.apply(&Edit::AddClip { clip: Clip { fade_in: 2.0, ..Clip::new(ClipId(1), lane, 0.0, 16.0, cue) } }).unwrap();
    let project = session_text::from_text(LIGHT_SHOW).expect("the light show reads");
    project
        .apply_all(&[ProjectAction::Item(item::ItemAction::AddItem { item: lights.item(item::ItemId(1), track::TrackId(2), 20.0, 12.0) })])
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
        .map(|c| format!("{:?} {:?} {:?} {:?} {:.9} {:.9} {:.9}", c.path, c.content, c.target, c.blend, c.at, c.phase, c.level))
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
    assert!((halfway.through_song - 0.5).abs() < 1e-9, "20 s into its 40: half full ({})", halfway.through_song);
}
