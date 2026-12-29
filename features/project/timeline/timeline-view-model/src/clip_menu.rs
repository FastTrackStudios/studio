//! What a right click on a clip or on an empty lane offers: commands with a
//! key of their own already, done where the press was ([`Here`]) when they're
//! done at the edit cursor, and a clip's colour.

use item::{Item, ItemAction, ItemId};
use key_bindings::Command;
use project::ProjectState;
use timeline::{Presence, Timeline};
use track::TrackId;

use crate::Edit;

/// The colours a clip is given with one click (a region's are the same).
pub const COLOURS: [u32; 6] = [0xd66666, 0xe1a753, 0x76bf85, 0x559bea, 0x9875dc, 0xcd77aa];

/// Where a menu was asked for: what stands in for the edit cursor and the
/// selected track in a command run from it. The cursor itself stays put, and
/// so does what's playing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Here {
    pub seconds: f64,
    /// The empty lane's, for a paste.
    pub track: Option<TrackId>,
}

impl Here {
    /// `timeline` with the edit cursor (and the selected track) here.
    #[must_use]
    pub fn placed(self, timeline: &Timeline) -> Timeline {
        let mut placed = timeline.clone();
        placed.presence.edit_cursor = self.seconds;
        if let Some(track) = self.track {
            placed.presence.tracks = vec![track];
        }
        placed
    }
}

/// One row: a command by the words for what it does here.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub label: &'static str,
    pub command: Command,
    /// Run where the menu was asked for, not at the edit cursor.
    pub here: Option<Here>,
    /// Whether it would do anything now; else it's drawn faint.
    pub on: bool,
}

/// A menu: what it's about, its rows in groups, and the clips its colours
/// are for (none: no colours).
#[derive(Debug, Clone, PartialEq)]
pub struct ClipMenu {
    pub heading: String,
    pub groups: Vec<Vec<Row>>,
    pub coloured: Vec<ItemId>,
}

/// The menu of the clip `id`, asked for at `seconds`: for every clip
/// selected with it, or the razor areas. None once the clip is gone.
#[must_use]
pub fn of_clip(project: &ProjectState, presence: &Presence, id: ItemId, seconds: f64) -> Option<ClipMenu> {
    let pressed = project.items.get(id)?;
    let picked: Vec<&Item> = if presence.items.contains(&id) {
        presence.items.iter().filter_map(|id| project.items.get(*id)).collect()
    } else {
        vec![pressed]
    };
    let areas = !presence.razor.is_empty();
    // A locked clip isn't split or faded (cut and deleted it is: `item`).
    let inside = |item: &&Item| !item.locked && item.position < seconds && seconds < item.end();
    let reached = picked.iter().any(|item| inside(item));
    let here = Some(Here { seconds, track: None });
    let row = |label, command, on| Row {
        label,
        command,
        here: None,
        on,
    };
    let at = |label, command| Row {
        here,
        ..row(label, command, reached)
    };
    let split = if areas {
        row("Split at the area's edges", Command::SplitAtCursor, true)
    } else {
        at("Split here", Command::SplitAtCursor)
    };
    let muted = picked.iter().all(|item| item.muted);
    Some(ClipMenu {
        heading: if areas {
            "Selected area".to_owned()
        } else if let [one] = picked.as_slice() {
            crate::item_name_in(one, &project.show)
        } else {
            format!("{} clips", picked.len())
        },
        groups: vec![
            vec![
                split,
                at("Fade in to here", Command::FadeInToCursor),
                at("Fade out from here", Command::FadeOutFromCursor),
            ],
            vec![
                row(
                    if muted { "Unmute" } else { "Mute" },
                    Command::MuteSelectedItems,
                    !presence.items.is_empty(),
                ),
                row("Cut", Command::CutItems, true),
                row("Copy", Command::CopyItems, true),
                row("Duplicate", Command::DuplicateItems, true),
                row("Delete", Command::DeleteSelectedItems, true),
            ],
        ],
        coloured: picked.iter().map(|item| item.id).collect(),
    })
}

/// The menu of the empty lane of `track`, asked for at `seconds`; `holds`
/// when something has been copied or cut.
#[must_use]
pub fn of_lane(project: &ProjectState, track: TrackId, seconds: f64, holds: bool) -> Option<ClipMenu> {
    let heading = project.tracks.get(track)?.name.clone();
    let here = |track| Some(Here { seconds, track });
    Some(ClipMenu {
        heading,
        groups: vec![vec![
            Row {
                label: "Paste here",
                command: Command::PasteItems,
                here: here(Some(track)),
                on: holds,
            },
            Row {
                label: "Marker here",
                command: Command::InsertMarker,
                here: here(None),
                on: true,
            },
            Row {
                label: "Select all clips",
                command: Command::SelectAllItems,
                here: None,
                on: !project.items.all().is_empty(),
            },
        ]],
        coloured: Vec::new(),
    })
}

/// `items` in `color`, or their track's again: one step.
#[must_use]
pub fn colour(items: &[ItemId], color: Option<u32>) -> Edit {
    Edit::Together(items.iter().map(|id| ItemAction::SetItemColor { id: *id, color }.into()).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use track::{Track, TrackAction};

    const VOCAL: TrackId = TrackId(1);
    const FIRST: ItemId = ItemId(10);
    const SECOND: ItemId = ItemId(11);

    fn song() -> ProjectState {
        let clip = |id, at| {
            ItemAction::AddItem {
                item: Item::new(id, VOCAL, "audio", at, 4.0),
            }
            .into()
        };
        ProjectState::default()
            .apply_all(&[
                TrackAction::AddTrack {
                    track: Track::new(VOCAL, "Vocal"),
                }
                .into(),
                clip(FIRST, 2.0),
                clip(SECOND, 8.0),
            ])
            .expect("builds")
    }

    fn row(menu: &ClipMenu, command: Command) -> Row {
        let mut rows = menu.groups.iter().flatten();
        rows.find(|row| row.command == command).expect("in the menu").clone()
    }

    /// What `row` comes to on `song`, with `timeline` as it is.
    fn run(song: &ProjectState, timeline: &Timeline, row: &Row, held: &[Item]) -> ProjectState {
        use crate::commands::{Asked, Now, resolve};
        let timeline = row.here.map_or_else(|| timeline.clone(), |here| here.placed(timeline));
        let asked = resolve(
            row.command,
            &Now {
                project: song,
                timeline: &timeline,
                playing: false,
                looping: false,
                metronome: false,
                playhead: 0.0,
                loop_range: None,
                held,
                held_from: None,
            },
        );
        asked.into_iter().fold(song.clone(), |song, asked| match asked {
            Asked::Edit(Edit::Project(action)) => song.apply_all(&[action]).expect("applies"),
            Asked::Edit(Edit::Together(actions)) => song.apply_all(&actions).expect("applies"),
            _ => song,
        })
    }

    #[test]
    fn a_clips_menu_splits_and_fades_where_it_was_pressed_not_at_the_cursor() {
        let song = song();
        let mut timeline = Timeline::default();
        timeline.presence.items = vec![FIRST];
        timeline.presence.edit_cursor = 5.5;
        let menu = of_clip(&song, &timeline.presence, FIRST, 3.0).expect("a clip");
        assert_eq!(menu.coloured, [FIRST]);

        let split = run(&song, &timeline, &row(&menu, Command::SplitAtCursor), &[]);
        let mut starts: Vec<f64> = split.items.all().iter().map(|item| item.position).collect();
        starts.sort_by(f64::total_cmp);
        assert_eq!(starts, [2.0, 3.0, 8.0]);

        let faded = run(&song, &timeline, &row(&menu, Command::FadeInToCursor), &[]);
        assert_eq!(faded.items.get(FIRST).expect("there").fade_in.seconds, 1.0);
        let faded = run(&song, &timeline, &row(&menu, Command::FadeOutFromCursor), &[]);
        assert_eq!(faded.items.get(FIRST).expect("there").fade_out.seconds, 3.0);
        assert_eq!(timeline.presence.edit_cursor, 5.5, "the cursor stays");
    }

    #[test]
    fn a_menu_on_one_of_several_selected_clips_is_for_all_of_them() {
        let song = song();
        let mut timeline = Timeline::default();
        timeline.presence.items = vec![FIRST, SECOND];
        let menu = of_clip(&song, &timeline.presence, SECOND, 9.0).expect("a clip");
        assert_eq!(menu.heading, "2 clips");
        let mute = row(&menu, Command::MuteSelectedItems);
        assert_eq!(mute.label, "Mute");
        let muted = run(&song, &timeline, &mute, &[]);
        assert!(muted.items.all().iter().all(|item| item.muted));
        let menu = of_clip(&muted, &timeline.presence, SECOND, 9.0).expect("a clip");
        assert_eq!(row(&menu, Command::MuteSelectedItems).label, "Unmute");
        let Edit::Together(actions) = colour(&menu.coloured, Some(COLOURS[0])) else {
            panic!("one step")
        };
        let red = song.apply_all(&actions).expect("applies");
        assert!(red.items.all().iter().all(|item| item.color == Some(COLOURS[0])));
    }

    #[test]
    fn what_a_locked_clip_refuses_is_faint() {
        let locked = ItemAction::SetItemLock { id: FIRST, locked: true }.into();
        let song = song().apply_all(&[locked]).expect("applies");
        let mut presence = Presence::default();
        presence.items = vec![FIRST];
        let menu = of_clip(&song, &presence, FIRST, 3.0).expect("a clip");
        for command in [Command::SplitAtCursor, Command::FadeInToCursor, Command::FadeOutFromCursor] {
            assert!(!row(&menu, command).on, "{command:?}");
        }
        assert!(row(&menu, Command::CopyItems).on);
    }

    #[test]
    fn an_empty_lanes_menu_pastes_on_it_where_it_was_pressed() {
        let song = song();
        assert!(!row(&of_lane(&song, VOCAL, 20.0, false).expect("a track"), Command::PasteItems).on);
        let menu = of_lane(&song, VOCAL, 20.0, true).expect("a track");
        let held = [song.items.get(FIRST).expect("there").clone()];
        let pasted = run(&song, &Timeline::default(), &row(&menu, Command::PasteItems), &held);
        assert!(pasted.items.all().iter().any(|item| item.position == 20.0 && item.track == VOCAL));
        let marked = run(&song, &Timeline::default(), &row(&menu, Command::InsertMarker), &[]);
        assert_eq!(marked.marks.markers()[0].at, 20.0);
    }
}
