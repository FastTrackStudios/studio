//! The bars' sizes and colours: Logic's, as Session has them (the owner,
//! 2026-12-15). An app tints its grounds ([`Grounds`]); the pills keep
//! these.

/// The title strip's height, points: a Mac's own title bar (Logic's).
pub const STRIP_H: f64 = 28.0;
/// How far in the first traffic light sits, points: where macOS puts it.
pub const LIGHTS_LEFT: f64 = 7.0;
/// The control bar under the strip, points (Logic's: its pills about 31
/// tall in a row about 46).
pub const CONTROL_BAR_H: f64 = 46.0;
/// The toolbar row under the control bar, points.
pub const TOOLBAR_H: f64 = 34.0;
/// The status line at the window's foot, points.
pub const STATUS_H: f64 = 22.0;

/// A tab's height, centred in the strip as the traffic lights are.
pub const TAB_H: f64 = 22.0;
/// The open tab: a selection a shade lighter than the strip.
pub const TAB_OPEN: &str = "#2c2d33";

/// A pill's fill and its rim.
pub const PILL: &str = "#1b1c20";
pub const RIM: &str = "#2e3036";
/// Text on the bars: full, dimmed, faint.
pub const INK: &str = "#e5e7eb";
pub const DIM: &str = "#8b9099";
pub const FAINT: &str = "#5d6169";
/// A chip raised off a well.
pub const RAISED: &str = "#26292f";
/// The display's dark well.
pub const LCD: &str = "#0e0f11";
/// Logic's colours: playing green, recording red, looping yellow, the click
/// and count-in purple.
pub const GREEN: &str = "#22a559";
pub const RED: &str = "#e5484d";
pub const YELLOW: &str = "#f5c542";
pub const PURPLE: &str = "#8b5cf6";

/// The grounds an app draws its bars on: the strip and the control bar
/// read as one bar, a seam under them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Grounds {
    /// The title strip's.
    pub strip: &'static str,
    /// The control bar's and the toolbar row's.
    pub bar: &'static str,
    /// The dark line under the bars, between them and the work.
    pub seam: &'static str,
    /// The sidebars' and the status line's.
    pub panel: &'static str,
    /// The line between a sidebar and the centre.
    pub rule: &'static str,
}

impl Grounds {
    /// Session's (and the family's until an app tints its own).
    pub const SESSION: Grounds = Grounds {
        strip: "#1d1e22",
        bar: "#1d1e22",
        seam: "#0d0e10",
        panel: "#141518",
        rule: "#2a2c31",
    };

    /// Keyflow's: near-black tinted toward its magenta (docs/apps.md,
    /// "Keyflow": desk `#0A0609`, surface `#171016`, rule `#33282F`).
    pub const KEYFLOW: Grounds = Grounds {
        strip: "#171016",
        bar: "#171016",
        seam: "#0A0609",
        panel: "#120C11",
        rule: "#33282F",
    };
}
