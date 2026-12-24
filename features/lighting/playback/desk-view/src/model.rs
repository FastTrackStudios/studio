//! What the desk screen shows and what each press asks for, pure: the
//! board made from the desk and what's live ([`board`]), and a press made
//! the `playback.*` action it is ([`EntryButton::press`]).

use playback::{Column, ColumnId, Content, Desk, EntryId, Exclusive, Live, Mode, Owner, PlaybackAction, Tier};

/// The desk as the screen shows it: a card per column, in the desk's order.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Board {
    pub columns: Vec<ColumnCard>,
}

/// One column: its name, what it is, who holds it, and its entries.
#[derive(Debug, Clone, PartialEq)]
pub struct ColumnCard {
    pub id: ColumnId,
    pub name: String,
    /// Its family and tier, in a word each ("colour", "look").
    pub family: String,
    pub tier: Tier,
    /// Any number of entries live at once (hits, specials).
    pub any: bool,
    /// Who has it: "timeline", "auto", or the person's name.
    pub whose: String,
    /// A hand's hold that outlasts the next clip.
    pub locked: bool,
    /// Something of it is live or held now.
    pub active: bool,
    pub entries: Vec<EntryButton>,
}

/// One entry's button.
#[derive(Debug, Clone, PartialEq)]
pub struct EntryButton {
    pub column: ColumnId,
    pub id: EntryId,
    pub name: String,
    /// What it plays, in a word or two ("colour Red", "scene Verse", "off").
    pub plays: String,
    /// Held while pressed (a flash), else selected (a latch).
    pub flash: bool,
    /// Selected now.
    pub live: bool,
    /// Held down now (a flash).
    pub held: bool,
}

impl EntryButton {
    /// What pressing (`down`) or letting go of this button asks for: a latch
    /// selects on the press and asks nothing on letting go; a flash is held
    /// from the press to the letting go.
    #[must_use]
    pub fn press(&self, down: bool) -> Option<PlaybackAction> {
        match (self.flash, down) {
            (true, down) => Some(PlaybackAction::FlashEntry {
                column: self.column,
                entry: self.id,
                down,
            }),
            (false, true) => Some(PlaybackAction::SelectEntry {
                column: self.column,
                entry: self.id,
            }),
            (false, false) => None,
        }
    }
}

impl ColumnCard {
    /// The column's release: nothing of it live, its hold let go.
    #[must_use]
    pub fn release(&self) -> PlaybackAction {
        PlaybackAction::ReleaseColumn { column: self.id }
    }

    /// Its lock, the other way round.
    #[must_use]
    pub fn toggle_lock(&self) -> PlaybackAction {
        PlaybackAction::LockColumn {
            column: self.id,
            on: !self.locked,
        }
    }
}

/// A word for `value`'s serde name ("colour", "look").
fn word<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// What `content` plays, in a word or two.
#[must_use]
pub fn plays(content: &Content) -> String {
    match content {
        Content::Palette { palette } => format!("{} {}", word(&palette.kind), palette.name),
        Content::Scene { scene } => format!("scene {scene}"),
        Content::Off => "off".into(),
        Content::Nothing => "nothing".into(),
    }
}

fn whose(owner: &Owner) -> String {
    match owner {
        Owner::Timeline => "timeline".into(),
        Owner::Auto => "auto".into(),
        Owner::Hand { by } => by.clone(),
    }
}

fn card(column: &Column, live: &Live) -> ColumnCard {
    let state = live.columns.get(&column.id);
    let selected = |id: EntryId| state.is_some_and(|s| s.live.contains(&id));
    let held = |id: EntryId| state.is_some_and(|s| s.held.contains(&id));
    ColumnCard {
        id: column.id,
        name: column.name.clone(),
        family: word(&column.family),
        tier: column.tier,
        any: column.exclusive == Exclusive::Any,
        whose: state.map_or_else(|| "timeline".into(), |s| whose(&s.owner)),
        locked: state.is_some_and(|s| s.locked),
        active: state.is_some_and(|s| !s.live.is_empty() || !s.held.is_empty()),
        entries: column
            .entries
            .iter()
            .map(|entry| EntryButton {
                column: column.id,
                id: entry.id,
                name: entry.name.clone(),
                plays: plays(&entry.content),
                flash: entry.mode == Mode::Flash,
                live: selected(entry.id),
                held: held(entry.id),
            })
            .collect(),
    }
}

/// The board for `desk` as `live` has it.
#[must_use]
pub fn board(desk: &Desk, live: &Live) -> Board {
    Board {
        columns: desk.columns.iter().map(|column| card(column, live)).collect(),
    }
}

#[cfg(test)]
mod tests {
    use palette::{PaletteKind, PaletteRef, Target};
    use playback::{DeskAction, Entry, Family};

    use super::*;

    fn desk() -> Desk {
        let red = Entry {
            id: EntryId(1),
            name: "Red".into(),
            content: Content::Palette {
                palette: PaletteRef {
                    kind: PaletteKind::Colour,
                    name: "Red".into(),
                },
            },
            mode: Mode::Latch,
            releases_all: false,
            tags: Vec::new(),
        };
        let stab = Entry {
            id: EntryId(1),
            name: "Stab".into(),
            mode: Mode::Flash,
            ..red.clone()
        };
        let colour = Column {
            entries: vec![
                red,
                Entry {
                    id: EntryId(2),
                    name: "OFF".into(),
                    content: Content::Off,
                    mode: Mode::Latch,
                    releases_all: false,
                    tags: Vec::new(),
                },
            ],
            ..Column::new(ColumnId(1), "Front colour", Some(Target::Group("Front".into())), Family::Colour)
        };
        let hits = Column {
            exclusive: Exclusive::Any,
            tier: Tier::Hit,
            entries: vec![stab],
            ..Column::new(ColumnId(2), "Hits", None, Family::Hit)
        };
        let desk = Desk::default().apply(&DeskAction::AddColumn { column: colour, index: 0 }).unwrap();
        desk.apply(&DeskAction::AddColumn { column: hits, index: 1 }).unwrap()
    }

    #[test]
    fn the_board_shows_each_columns_entries_whats_live_and_whose() {
        let quiet = board(&desk(), &Live::default());
        assert_eq!(
            quiet
                .columns
                .iter()
                .map(|c| (c.name.as_str(), c.family.as_str(), c.whose.as_str(), c.active))
                .collect::<Vec<_>>(),
            vec![("Front colour", "colour", "timeline", false), ("Hits", "hit", "timeline", false)]
        );
        assert_eq!(quiet.columns[0].entries[0].plays, "colour Red");
        let by = Owner::Hand { by: "JT".into() };
        let live = Live::default()
            .apply(
                &desk(),
                &PlaybackAction::SelectEntry {
                    column: ColumnId(1),
                    entry: EntryId(1),
                },
                &by,
                0.0,
            )
            .unwrap();
        let live = live
            .apply(
                &desk(),
                &PlaybackAction::LockColumn {
                    column: ColumnId(1),
                    on: true,
                },
                &by,
                0.0,
            )
            .unwrap();
        let live = live
            .apply(
                &desk(),
                &PlaybackAction::FlashEntry {
                    column: ColumnId(2),
                    entry: EntryId(1),
                    down: true,
                },
                &by,
                0.0,
            )
            .unwrap();
        let shown = board(&desk(), &live);
        let colour = &shown.columns[0];
        assert_eq!(
            (
                colour.whose.as_str(),
                colour.locked,
                colour.active,
                colour.entries[0].live,
                colour.entries[1].live
            ),
            ("JT", true, true, true, false)
        );
        assert!(shown.columns[1].entries[0].held && shown.columns[1].any);
    }

    #[test]
    fn a_press_is_the_playback_action_a_hand_makes() {
        let shown = board(&desk(), &Live::default());
        let (red, stab) = (&shown.columns[0].entries[0], &shown.columns[1].entries[0]);
        assert_eq!(
            red.press(true),
            Some(PlaybackAction::SelectEntry {
                column: ColumnId(1),
                entry: EntryId(1)
            })
        );
        assert_eq!(red.press(false), None, "a latch asks nothing when let go");
        assert_eq!(
            stab.press(true),
            Some(PlaybackAction::FlashEntry {
                column: ColumnId(2),
                entry: EntryId(1),
                down: true
            })
        );
        assert_eq!(
            stab.press(false),
            Some(PlaybackAction::FlashEntry {
                column: ColumnId(2),
                entry: EntryId(1),
                down: false
            })
        );
        assert_eq!(shown.columns[0].release(), PlaybackAction::ReleaseColumn { column: ColumnId(1) });
        assert_eq!(
            shown.columns[0].toggle_lock(),
            PlaybackAction::LockColumn {
                column: ColumnId(1),
                on: true
            }
        );
    }
}
