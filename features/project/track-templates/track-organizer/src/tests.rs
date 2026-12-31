//! What organising would change and what it does change, with plain songs;
//! and the page pressed with no screen.

use std::{cell::RefCell, rc::Rc};

use dioxus::prelude::*;
use headless_window::Headless;
use mixer::MixerAction;
use project::{ProjectAction, ProjectState, SongTracks};
use track::{Track, TrackAction, TrackId};
use track_template::TrackTemplate;

use super::*;

const KICK: TrackId = TrackId(1);
const SHAKER: TrackId = TrackId(2);
const WHISTLE: TrackId = TrackId(3);
const HAND: u32 = 0x12_34_56;

/// A kick coloured by hand, a shaker, and a name the template doesn't know.
fn song() -> ProjectState {
    ProjectState::from_parts(
        [Track::new(KICK, "Kick"), Track::new(SHAKER, "Shaker"), Track::new(WHISTLE, "Zzyx")],
        [],
    )
    .apply(&ProjectAction::Mixer(MixerAction::SetColor {
        id: KICK,
        color: Some(HAND),
    }))
    .expect("coloured")
}

fn golden() -> TrackTemplate {
    track_colours::template_of(&ProjectState::default()).expect("a song goes by the golden template")
}

fn folder(song: &ProjectState, id: TrackId) -> Option<String> {
    let parent = song.tracks.get(id)?.parent?;
    Some(song.tracks.get(parent)?.name.clone())
}

#[test]
fn the_preview_lists_exactly_the_changes_that_are_made() {
    let song = song();
    let plan = plan(&song, &golden(), &[SHAKER, KICK, WHISTLE]).expect("planned");
    assert_eq!(plan.unknown, ["Zzyx"]);
    let every: BTreeSet<RowId> = plan.rows.iter().map(Row::id).collect();
    let after = song
        .apply_all(&actions(&song, &golden(), &plan, &every).expect("worked out"))
        .expect("applied");
    for row in &plan.rows {
        let look = after.mixer.look(row.track);
        let is = match row.part {
            Part::Colour => format!("#{:06x}", look.color.expect("coloured")),
            Part::Icon => look.icon.expect("an icon"),
            Part::Folder => {
                let last = row.after.rsplit(" / ").next().expect("a folder").to_owned();
                assert_eq!(folder(&after, row.track), Some(last));
                continue;
            }
        };
        assert_eq!(is, row.after, "{row:?}");
    }
    let again = super::plan(&after, &golden(), &[SHAKER, KICK, WHISTLE]).expect("planned");
    assert!(again.rows.is_empty(), "organising again changes nothing: {:?}", again.rows);
}

#[test]
fn only_what_is_ticked_is_made_and_a_colour_chosen_by_hand_starts_unticked() {
    let song = song();
    let plan = plan(&song, &golden(), &[KICK, SHAKER]).expect("planned");
    let hand = plan.rows.iter().find(|row| row.id() == (KICK, Part::Colour)).expect("listed");
    assert_eq!((hand.kept.clone(), hand.before.as_str()), (Some(Kept::ByHand), "#123456"));
    let mut ticked = plan.ticked();
    assert!(!ticked.contains(&hand.id()));
    ticked.remove(&(SHAKER, Part::Folder));
    let after = song
        .apply_all(&actions(&song, &golden(), &plan, &ticked).expect("worked out"))
        .expect("applied");
    assert_eq!(after.mixer.look(KICK).color, Some(HAND), "kept");
    assert!(folder(&after, KICK).is_some(), "filed");
    assert_eq!(folder(&after, SHAKER), None, "its move was left out");
    assert!(after.mixer.look(SHAKER).color.is_some(), "its colour wasn't");
    assert_eq!(after.mixer.look(WHISTLE), song.mixer.look(WHISTLE), "never selected");
}

#[test]
fn a_move_that_leaves_others_behind_starts_unticked() {
    let song = [KICK, SHAKER, WHISTLE]
        .into_iter()
        .fold(ProjectState::from_parts([Track::new(TrackId(9), "Take 1")], []), |song, id| {
            let name = if id == KICK { "Kick" } else { "Zzyx" };
            song.apply(&ProjectAction::Track(TrackAction::AddTrack {
                track: Track {
                    parent: Some(TrackId(9)),
                    ..Track::new(id, name)
                },
            }))
            .expect("added")
        });
    let plan = plan(&song, &golden(), &[KICK]).expect("planned");
    let moved = plan.rows.iter().find(|row| row.part == Part::Folder).expect("it moves");
    assert_eq!(moved.kept, Some(Kept::Splits("Take 1".into())));
    assert_eq!(moved.before, "Take 1");
}

#[test]
fn a_selection_saved_is_a_template_that_adds_the_same_tracks() {
    let song = song();
    let saved = capture(&song, &[KICK, SHAKER], " Small kit ").expect("saved");
    assert_eq!(saved.name, "Small kit");
    let timeline_view_model::Edit::Together(added) =
        timeline_view_model::templates::insert(&ProjectState::default(), &saved).expect("goes in")
    else {
        panic!("one step")
    };
    let after = ProjectState::default().apply_all(&added).expect("applied");
    let tracks: Vec<_> = after
        .tracks
        .all()
        .iter()
        .map(|track| (track.name.as_str(), after.mixer.look(track.id).color))
        .collect();
    assert_eq!(tracks, [("Kick", Some(HAND)), ("Shaker", None)]);
    assert!(capture(&song, &[KICK], "  ").is_err(), "it needs a name");
    assert!(capture(&song, &[], "Empty").is_err(), "and tracks");
}

/// What the page asked for: steps run, templates saved.
#[derive(Clone, Default)]
struct Asked {
    steps: Rc<RefCell<Vec<Vec<ProjectAction>>>>,
    saved: Rc<RefCell<Vec<TrackTemplate>>>,
}

impl PartialEq for Asked {
    fn eq(&self, other: &Asked) -> bool {
        Rc::ptr_eq(&self.steps, &other.steps)
    }
}

#[component]
fn Bench(asked: Asked, own: Vec<TrackTemplate>, width: u32, height: u32) -> Element {
    let mut project = use_signal(song);
    let steps = asked.steps.clone();
    let saved = asked.saved.clone();
    rsx! {
        div { style: "width:{width}px;height:{height}px;display:flex;",
            TrackOrganizer {
                project: project(),
                selected: vec![KICK, SHAKER, WHISTLE],
                own,
                execute: move |actions: Vec<ProjectAction>| {
                    let next = project.peek().apply_all(&actions).expect("the song takes it");
                    project.set(next);
                    steps.borrow_mut().push(actions);
                },
                on_save: move |template| {
                    saved.borrow_mut().push(template);
                    Ok(())
                },
            }
        }
    }
}

fn opened(own: Vec<TrackTemplate>, size: (u32, u32)) -> (Headless, Asked) {
    let asked = Asked::default();
    let props = BenchProps {
        asked: asked.clone(),
        own,
        width: size.0,
        height: size.1,
    };
    let mut window = Headless::new(VirtualDom::new_with_props(Bench, props), size, 0.0);
    window.settle(0.0);
    (window, asked)
}

fn press(window: &mut Headless, what: &str) {
    let at = window.middle(what).unwrap_or_else(|| panic!("{what}"));
    window.down(at, 10.0);
    window.up(at, 20.0);
    window.settle(30.0);
}

#[test]
fn a_change_unticked_on_the_page_is_not_made() {
    for (name, size) in [("desktop", (560, 420)), ("phone", (402, 874))] {
        let (mut window, asked) = opened(Vec::new(), size);
        if let Some(folder) = std::env::var_os("PHONE_PICTURES") {
            let to = std::path::Path::new(&folder).join(format!("a69-1089-{name}.png"));
            headless_window::write_png(&to, &window.pixels()).expect("written");
        }
        press(&mut window, "[data-change=\"2-Folder\"]");
        press(&mut window, "[data-organize]");
        let steps = asked.steps.borrow().clone();
        assert_eq!(steps.len(), 1, "one step");
        let after = song().apply_all(&steps[0]).expect("applied");
        assert_eq!(after.mixer.look(KICK).color, Some(HAND));
        assert_eq!(folder(&after, SHAKER), None);
        assert!(folder(&after, KICK).is_some());
    }
}

#[test]
fn the_song_goes_by_the_template_picked() {
    let mine = capture(&song(), &[KICK], "Mine").expect("saved");
    let (names, at) = offered(&SongTracks::Golden, std::slice::from_ref(&mine));
    assert_eq!(
        (names.as_slice(), at),
        (["Golden template", "No template", "Mine"].map(String::from).as_slice(), 0)
    );
    let own = SongTracks::Own(Box::new(mine.clone()));
    assert_eq!(offered(&own, std::slice::from_ref(&mine)).1, 2);
    let (names, at) = offered(&own, &[]);
    assert_eq!(names[at], "Mine (in this song)", "someone else's, or changed here since");
    for (n, to) in [(0, SongTracks::Golden), (1, SongTracks::Plain), (2, own)] {
        let action = chosen(n, std::slice::from_ref(&mine)).expect("a choice");
        assert_eq!(SongTracks::Golden.apply(&action), Ok(to));
    }
    assert_eq!(chosen(3, std::slice::from_ref(&mine)), None, "the song's already");
}
