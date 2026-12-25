//! How the window is arranged for the room it has: pure decisions, read
//! from the window's measured width and height and followed as they change
//! (a phone turned, a window resized), never from which platform it is.
//!
//! - **Phone** ([`Arrangement::of`]): the shell's phone form. The engraved
//!   chart under the shell's compact top bar, its foot (the tab pill, the
//!   round button) below; the palette, the Text and the Info open over the
//!   chart one at a time as a bottom [`Sheet`], and close again.
//! - **Docked** (wider): the family's sidebars, as the layout says, but
//!   never more than [`SIDES_SHARE`] of the window together, nor more than
//!   [`SIDE_SHARE`] for one: the chart keeps the largest share.
//!
//! One rule says which: the shell's own form factor, which Keyflow hands
//! the shell ([`app_shell::ui::FormFactor`]), so the two never disagree.

use app_frame::slots::{Layout, Slot, SlotAction};
use app_shell::gestures::{Detent, Settle, sheet_settle};
use app_shell::ui::FormFactor;

use crate::actions::Action;
use crate::parts;

/// A window shorter than this (logical px), and narrower than
/// [`LANDSCAPE_UNDER`], is a phone held sideways: laid out as a phone's
/// (Ignition's rule, `LAPTOP_LEAST_HEIGHT`).
pub const SHORT_PHONE: f64 = 560.0;
/// A short window this wide or wider is a laptop's, not a phone's.
pub const LANDSCAPE_UNDER: f64 = 1000.0;
/// The most of the window the docked sidebars take together.
pub const SIDES_SHARE: f64 = 0.45;
/// The most of the window one docked sidebar takes.
pub const SIDE_SHARE: f64 = 0.40;
/// The smallest a touch target is, px (Apple's guide; Google's is near it).
pub const TOUCH: f64 = 44.0;
/// A sheet at its medium detent takes this much of the room between the
/// top bar and the foot (the shell's: half)...
pub const SHEET_SHARE: f64 = 0.5;
/// ...and leaves the chart at least this much above it, px, so the
/// selected beat stays in sight...
pub const CHART_LEAST: f64 = 100.0;
/// ...but is never shorter than this, px.
pub const SHEET_LEAST: f64 = 170.0;
/// A sheet at its large detent takes this much (the shell's: all but the
/// top 8%).
pub const SHEET_LARGE: f64 = 0.92;
/// The detents a sheet settles at when it's dragged.
pub const DETENTS: [Detent; 2] = [Detent::Medium, Detent::Large];

/// No phone held upright is this wide (the widest is 440), and none on its
/// side is narrower.
const ON_ITS_SIDE: f64 = 500.0;

/// Whether a phone's window is held on its side. Not only wider than tall: an
/// upright phone's is that too while the keyboard is up (402 by 384).
#[must_use]
pub fn on_its_side(width: f64, height: f64) -> bool {
    width >= ON_ITS_SIDE && width > height
}

/// How the window is arranged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arrangement {
    /// The chart alone; the panels are sheets.
    Phone,
    /// The chart between the family's sidebars.
    Docked,
}

impl Arrangement {
    /// For a window `size` (width, height, logical px): a phone's when the
    /// shell would take its phone form for the width (under 600), or when
    /// it's a phone turned (too short for a laptop's layout and not wide
    /// as one). Unmeasured (none yet): docked.
    #[must_use]
    pub fn of(size: Option<(f64, f64)>) -> Arrangement {
        match size {
            Some((width, height)) if form_factor(width, height) == FormFactor::Phone => Arrangement::Phone,
            _ => Arrangement::Docked,
        }
    }

    /// The form the shell is told to take.
    #[must_use]
    pub fn form(self) -> FormFactor {
        match self {
            Arrangement::Phone => FormFactor::Phone,
            Arrangement::Docked => FormFactor::Desktop,
        }
    }
}

/// The one rule: the shell's own form factor for the width, a phone's too
/// when the window is a phone turned.
#[must_use]
pub fn form_factor(width: f64, height: f64) -> FormFactor {
    if FormFactor::for_width(width) == FormFactor::Phone || (height < SHORT_PHONE && width < LANDSCAPE_UNDER) {
        FormFactor::Phone
    } else {
        FormFactor::Desktop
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
            Sheet::Inspector => "Info",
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
/// open; closing, and a space (Home, or the bare Chart), close it.
/// Everything else leaves it as it is (a palette press keeps the palette up
/// to press again).
#[must_use]
pub fn sheet_after(open: Option<Sheet>, action: Action) -> Option<Sheet> {
    match action {
        Action::Palette | Action::TextPanel | Action::Inspector => {
            let wanted = Sheet::of(action);
            if open == wanted { None } else { wanted }
        }
        Action::CloseSheet | Action::Space(_) => None,
        _ => open,
    }
}

/// Shorter than this (px) a docked window drops its status line: a phone
/// turned has little height, and it is the chart's.
pub const SHORT_UNDER: f64 = 500.0;

/// How tall a sheet standing at `detent` is, px, in `area` px of room
/// between the top bar and the foot: medium, its share but leaving the chart
/// [`CHART_LEAST`] and never under [`SHEET_LEAST`]; large, nearly all of it.
#[must_use]
pub fn sheet_height(detent: Detent, area: f64) -> f64 {
    match detent {
        Detent::Large => (area * SHEET_LARGE).max(SHEET_LEAST).min(area),
        Detent::Medium | Detent::Fit => (area * SHEET_SHARE).min(area - CHART_LEAST).max(SHEET_LEAST).min(area),
    }
}

/// Room a phone's keyboard leaves, px, too little to share between the chart
/// and the text being typed: 344 on an iPhone 17 in Safari, 82 more on the
/// tallest iPhone. With no keyboard up a tall phone has over 550.
const SHORT: f64 = 440.0;

/// Whether `area` is what a keyboard leaves of a phone's window.
#[must_use]
pub fn is_short(area: f64) -> bool {
    area > 0.0 && area < SHORT
}

/// A sheet at `detent` pulled `dy` px down (up negative): its height under
/// the finger, never past the large detent, never gone.
#[must_use]
pub fn sheet_dragged(detent: Detent, dy: f64, area: f64) -> f64 {
    (sheet_height(detent, area) - dy).clamp(SHEET_LEAST / 2.0, sheet_height(Detent::Large, area))
}

/// Where a sheet at `detent` settles when it's let go after a pull of `dy`
/// px, in `area` px of room: the shell's own arithmetic
/// ([`app_shell::gestures::sheet_settle`]).
#[must_use]
pub fn sheet_settled(detent: Detent, dy: f64, area: f64) -> Settle {
    sheet_settle(detent, &DETENTS, dy, area)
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

/// A docked `layout` edited by finger in a window `width` px wide: in a
/// narrow one the palette's room is the chart's, whose foot has its keys.
#[must_use]
pub fn by_finger(layout: Layout, width: f64) -> Layout {
    let mut shown = layout;
    if width < LANDSCAPE_UNDER {
        hide(&mut shown, Slot::Left);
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
    use crate::actions::SpaceId;

    fn chart_layout() -> Layout {
        parts::spaces()
            .into_iter()
            .find(|space| space.id == SpaceId::Chart.id())
            .expect("Chart")
            .layout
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
    fn the_phone_rule_is_the_shells_form_factor_and_a_phone_turned() {
        let of = |w, h| Arrangement::of(Some((w, h)));
        // The shell's own threshold, 600: the same one, never a second.
        assert_eq!(of(390.0, 844.0), Arrangement::Phone);
        assert_eq!(of(599.0, 900.0), Arrangement::Phone);
        assert_eq!(of(600.0, 900.0), Arrangement::Docked);
        for width in [100.0, 390.0, 599.0, 600.0, 820.0, 1440.0] {
            assert_eq!(
                FormFactor::for_width(width) == FormFactor::Phone,
                of(width, 900.0) == Arrangement::Phone,
                "{width}: the shell and Keyflow agree on a tall window"
            );
        }
        // A phone held sideways is a phone too (Ignition's rule).
        assert_eq!(of(844.0, 390.0), Arrangement::Phone);
        assert_eq!(of(932.0, 430.0), Arrangement::Phone);
        // A tablet, either way up, and a laptop, are not.
        assert_eq!(of(820.0, 1180.0), Arrangement::Docked);
        assert_eq!(of(1180.0, 820.0), Arrangement::Docked);
        assert_eq!(of(1440.0, 900.0), Arrangement::Docked);
        // A wide, short window is a laptop's with little height, not a phone's.
        assert_eq!(of(1440.0, 500.0), Arrangement::Docked);
        assert_eq!(Arrangement::of(None), Arrangement::Docked, "unmeasured: as a desktop's");
    }

    #[test]
    fn a_phone_with_its_keyboard_up_is_still_upright() {
        assert!(!on_its_side(402.0, 714.0));
        assert!(!on_its_side(402.0, 384.0), "the keyboard up");
        assert!(!on_its_side(440.0, 420.0), "the widest there is");
        assert!(on_its_side(568.0, 320.0), "the narrowest on its side");
        assert!(on_its_side(874.0, 402.0) && on_its_side(874.0, 190.0));
    }

    #[test]
    fn the_shell_is_told_the_form_this_rule_chose() {
        assert_eq!(Arrangement::of(Some((844.0, 390.0))).form(), FormFactor::Phone);
        assert_eq!(Arrangement::of(Some((820.0, 1180.0))).form(), FormFactor::Desktop);
        assert_eq!(form_factor(390.0, 844.0), FormFactor::Phone);
        assert_eq!(form_factor(1440.0, 900.0), FormFactor::Desktop);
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
            None,
            "the Chart tab returns to the bare chart"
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
        // A phone upright: 700 of room under the top bar and over the foot, half to the sheet.
        let tall = sheet_height(Detent::Medium, 700.0);
        assert!((tall - 350.0).abs() < 0.01, "{tall}");
        assert!(700.0 - tall >= CHART_LEAST);
        // Turned: about 270 of room: the sheet no shorter than it needs, the chart what's left.
        let sideways = sheet_height(Detent::Medium, 270.0);
        assert_eq!(sideways, SHEET_LEAST);
        assert!(270.0 - sideways >= CHART_LEAST, "{}", 270.0 - sideways);
        // Large is nearly all of it; never taller than the room.
        assert!((sheet_height(Detent::Large, 700.0) - 644.0).abs() < 0.01);
        assert_eq!(sheet_height(Detent::Large, 100.0), 100.0);
    }

    #[test]
    fn a_sheet_dragged_follows_the_finger_and_settles_as_the_shells_does() {
        let area = 700.0;
        assert!(is_short(200.0) && is_short(344.0) && !is_short(area) && !is_short(0.0));
        let medium = sheet_height(Detent::Medium, area);
        assert_eq!(sheet_dragged(Detent::Medium, -100.0, area), medium + 100.0, "pulled up");
        assert_eq!(sheet_dragged(Detent::Medium, 100.0, area), medium - 100.0, "pushed down");
        assert_eq!(
            sheet_dragged(Detent::Medium, -9999.0, area),
            sheet_height(Detent::Large, area),
            "never past large"
        );
        assert!(sheet_dragged(Detent::Medium, 9999.0, area) > 0.0, "never gone while held");
        // Let go: a short pull stays, a long pull up is large, a long push down closes it.
        assert_eq!(sheet_settled(Detent::Medium, 3.0, area), Settle::Stay(Detent::Medium));
        assert_eq!(sheet_settled(Detent::Medium, -300.0, area), Settle::Stay(Detent::Large));
        assert_eq!(sheet_settled(Detent::Medium, 320.0, area), Settle::Dismiss);
        assert_eq!(sheet_settled(Detent::Large, 330.0, area), Settle::Stay(Detent::Medium));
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
    fn between_six_hundred_and_eleven_hundred_the_chart_has_the_largest_share() {
        for width in (600..=1100).step_by(20) {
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
    fn a_tablet_edited_by_touch_gives_the_palettes_room_to_the_chart() {
        let upright = by_finger(docked(chart_layout(), 820.0), 820.0);
        assert_eq!(chart_width(&upright, 820.0), 820.0);
        let wide = docked(chart_layout(), 1180.0);
        assert_eq!(by_finger(wide, 1180.0), wide, "on its side there is room for both");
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
        // At the narrowest it is docked (600), the one sidebar a share of it.
        let least = docked(chart_layout(), 600.0);
        assert!(chart_width(&least, 600.0) >= 600.0 * 0.5, "{}", chart_width(&least, 600.0));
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
