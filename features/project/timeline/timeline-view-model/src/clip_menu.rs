//! What a right click on a clip or on an empty lane offers: commands with a
//! key of their own already, done where the press was ([`Here`]) when they're
//! done at the edit cursor, and a clip's colour.

use item::{Item, ItemAction, ItemId};
use key_bindings::Command;
use project::ProjectState;
use timeline::{Presence, RazorArea, Timeline, TimelineAction};
use track::TrackId;

use crate::{Edit, commands::Asked};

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

/// `asked`, of a command run [`Here`], without what moves the edit cursor (a
/// paste leaves it at the end of what it put down).
pub fn leave_the_cursor(asked: &mut Vec<Asked>) {
    asked.retain(|asked| !matches!(asked, Asked::Edit(Edit::Timeline(TimelineAction::SetEditCursor { .. }))));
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

/// Whether `areas` hold any of a clip that isn't locked: on their own
/// tracks, or inside one that's a folder.
fn hold_any(project: &ProjectState, areas: &[RazorArea]) -> bool {
    let within = |mut track: TrackId, folder: TrackId| loop {
        if track == folder {
            return true;
        }
        let Some(parent) = project.tracks.get(track).and_then(|track| track.parent) else {
            return false;
        };
        track = parent;
    };
    let holds =
        |area: &RazorArea, item: &Item| item.position < area.range.end && area.range.start < item.end() && within(item.track, area.track);
    let mut free = project.items.all().iter().filter(|item| !item.locked);
    free.any(|item| areas.iter().any(|area| holds(area, item)))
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
    // What's done to all of them passes over a locked one.
    let free = if areas {
        hold_any(project, &presence.razor)
    } else {
        picked.iter().any(|item| !item.locked)
    };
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
        row("Split at the area's edges", Command::SplitAtCursor, free)
    } else {
        at("Split here", Command::SplitAtCursor)
    };
    let muted = picked.iter().all(|item| item.muted);
    let mut first = vec![
        split,
        at("Fade in to here", Command::FadeInToCursor),
        at("Fade out from here", Command::FadeOutFromCursor),
        at("Stretch marker here", Command::AddStretchMarker),
    ];
    // Only what has one is offered its removal.
    if !areas && picked.iter().any(|item| !item.locked && !item.stretch_markers.is_empty()) {
        first.push(at("Remove nearest stretch marker", Command::RemoveStretchMarker));
        first.push(row("Remove all stretch markers", Command::ClearStretchMarkers, free));
    }
    // One MIDI clip, edited where it lies.
    if !areas && matches!(picked.as_slice(), [one] if one.kind == midi_item::KIND) {
        first.push(row("Edit notes here", Command::MidiEditInline, presence.items.contains(&id)));
    }
    Some(ClipMenu {
        heading: if areas {
            "Selected area".to_owned()
        } else if let [one] = picked.as_slice() {
            crate::item_name_in(one, &project.show)
        } else {
            format!("{} clips", picked.len())
        },
        groups: vec![
            first,
            vec![
                // Clips are muted whole: an area's aren't those selected.
                row(
                    if muted && !areas { "Unmute" } else { "Mute" },
                    Command::MuteSelectedItems,
                    !areas && !presence.items.is_empty(),
                ),
                row("Cut", Command::CutItems, free),
                row("Copy", Command::CopyItems, free),
                row("Duplicate", Command::DuplicateItems, free),
                row("Delete", Command::DeleteSelectedItems, free),
            ],
        ],
        // Whole clips too.
        coloured: if areas {
            Vec::new()
        } else {
            picked.iter().map(|item| item.id).collect()
        },
    })
}

/// The menu of the empty lane of `track`, asked for at `seconds`, with what's
/// been copied or cut from `held` tracks (none: nothing has). From several, a
/// paste puts each on its own.
#[must_use]
pub fn of_lane(project: &ProjectState, track: TrackId, seconds: f64, held: usize) -> Option<ClipMenu> {
    let heading = project.tracks.get(track)?.name.clone();
    let here = |track| Some(Here { seconds, track });
    Some(ClipMenu {
        heading,
        groups: vec![vec![
            Row {
                label: if held > 1 {
                    "Paste here, on their own tracks"
                } else {
                    "Paste here"
                },
                command: Command::PasteItems,
                here: here(Some(track)),
                on: held > 0,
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

/// Move a clip between two touching cuts. Keep both outer edges fixed and
/// refuse ambiguous cuts or trims that would need missing source material.
#[must_use]
pub fn slide(song: &ProjectState, id: ItemId, by: f64) -> Option<Edit> {
    let clip = song.items.get(id)?;
    let same_lane = song
        .items
        .all()
        .iter()
        .filter(|other| other.track == clip.track && other.lane == clip.lane && other.id != id);
    let mut before = same_lane.clone().filter(|item| (item.end() - clip.position).abs() < 1e-9);
    let mut after = same_lane.filter(|item| (item.position - clip.end()).abs() < 1e-9);
    let left = before.next()?;
    let right = after.next()?;
    // A single cut must never take one mic out of phase with its kit.
    if song.editing.group_of(clip.track).is_some() || [left, clip, right].iter().any(|item| item.group.is_some()) {
        return None;
    }
    let start = clip.position + by;
    let end = start + clip.length;
    if !by.is_finite()
        || by == 0.0
        || before.next().is_some()
        || after.next().is_some()
        || left.locked
        || clip.locked
        || right.locked
        || start <= left.position
        || end >= right.end()
    {
        return None;
    }
    for (item, from, to) in [(left, left.position, start), (right, end, right.end())] {
        let mut trimmed = item.clone();
        trimmed.cut_to(from, to);
        if trimmed.offset < -1e-9 || trimmed.takes.iter().any(|take| take.offset < -1e-9) {
            return None;
        }
    }
    Some(Edit::Together(vec![
        ItemAction::TrimItem {
            id: left.id,
            start: left.position,
            end: start,
        }
        .into(),
        ItemAction::MoveItem {
            id,
            track: clip.track,
            position: start,
        }
        .into(),
        ItemAction::TrimItem {
            id: right.id,
            start: end,
            end: right.end(),
        }
        .into(),
    ]))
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

    #[test]
    fn slide_moves_both_cuts_together_and_respects_locks_and_source_limits() {
        let middle = ItemId(12);
        let song = song()
            .apply_all(&[ItemAction::AddItem {
                item: Item::new(middle, VOCAL, "audio", 6.0, 2.0),
            }
            .into()])
            .unwrap();
        let Some(Edit::Together(actions)) = slide(&song, middle, 0.25) else {
            panic!("slide")
        };
        let moved = song.apply_all(&actions).unwrap();
        let items = &moved.items;
        assert_eq!(items.get(FIRST).unwrap().end(), 6.25);
        assert_eq!(items.get(middle).unwrap().position, 6.25);
        assert_eq!(items.get(SECOND).unwrap().position, 8.25);
        assert_eq!(items.get(SECOND).unwrap().offset, 0.25);
        assert_eq!(items.get(SECOND).unwrap().end(), 12.0);
        assert!(slide(&moved, middle, -0.25).is_some());
        assert!(slide(&song, middle, -0.25).is_none());
        assert!(slide(&song, middle, 4.0).is_none());
        let locked = song
            .apply_all(&[ItemAction::SetItemLock { id: FIRST, locked: true }.into()])
            .unwrap();
        assert!(slide(&locked, middle, 0.25).is_none());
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
        // Passed over by these: nothing would happen, or worse, a paste
        // after such a copy would put down what was copied before.
        for command in [
            Command::CutItems,
            Command::CopyItems,
            Command::DuplicateItems,
            Command::DeleteSelectedItems,
        ] {
            assert!(!row(&menu, command).on, "{command:?}");
        }
        assert!(row(&menu, Command::MuteSelectedItems).on, "muted it is");
        presence.items = vec![FIRST, SECOND];
        let menu = of_clip(&song, &presence, FIRST, 3.0).expect("a clip");
        assert!(row(&menu, Command::CopyItems).on, "the other one isn't locked");
    }

    #[test]
    fn a_menu_in_an_area_is_for_the_area_not_for_the_clips_selected() {
        let song = song();
        let mut presence = Presence::default();
        presence.items = vec![SECOND];
        presence.razor = vec![RazorArea {
            track: VOCAL,
            range: timeline::Range { start: 2.5, end: 3.5 },
        }];
        let menu = of_clip(&song, &presence, FIRST, 3.0).expect("a clip");
        assert_eq!(menu.heading, "Selected area");
        assert!(row(&menu, Command::CopyItems).on);
        let mute = row(&menu, Command::MuteSelectedItems);
        assert_eq!((mute.label, mute.on), ("Mute", false), "it would mute the other clip");
        assert!(menu.coloured.is_empty(), "a colour is a whole clip's");
        let locked = ItemAction::SetItemLock { id: FIRST, locked: true }.into();
        let menu = of_clip(&song.apply_all(&[locked]).expect("applies"), &presence, FIRST, 3.0).expect("a clip");
        assert!(!row(&menu, Command::CopyItems).on, "nothing in it to copy");
    }

    #[test]
    fn an_empty_lanes_menu_pastes_on_it_where_it_was_pressed() {
        let song = song();
        assert!(!row(&of_lane(&song, VOCAL, 20.0, 0).expect("a track"), Command::PasteItems).on);
        let menu = of_lane(&song, VOCAL, 20.0, 1).expect("a track");
        let held = [song.items.get(FIRST).expect("there").clone()];
        let pasted = run(&song, &Timeline::default(), &row(&menu, Command::PasteItems), &held);
        assert!(pasted.items.all().iter().any(|item| item.position == 20.0 && item.track == VOCAL));
        let several = row(&of_lane(&song, VOCAL, 20.0, 2).expect("a track"), Command::PasteItems);
        assert_eq!(several.label, "Paste here, on their own tracks");
        let marked = run(&song, &Timeline::default(), &row(&menu, Command::InsertMarker), &[]);
        assert_eq!(marked.marks.markers()[0].at, 20.0);
    }
}

/// None means the selection has different values. A blank field is a real value.
#[derive(Clone, Debug, PartialEq)]
pub struct Properties {
    pub ids: Vec<ItemId>,
    pub name: Option<String>,
    pub notes: Option<String>,
    pub locked: Option<bool>,
    pub colour: Option<Option<u32>>,
    pub blocked: bool,
}

impl Properties {
    #[must_use]
    pub fn read(project: &ProjectState, ids: &[ItemId]) -> Option<Self> {
        let mut clips = ids.iter().filter_map(|id| project.items.get(*id));
        let first = clips.next()?;
        let mut result = Self {
            ids: vec![first.id],
            name: Some(first.name.clone()),
            notes: Some(first.notes.clone()),
            locked: Some(first.locked),
            colour: Some(first.color),
            blocked: false,
        };
        for item in clips {
            result.ids.push(item.id);
            if item.name != first.name {
                result.name = None;
            }
            if item.notes != first.notes {
                result.notes = None;
            }
            if item.locked != first.locked {
                result.locked = None;
            }
            if item.color != first.color {
                result.colour = None;
            }
        }
        result.blocked = result
            .ids
            .iter()
            .filter_map(|id| project.items.get(*id))
            .any(|item| project.tracks.get(item.track).is_some_and(|t| t.edit_locked));
        Some(result)
    }

    /// Fields left untouched keep each item's own value.
    #[must_use]
    pub fn change(&self, name: Option<String>, notes: Option<String>, locked: Option<bool>) -> Option<Edit> {
        if self.blocked {
            return None;
        }
        let mut actions = Vec::new();
        for &id in &self.ids {
            if let Some(name) = name.as_ref().filter(|_| name != self.name) {
                actions.push(ItemAction::RenameItem { id, name: name.clone() }.into());
            }
            if let Some(notes) = notes.as_ref().filter(|_| notes != self.notes) {
                actions.push(ItemAction::SetItemNotes { id, notes: notes.clone() }.into());
            }
            if let Some(locked) = locked.filter(|_| locked != self.locked) {
                actions.push(ItemAction::SetItemLock { id, locked }.into());
            }
        }
        (!actions.is_empty()).then_some(Edit::Together(actions))
    }
}

#[cfg(test)]
mod properties_tests {
    use super::*;
    use track::{Track, TrackAction};

    #[test]
    fn edit_lock_notes_and_colour_survive_mixed_inspector_edits() {
        let track = TrackId(1);
        let ids = [ItemId(1), ItemId(2)];
        let mut first = Item::new(ids[0], track, "audio", 0., 2.);
        first.name = "Lead".into();
        first.notes = "Double".into();
        first.color = Some(COLOURS[0]);
        first.locked = true;
        let project = ProjectState::from_parts([Track::new(track, "Voice")], [first, Item::new(ids[1], track, "audio", 3., 2.)]);
        let properties = Properties::read(&project, &ids).unwrap();
        assert_eq!(
            (
                properties.name.as_ref(),
                properties.notes.as_ref(),
                properties.locked,
                properties.colour
            ),
            (None, None, None, None)
        );
        let mut memo = crate::ItemsMemo::default();
        let rows = memo.items(&project, None);
        assert_eq!(rows[0].label.as_deref(), Some("Locked · Note · Lead"));
        assert_eq!(rows[0].color, Some(COLOURS[0]));
        let Some(Edit::Together(actions)) = properties.change(Some("Vocal".into()), None, Some(false)) else {
            panic!()
        };
        let after = project.apply_all(&actions).unwrap();
        let rows = memo.items(&after, None);
        assert_eq!(rows, crate::items(&after, None));
        assert_eq!(rows[0].label.as_deref(), Some("Note · Vocal"));
        assert_eq!(rows[1].label.as_deref(), Some("Vocal"));
        let Some(Edit::Together(actions)) = Properties::read(&after, &ids)
            .unwrap()
            .change(None, Some("Final".into()), Some(true))
        else {
            panic!()
        };
        let after = after.apply_all(&actions).unwrap();
        assert!(
            after
                .items
                .all()
                .iter()
                .all(|i| i.name == "Vocal" && i.notes == "Final" && i.locked)
        );
        let locked = after
            .apply(&TrackAction::SetTrackEditLock { id: track, locked: true }.into())
            .unwrap();
        let props = Properties::read(&locked, &ids).unwrap();
        assert!(props.blocked);
        assert!(props.change(None, None, Some(false)).is_none());
    }
}
