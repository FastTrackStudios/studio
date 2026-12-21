//! How the window is arranged for the room it has: pure decisions, read
//! from the window's measured width and height and followed as they change
//! (a phone turned, a window resized), never from which platform it is.
//!
//! - **Phone** (under [`PHONE_UNDER`] wide): the engraved chart alone, laid
//!   out for the width. The palette, the Text and the Inspector open over
//!   it one at a time as a bottom [`Sheet`], and close again.
//! - **Docked** (wider): the family's sidebars, as the layout says, but
//!   never more than [`SIDES_SHARE`] of the window together, nor more than
//!   [`SIDE_SHARE`] for one: the chart keeps the largest share.

use app_frame::slots::{Layout, Slot, SlotAction};

use crate::actions::{Action, SpaceId};
use crate::parts;

/// Narrower than this (logical px) the window is a phone's.
pub const PHONE_UNDER: f64 = 700.0;
/// The most of the window the docked sidebars take together.
pub const SIDES_SHARE: f64 = 0.45;
/// The most of the window one docked sidebar takes.
pub const SIDE_SHARE: f64 = 0.40;
/// The smallest a touch target is, px (Apple's and Google's guides agree
/// near it).
pub const TOUCH: f64 = 40.0;
/// A sheet takes this much of the height under the bars...
pub const SHEET_SHARE: f64 = 0.55;
/// ...and leaves the chart at least this much above it, px, so the
/// selected beat stays in sight...
pub const CHART_LEAST: f64 = 150.0;
/// ...but is never shorter than this, px.
pub const SHEET_LEAST: f64 = 180.0;

/// How the window is arranged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arrangement {
    /// The chart alone; the panels are sheets.
    Phone,
    /// The chart between the family's sidebars.
    Docked,
}

impl Arrangement {
    /// For a window `width` px wide; unmeasured (none yet): docked.
    #[must_use]
    pub fn of(width: Option<f64>) -> Arrangement {
        match width {
            Some(width) if width < PHONE_UNDER => Arrangement::Phone,
            _ => Arrangement::Docked,
        }
    }
}

/// What a sheet holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Sheet {
    Palette,
    Text,
    Inspector,
}

impl Sheet {
    /// The part that fills it.
    #[must_use]
    pub fn part(self) -> &'static str {
        match self {
            Sheet::Palette => parts::PALETTE,
            Sheet::Text => parts::TEXT,
            Sheet::Inspector => parts::INSPECTOR,
        }
    }

    /// What its header says.
    #[must_use]
    pub fn title(self) -> &'static str {
        match self {
            Sheet::Palette => "Palette",
            Sheet::Text => "Text",
            Sheet::Inspector => "Inspector",
        }
    }

    /// The sheet a panel's action opens.
    #[must_use]
    pub fn of(action: Action) -> Option<Sheet> {
        match action {
            Action::Palette => Some(Sheet::Palette),
            Action::TextPanel => Some(Sheet::Text),
            Action::Inspector => Some(Sheet::Inspector),
            _ => None,
        }
    }
}

/// The sheet open after `action`, with `open` before it: a panel's action
/// opens its sheet in place of any other, or closes it when it's the one
/// open; closing, and going Home, close it. Everything else leaves it as
/// it is (a palette press keeps the palette up to press again).
#[must_use]
pub fn sheet_after(open: Option<Sheet>, action: Action) -> Option<Sheet> {
    match action {
        Action::Palette | Action::TextPanel | Action::Inspector => {
            let wanted = Sheet::of(action);
            if open == wanted { None } else { wanted }
        }
        Action::CloseSheet | Action::Space(SpaceId::Home) => None,
        _ => open,
    }
}

/// Shorter than this (px) a docked window drops its status line: a phone
/// turned has little height, and it is the chart's.
pub const SHORT_UNDER: f64 = 500.0;

/// How tall a sheet is, px, in `area` px of height under the bars: its
/// share, but leaving the chart [`CHART_LEAST`] and never under
/// [`SHEET_LEAST`].
#[must_use]
pub fn sheet_height(area: f64) -> f64 {
    (area * SHEET_SHARE).min(area - CHART_LEAST).max(SHEET_LEAST)
}

/// The layout as shown in a window `width` px wide: the sidebars together
/// within [`SIDES_SHARE`] of it (the right panel goes first, then the left),
/// the one left within [`SIDE_SHARE`] (narrower, not gone). What a person
/// chose isn't changed: a wider window shows it again.
#[must_use]
pub fn docked(layout: Layout, width: f64) -> Layout {
    let mut shown = layout;
    let taken = |layout: &Layout| -> f64 {
        [layout.left, layout.right]
            .iter()
            .filter(|side| side.showing().is_some())
            .map(|side| side.width)
            .sum()
    };
    let sides = |layout: &Layout| [layout.left, layout.right].iter().filter(|side| side.showing().is_some()).count();
    for side in [Slot::Right, Slot::Left] {
        // Two sidebars together too wide: one goes. A lone one is narrowed below, not dropped.
        if sides(&shown) > 1 && taken(&shown) > width * SIDES_SHARE {
            hide(&mut shown, side);
        }
    }
    for side in [Slot::Left, Slot::Right] {
        let filled = side_of(&mut shown, side);
        if filled.showing().is_some() {
            filled.width = filled.width.min(width * SIDE_SHARE);
        }
    }
    shown
}

/// The layout as shown in a window `height` px tall: a short one has no
/// status line.
#[must_use]
pub fn for_height(layout: Layout, height: f64) -> Layout {
    if height < SHORT_UNDER {
        Layout {
            status: app_frame::slots::Filled::EMPTY,
            ..layout
        }
    } else {
        layout
    }
}

/// What to do to the stored layout before a panel's action in a window
/// `width` px wide: the sidebars the width hides are stored hidden, so a
/// press on one opens it instead of closing what wasn't there.
#[must_use]
pub fn before_panel(layout: Layout, width: f64) -> Vec<SlotAction> {
    let fits = docked(layout, width);
    [Slot::Left, Slot::Right]
        .into_iter()
        .filter(|side| layout.slot(*side).showing().is_some() && fits.slot(*side).showing().is_none())
        .map(|slot| SlotAction::Show { slot, shown: false })
        .collect()
}

/// What to do after a panel's action opened `slot`: the other sidebar
/// gives way to it when the two don't fit together (what was just opened
/// shows).
#[must_use]
pub fn after_panel(layout: Layout, slot: Slot, width: f64) -> Option<SlotAction> {
    let fits = docked(layout, width);
    (layout.slot(slot).showing().is_some() && fits.slot(slot).showing().is_none()).then(|| SlotAction::Show {
        slot: if slot == Slot::Left { Slot::Right } else { Slot::Left },
        shown: false,
    })
}

/// The slot a panel's action is on.
#[must_use]
pub fn slot_of(slots: SlotAction) -> Option<Slot> {
    match slots {
        SlotAction::Toggle { slot } | SlotAction::ShowPart { slot, .. } | SlotAction::Show { slot, .. } | SlotAction::Put { slot, .. } => {
            Some(slot)
        }
        SlotAction::Empty { .. } | SlotAction::Resize { .. } => None,
    }
}

fn side_of(layout: &mut Layout, side: Slot) -> &mut app_frame::slots::Filled {
    if side == Slot::Left { &mut layout.left } else { &mut layout.right }
}

fn hide(layout: &mut Layout, side: Slot) {
    side_of(layout, side).shown = false;
}

/// Where the engraved chart's room is, px wide: the window's less the
/// sidebars shown.
#[must_use]
pub fn chart_width(layout: &Layout, width: f64) -> f64 {
    let sides: f64 = [layout.left, layout.right]
        .iter()
        .filter(|side| side.showing().is_some())
        .map(|side| side.width)
        .sum();
    (width - sides).max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chart_layout() -> Layout {
        parts::spaces()[1].layout
    }

    /// A panel's action in a window `width` wide, as the window runs it.
    fn press(mut layout: Layout, action: Action, width: f64) -> Layout {
        let crate::actions::Does::Slots(slots) = action.does() else {
            panic!("a slot action")
        };
        let registry = parts::registry();
        for before in before_panel(layout, width) {
            layout.apply(before, &registry).expect("a slot");
        }
        layout.apply(slots, &registry).expect("a part of the registry");
        if let Some(after) = slot_of(slots).and_then(|slot| after_panel(layout, slot, width)) {
            layout.apply(after, &registry).expect("a slot");
        }
        layout
    }

    #[test]
    fn under_seven_hundred_wide_is_a_phone_and_the_rest_is_docked() {
        assert_eq!(Arrangement::of(Some(390.0)), Arrangement::Phone);
        assert_eq!(Arrangement::of(Some(699.0)), Arrangement::Phone);
        assert_eq!(Arrangement::of(Some(700.0)), Arrangement::Docked);
        assert_eq!(Arrangement::of(Some(1440.0)), Arrangement::Docked);
        assert_eq!(Arrangement::of(None), Arrangement::Docked, "unmeasured: as a desktop's");
    }

    #[test]
    fn a_panels_action_opens_its_sheet_in_place_of_the_open_one_and_again_closes_it() {
        let open = sheet_after(None, Action::Palette);
        assert_eq!(open, Some(Sheet::Palette));
        assert_eq!(sheet_after(open, Action::TextPanel), Some(Sheet::Text), "one at a time");
        assert_eq!(sheet_after(Some(Sheet::Text), Action::Inspector), Some(Sheet::Inspector));
        assert_eq!(
            sheet_after(Some(Sheet::Inspector), Action::Inspector),
            None,
            "the same again closes it"
        );
    }

    #[test]
    fn closing_and_going_home_close_the_sheet_and_other_actions_leave_it() {
        assert_eq!(sheet_after(Some(Sheet::Text), Action::CloseSheet), None);
        assert_eq!(sheet_after(Some(Sheet::Palette), Action::Space(SpaceId::Home)), None);
        assert_eq!(
            sheet_after(Some(Sheet::Palette), Action::Degree(1)),
            Some(Sheet::Palette),
            "a palette press keeps the palette up"
        );
        assert_eq!(
            sheet_after(Some(Sheet::Palette), Action::Space(SpaceId::Chart)),
            Some(Sheet::Palette)
        );
        assert_eq!(sheet_after(None, Action::CloseSheet), None);
    }

    #[test]
    fn every_sheet_is_a_part_the_registry_draws() {
        let registry = parts::registry();
        for sheet in [Sheet::Palette, Sheet::Text, Sheet::Inspector] {
            assert!(registry.get(sheet.part()).is_some(), "{sheet:?}");
            assert_eq!(
                Sheet::of(match sheet {
                    Sheet::Palette => Action::Palette,
                    Sheet::Text => Action::TextPanel,
                    Sheet::Inspector => Action::Inspector,
                }),
                Some(sheet)
            );
        }
    }

    #[test]
    fn a_sheet_leaves_the_chart_room_above_it() {
        // 844 tall less the bars: 55% to the sheet.
        let tall = sheet_height(700.0);
        assert!((tall - 385.0).abs() < 0.01, "{tall}");
        assert!(700.0 - tall >= CHART_LEAST);
        // A landscape phone: the chart's least is kept, the sheet not under its own.
        assert_eq!(sheet_height(300.0), 180.0_f64.max(150.0));
        assert!(sheet_height(500.0) <= 500.0 - CHART_LEAST);
    }

    #[test]
    fn a_desktop_keeps_the_layout_as_it_was_laid_out() {
        let layout = chart_layout();
        assert_eq!(docked(layout, 1440.0), layout, "both sidebars, their widths");
        assert_eq!(chart_width(&docked(layout, 1440.0), 1440.0), 1440.0 - 220.0 - 360.0);
    }

    #[test]
    fn a_short_window_drops_the_status_line_and_a_tall_one_keeps_it() {
        let layout = chart_layout();
        assert_eq!(for_height(layout, 390.0).status.showing(), None);
        assert_eq!(for_height(layout, 390.0).toolbar, layout.toolbar, "the rest stands");
        assert_eq!(for_height(layout, 900.0), layout);
    }

    #[test]
    fn between_seven_hundred_and_eleven_hundred_the_chart_has_the_largest_share() {
        for width in (700..=1100).step_by(20) {
            let width = f64::from(width);
            let shown = docked(chart_layout(), width);
            let sides = width - chart_width(&shown, width);
            assert!(sides <= width * SIDES_SHARE + 0.001, "{width}: the sidebars take {sides}");
            assert!(chart_width(&shown, width) > width / 2.0, "{width}: the chart is the largest share");
            // At most one sidebar at these widths.
            assert!(!(shown.left.showing().is_some() && shown.right.showing().is_some()), "{width}");
        }
    }

    #[test]
    fn the_right_panel_gives_way_first_then_the_left_and_a_wider_window_shows_both_again() {
        let layout = chart_layout();
        let narrow = docked(layout, 820.0);
        assert_eq!((narrow.left.showing(), narrow.right.showing()), (Some(parts::PALETTE), None));
        // Nothing stored changed: wider, it's all back.
        assert_eq!(docked(layout, 1440.0).right.showing(), Some(parts::TEXT));
        // One sidebar is narrowed to its share, not dropped.
        let alone = docked(
            Layout {
                left: app_frame::slots::Filled::EMPTY,
                ..layout
            },
            700.0,
        );
        assert_eq!(alone.right.showing(), Some(parts::TEXT));
        assert!((alone.right.width - 280.0).abs() < 0.01, "{}", alone.right.width);
    }

    #[test]
    fn pressing_text_in_a_narrow_window_shows_it_in_place_of_the_palette() {
        let start = chart_layout();
        // 820: the palette is what's shown; Text is stored but hidden by the width.
        let text = press(start, Action::TextPanel, 820.0);
        let shown = docked(text, 820.0);
        assert_eq!(
            (shown.left.showing(), shown.right.showing()),
            (None, Some(parts::TEXT)),
            "Text opened, the palette gave way"
        );
        // The palette back: it takes the room, Text goes.
        let palette = press(text, Action::Palette, 820.0);
        let shown = docked(palette, 820.0);
        assert_eq!((shown.left.showing(), shown.right.showing()), (Some(parts::PALETTE), None));
        // The palette pressed while it's shown hides it.
        let hidden = docked(press(palette, Action::Palette, 820.0), 820.0);
        assert_eq!((hidden.left.showing(), hidden.right.showing()), (None, None));
    }

    #[test]
    fn in_a_wide_window_both_stay_and_a_press_toggles_as_before() {
        let layout = chart_layout();
        let inspector = press(layout, Action::Inspector, 1440.0);
        assert_eq!(
            (inspector.left.showing(), inspector.right.showing()),
            (Some(parts::PALETTE), Some(parts::INSPECTOR))
        );
        let hidden = press(layout, Action::Palette, 1440.0);
        assert_eq!((hidden.left.showing(), hidden.right.showing()), (None, Some(parts::TEXT)));
    }
}
