//! The surface's file: a grid, the variables it keeps, and its elements,
//! each placed on the grid, styled, and shown when its condition holds.
//! Written in styx (`surfaces/lighting.styx`), read by [`Surface::parse`].

use facet::Facet;

use crate::SurfaceError;

/// One surface.
#[derive(Facet, Debug, Clone, PartialEq)]
pub struct Surface {
    /// What a person calls it ("Lighting").
    pub name: String,
    /// The grid elements are placed on, in cells; the pane stretches it to fit.
    pub grid: Grid,
    /// The ground behind everything: a colour ([`crate::template::Colour`]).
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub ground: Option<String>,
    /// Variables the surface keeps: a slider's value, a page shown.
    #[facet(default)]
    pub variables: Vec<Variable>,
    /// Drawn in order: a later element over an earlier one (panels first).
    pub elements: Vec<Element>,
}

/// The grid's size in cells.
#[derive(Facet, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Grid {
    pub columns: u16,
    pub rows: u16,
}

/// Where an element sits, in cells from the top left.
#[derive(Facet, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
}

/// A variable of the surface's own, read as `var.<name>`.
#[derive(Facet, Debug, Clone, PartialEq)]
pub struct Variable {
    pub name: String,
    /// Where it lives ([`Scope`]).
    #[facet(default)]
    pub scope: Scope,
    /// What it starts as: a number, `true`/`false`, or text.
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub initial: Option<String>,
}

/// Where a variable lives.
#[derive(Facet, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[facet(rename_all = "snake_case")]
#[repr(u8)]
pub enum Scope {
    /// This pane's own: another window, another phone, has its own.
    #[default]
    Local,
    /// The session's: every window and device on it sees one value.
    Shared,
}

/// One element.
#[derive(Facet, Debug, Clone, PartialEq)]
pub struct Element {
    /// Its name on the surface, unique: what an edit names.
    pub id: String,
    pub at: Place,
    pub kind: Kind,
    /// Shown only while this holds ([`crate::template::Condition`]).
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub visible: Option<String>,
    #[facet(default)]
    pub style: Style,
}

/// How an element is drawn: each colour a theme token (`accent`,
/// `surface.raised`), `#rrggbb`, or `${path}` reading a colour.
#[derive(Facet, Debug, Clone, PartialEq, Default)]
pub struct Style {
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub background: Option<String>,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub ink: Option<String>,
    /// A lit button, a fader's fill, a progress bar.
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub accent: Option<String>,
    /// Text size in points.
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub size: Option<f32>,
}

/// What an element is.
#[derive(Facet, Debug, Clone, PartialEq)]
#[facet(rename_all = "snake_case")]
#[repr(u8)]
pub enum Kind {
    /// Runs `press` when pressed and `release` when let go (each a line
    /// as `studio do` takes it); lit while `lit` holds.
    Button {
        label: String,
        #[facet(default, skip_serializing_if = Option::is_none)]
        press: Option<String>,
        #[facet(default, skip_serializing_if = Option::is_none)]
        release: Option<String>,
        #[facet(default, skip_serializing_if = Option::is_none)]
        lit: Option<String>,
    },
    /// Text, with `${…}` read live.
    Label { text: String },
    /// A fader: shows `value` (a path) between `min` and `max`; a move runs
    /// `moves` with `${value}` its new value, once for each record of
    /// `each` (a list path, its fields `${each.<field>}`) when given.
    Fader {
        label: String,
        value: String,
        #[facet(default)]
        min: f32,
        #[facet(default = 1.0)]
        max: f32,
        moves: String,
        #[facet(default, skip_serializing_if = Option::is_none)]
        each: Option<String>,
    },
    /// A level meter, `value` 0 to 1.
    Meter { label: String, value: String },
    /// A background, always behind.
    Panel,
    /// The song so far; a press goes there.
    SongProgress,
    /// The section so far.
    SectionProgress,
    /// The bar and beat.
    CurrentMeasure,
    /// A light per beat of the bar, the beat lit.
    Metronome,
    /// The time of day.
    Clock,
    /// The set's songs, the one playing marked; a press loads one.
    Setlist,
    /// The show's desk: a button per entry of each column (its looks,
    /// palettes and effects), lit while live; a press fires it by hand.
    Looks {
        /// Only these columns' families (`colour`, `look`, `fx`), when given.
        #[facet(default)]
        families: Vec<String>,
    },
    /// The rig's groups as they're lit now: a swatch of each one's colour
    /// at its level.
    Groups,
}

impl Kind {
    /// Its word in the file and the palette (`button`, `song_progress`).
    pub fn word(&self) -> &'static str {
        match self {
            Kind::Button { .. } => "button",
            Kind::Label { .. } => "label",
            Kind::Fader { .. } => "fader",
            Kind::Meter { .. } => "meter",
            Kind::Panel => "panel",
            Kind::SongProgress => "song_progress",
            Kind::SectionProgress => "section_progress",
            Kind::CurrentMeasure => "current_measure",
            Kind::Metronome => "metronome",
            Kind::Clock => "clock",
            Kind::Setlist => "setlist",
            Kind::Looks { .. } => "looks",
            Kind::Groups => "groups",
        }
    }
}

impl Surface {
    /// A surface from its styx text, checked ([`Surface::check`]).
    pub fn parse(styx: &str) -> Result<Surface, SurfaceError> {
        let surface: Surface = facet_styx::from_str(styx).map_err(|why| SurfaceError::Unreadable { why: why.to_string() })?;
        surface.check()?;
        Ok(surface)
    }

    /// Its styx text.
    pub fn to_styx(&self) -> Result<String, SurfaceError> {
        facet_styx::to_string(self).map_err(|why| SurfaceError::Unreadable { why: why.to_string() })
    }

    pub fn element(&self, id: &str) -> Option<&Element> {
        self.elements.iter().find(|element| element.id == id)
    }

    /// A surface's rules: a grid with cells, each element named once, of
    /// some size, inside the grid; each variable named once.
    pub fn check(&self) -> Result<(), SurfaceError> {
        if self.grid.columns == 0 || self.grid.rows == 0 {
            return Err(SurfaceError::NoGrid);
        }
        for (n, element) in self.elements.iter().enumerate() {
            if self.elements[..n].iter().any(|other| other.id == element.id) {
                return Err(SurfaceError::ElementTwice { id: element.id.clone() });
            }
            self.fits(&element.id, element.at)?;
        }
        for (n, variable) in self.variables.iter().enumerate() {
            if self.variables[..n].iter().any(|other| other.name == variable.name) {
                return Err(SurfaceError::VariableTwice {
                    name: variable.name.clone(),
                });
            }
        }
        Ok(())
    }

    /// Whether `at` is of some size and inside the grid.
    pub(crate) fn fits(&self, id: &str, at: Place) -> Result<(), SurfaceError> {
        let inside = u32::from(at.x) + u32::from(at.w) <= u32::from(self.grid.columns)
            && u32::from(at.y) + u32::from(at.h) <= u32::from(self.grid.rows);
        if at.w == 0 || at.h == 0 || !inside {
            return Err(SurfaceError::OffTheGrid { id: id.to_owned() });
        }
        Ok(())
    }
}
