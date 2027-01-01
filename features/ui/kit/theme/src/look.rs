//! The app's look: one typed value every view draws from.
//!
//! A [`Look`] is a pack's theme read into the areas the app draws: the
//! chrome (surfaces, ink, borders, controls), type, spacing and radii, the
//! track colour rules, and each area's own tokens (the track panel, the
//! arrangement and its ruler, items and waveforms, automation and comping
//! lanes, mixer strips and meters, the MIDI editor's keys, grid and notes,
//! the transport and the progress bar). Each field is the spec token named
//! beside it ([`crate::spec::TOKENS`]).
//!
//! Reading one ([`Look::read`]) never panics: a token of the wrong kind, a
//! number out of its range or one nothing sets (with no base to take it
//! from) is a [`TokenError`], all of them at once in [`LookError::Tokens`].
//! A token a pack leaves out falls back as the spec says, and past that to
//! the base look (the default, FTS's), so a pack written for spec 1 still
//! draws every area.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use frame::theme::runtime::{Theme, Value};

use crate::pack::{self, Pack};
use crate::pages::Pages;
use crate::spec::{self, Kind};
use crate::tokens::{Resolved, Tokens};

/// A colour, 8 bits a channel, straight (not premultiplied) alpha.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const TRANSPARENT: Color = Color::rgba(0, 0, 0, 0);

    #[must_use]
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color {
        Color { r, g, b, a }
    }

    #[must_use]
    pub const fn rgb(r: u8, g: u8, b: u8) -> Color {
        Color::rgba(r, g, b, 255)
    }

    /// `#rgb`, `#rrggbb` or `#rrggbbaa`.
    #[must_use]
    pub fn hex(text: &str) -> Option<Color> {
        let digits = text.strip_prefix('#')?;
        let byte = |at: usize| u8::from_str_radix(digits.get(at..at + 2)?, 16).ok();
        let nibble = |at: usize| u8::from_str_radix(digits.get(at..=at)?, 16).ok().map(|n| n * 17);
        match digits.len() {
            3 => Some(Color::rgb(nibble(0)?, nibble(1)?, nibble(2)?)),
            6 => Some(Color::rgb(byte(0)?, byte(2)?, byte(4)?)),
            8 => Some(Color::rgba(byte(0)?, byte(2)?, byte(4)?, byte(6)?)),
            _ => None,
        }
    }

    /// For a style: `#rrggbb` when opaque, else `rgba(…)`.
    #[must_use]
    pub fn css(self) -> String {
        if self.a == 255 {
            format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
        } else {
            format!("rgba({}, {}, {}, {:.3})", self.r, self.g, self.b, f32::from(self.a) / 255.0)
        }
    }

    /// `#rrggbbaa`, as a pack writes it.
    #[must_use]
    pub fn to_hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}{:02x}", self.r, self.g, self.b, self.a)
    }

    /// The same colour at `alpha` (0 to 1) opacity.
    #[must_use]
    pub fn alpha(self, alpha: f32) -> Color {
        Color {
            a: unit_byte(alpha),
            ..self
        }
    }

    /// Lighter toward white (`amount` > 0) or darker toward black (< 0),
    /// `amount` from -1 to 1.
    #[must_use]
    pub fn shade(self, amount: f32) -> Color {
        let toward = if amount >= 0.0 {
            Color::rgb(255, 255, 255)
        } else {
            Color::rgb(0, 0, 0)
        };
        Color {
            a: self.a,
            ..self.mix(toward, amount.abs())
        }
    }

    /// `t` of the way from this colour to `other` (0 to 1), alpha too.
    #[must_use]
    pub fn mix(self, other: Color, t: f32) -> Color {
        let t = t.clamp(0.0, 1.0);
        let lerp = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * t).round() as u8;
        Color::rgba(
            lerp(self.r, other.r),
            lerp(self.g, other.g),
            lerp(self.b, other.b),
            lerp(self.a, other.a),
        )
    }

    /// This colour laid over `ground` (its alpha against an opaque ground).
    #[must_use]
    pub fn over(self, ground: Color) -> Color {
        Color {
            a: 255,
            ..ground.mix(Color { a: 255, ..self }, f32::from(self.a) / 255.0)
        }
    }

    /// WCAG relative luminance, 0 (black) to 1 (white); alpha ignored.
    #[must_use]
    pub fn luminance(self) -> f32 {
        let linear = |c: u8| {
            let c = f32::from(c) / 255.0;
            if c <= 0.039_28 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(self.r) + 0.7152 * linear(self.g) + 0.0722 * linear(self.b)
    }

    /// WCAG contrast ratio against `other`, 1 to 21 (each laid over the
    /// other's opaque self first, so a translucent ink is measured as seen).
    #[must_use]
    pub fn contrast(self, other: Color) -> f32 {
        let (a, b) = (self.over(other).luminance(), other.luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// Whichever of `inks` reads best on it.
    #[must_use]
    pub fn ink_on(self, inks: [Color; 2]) -> Color {
        let [one, other] = inks;
        if self.contrast(one) >= self.contrast(other) { one } else { other }
    }

    /// How far apart two colours look: the distance in OKLab (0 the same,
    /// about 0.02 the least a person notices side by side, 1 black to white).
    #[must_use]
    pub fn distance(self, other: Color) -> f32 {
        let (l1, a1, b1) = self.oklab();
        let (l2, a2, b2) = other.oklab();
        ((l1 - l2).powi(2) + (a1 - a2).powi(2) + (b1 - b2).powi(2)).sqrt()
    }

    fn oklab(self) -> (f32, f32, f32) {
        let linear = |c: u8| {
            let c = f32::from(c) / 255.0;
            if c <= 0.040_45 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        let (r, g, b) = (linear(self.r), linear(self.g), linear(self.b));
        let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
        let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
        let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
        (
            0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
            1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
            0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
        )
    }
}

impl fmt::Display for Color {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

fn unit_byte(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// A token's value that isn't what the look needs.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum TokenError {
    /// Nothing sets it: not the pack, not a token it falls back to, and
    /// there is no base look.
    #[error("`{token}` is not set, and nothing it falls back to is")]
    Missing { token: &'static str },
    /// It is set to a value of another kind.
    #[error("`{token}` should be a {wants:?}, but is {found}")]
    WrongKind { token: &'static str, wants: Kind, found: String },
    /// A number outside what it may be.
    #[error("`{token}` is {value}, outside {min} to {max}")]
    OutOfRange {
        token: &'static str,
        value: f64,
        min: f64,
        max: f64,
    },
}

/// Why a look could not be read.
#[derive(Debug, thiserror::Error)]
pub enum LookError {
    /// The pack could not be read or its theme compiled.
    #[error(transparent)]
    Pack(#[from] pack::Error),
    /// No pack by that name: not the built-in one, nor a folder where
    /// added packs are kept.
    #[error("there's no theme pack `{pack}` ({looked})")]
    NoPack { pack: String, looked: String },
    /// The theme compiled, but some tokens are not what the look needs.
    #[error("{}", .0.iter().map(ToString::to_string).collect::<Vec<_>>().join("; "))]
    Tokens(Vec<TokenError>),
}

impl LookError {
    /// The tokens at fault, for a message that names them.
    #[must_use]
    pub fn tokens(&self) -> Vec<&'static str> {
        match self {
            LookError::Pack(_) | LookError::NoPack { .. } => Vec::new(),
            LookError::Tokens(errors) => errors
                .iter()
                .map(|e| match e {
                    TokenError::Missing { token } | TokenError::WrongKind { token, .. } | TokenError::OutOfRange { token, .. } => *token,
                })
                .collect(),
        }
    }
}

/// Reads tokens from a compiled theme, keeping every problem.
struct Reader<'a> {
    tokens: Tokens<'a>,
    errors: Vec<TokenError>,
}

impl Reader<'_> {
    fn value(&self, token: &'static str) -> Option<Value> {
        match self.tokens.resolve(token) {
            Resolved::Pack(value) | Resolved::Default(value) => Some(value),
            Resolved::Host => None,
        }
    }

    fn color(&mut self, token: &'static str, base: Option<Color>) -> Color {
        match self.value(token) {
            Some(value) => match value.color() {
                Some(c) => Color::rgba(unit_byte(c.r), unit_byte(c.g), unit_byte(c.b), unit_byte(c.a)),
                None => {
                    self.errors.push(TokenError::WrongKind {
                        token,
                        wants: Kind::Color,
                        found: describe(&value),
                    });
                    base.unwrap_or(Color::TRANSPARENT)
                }
            },
            None => base.unwrap_or_else(|| {
                self.errors.push(TokenError::Missing { token });
                Color::TRANSPARENT
            }),
        }
    }

    fn number(&mut self, token: &'static str, (min, max): (f64, f64), base: Option<f32>) -> f32 {
        match self.value(token) {
            Some(value) => match value.num() {
                Some(n) if (min..=max).contains(&n) => n as f32,
                Some(value) => {
                    self.errors.push(TokenError::OutOfRange { token, value, min, max });
                    base.unwrap_or(min as f32)
                }
                None => {
                    self.errors.push(TokenError::WrongKind {
                        token,
                        wants: Kind::Number,
                        found: describe(&value),
                    });
                    base.unwrap_or(min as f32)
                }
            },
            None => base.unwrap_or_else(|| {
                self.errors.push(TokenError::Missing { token });
                min as f32
            }),
        }
    }

    fn flag(&mut self, token: &'static str, base: Option<bool>) -> bool {
        match self.value(token) {
            Some(value) => value.truthy().unwrap_or_else(|| {
                self.errors.push(TokenError::WrongKind {
                    token,
                    wants: Kind::Flag,
                    found: describe(&value),
                });
                base.unwrap_or(false)
            }),
            None => base.unwrap_or_else(|| {
                self.errors.push(TokenError::Missing { token });
                false
            }),
        }
    }

    fn font(&mut self, token: &'static str, base: Option<&str>) -> String {
        match self.value(token) {
            Some(value) => match value.as_text() {
                Some(text) if !text.trim().is_empty() => text.to_string(),
                _ => {
                    self.errors.push(TokenError::WrongKind {
                        token,
                        wants: Kind::Font,
                        found: describe(&value),
                    });
                    base.unwrap_or_default().to_owned()
                }
            },
            None => base.map(str::to_owned).unwrap_or_else(|| {
                self.errors.push(TokenError::Missing { token });
                String::new()
            }),
        }
    }
}

fn describe(value: &Value) -> String {
    if let Some(n) = value.num() {
        return format!("the number {n}");
    }
    if let Some(text) = value.as_text() {
        return format!("the text {text:?}");
    }
    format!("{value:?}")
}

/// One area of colours: a struct with a field per token, read and listed
/// from the one table.
macro_rules! colors {
    ($(#[$meta:meta])* $name:ident { $($(#[$field_meta:meta])* $field:ident = $token:literal,)* }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq)]
        pub struct $name {
            $($(#[$field_meta])* #[doc = concat!("`", $token, "`")] pub $field: Color,)*
        }

        impl $name {
            /// The spec tokens this area reads, in field order.
            pub const TOKENS: &[&'static str] = &[$($token),*];

            fn read(reader: &mut Reader<'_>, base: Option<&Self>) -> Self {
                Self { $($field: reader.color($token, base.map(|b| b.$field)),)* }
            }

            fn list(&self, out: &mut Vec<(&'static str, Color)>) {
                $(out.push(($token, self.$field));)*
            }
        }
    };
}

/// A numbered run of colour tokens (`editor.pitch_0`…): `N` of them.
fn run<const N: usize>(reader: &mut Reader<'_>, names: &[&'static str; N], base: Option<&[Color; N]>) -> [Color; N] {
    std::array::from_fn(|i| reader.color(names[i], base.map(|b| b[i])))
}

colors! {
    /// Surfaces, ink, borders and controls: what every panel shares.
    Chrome {
        surface = "surface",
        surface_raised = "surface.raised",
        surface_sunken = "surface.sunken",
        surface_deep = "surface.deep",
        surface_bar = "surface.bar",
        border = "border",
        border_strong = "border.strong",
        text = "text",
        text_dim = "text.dim",
        text_faint = "text.faint",
        text_bright = "text.bright",
        accent = "accent",
        selected = "selected",
        hardware = "hardware",
        hardware_edge = "hardware.edge",
        hardware_mark = "hardware.mark",
        control = "control",
        control_active = "control.active",
        field = "field",
        plate = "plate",
        sheen = "sheen",
    }
}

colors! {
    /// A track's buttons, lit, wherever they are drawn.
    States {
        mute = "mute",
        solo = "solo",
        rec = "rec",
        pan = "pan",
        monitor = "monitor.tape",
        route_out = "route.out",
        route_send = "route.send",
        route_receive = "route.recv",
    }
}

colors! {
    /// The track control panel beside the arrangement.
    Tcp {
        ground = "tcp.tint",
        column = "tcp.column",
        ink = "tcp.ink",
        index = "tcp.index",
        rule = "tcp.rule",
        selected = "tcp.selected",
        rail = "rail.ground",
        rail_rule = "rail.rule",
        rail_button = "rail.button",
    }
}

colors! {
    /// The arrangement: its rows, grid and cursors.
    Arrange {
        ground = "arrange.ground",
        row = "arrange.row",
        row_alt = "arrange.row_alt",
        divider = "arrange.divider",
        grid_bar = "grid.bar",
        grid_beat = "grid.beat",
        grid_sub = "grid.sub",
        playhead = "playhead",
        edit_cursor = "cursor.edit",
        selection = "arrange.selection",
        razor = "arrange.razor",
    }
}

colors! {
    /// The ruler over the arrangement.
    Ruler {
        ground = "ruler.ground",
        ink = "ruler.ink",
        ink_dim = "ruler.ink_dim",
        rule = "ruler.rule",
        marker = "ruler.marker",
        region = "ruler.region",
    }
}

colors! {
    /// Items and their waveforms.
    Items {
        edge = "clip.edge",
        peaks = "item.peaks",
        label = "item.label",
        selected = "item.selected",
        muted = "item.muted",
        fade = "item.fade",
        // A MIDI item engraved (#1139): the music where its track has no
        // colour, the staff lines, the ground behind them, a playing note's light.
        score_ink = "score.ink",
        score_staff = "score.staff",
        score_paper = "score.paper",
        score_playing = "score.playing",
    }
}

colors! {
    /// Automation lanes and comping lanes.
    Lanes {
        ground = "lane.ground",
        volume = "lane.volume",
        pan = "lane.pan",
        other = "lane.other",
        point = "lane.point",
        comp_ground = "comp.ground",
        comp_take = "comp.take",
        comp_active = "comp.active",
        comp_swipe = "comp.swipe",
    }
}

colors! {
    /// The mixer's strips and its FX rack.
    Mixer {
        strip = "mixer.strip",
        strip_selected = "mixer.strip_selected",
        ink = "mixer.ink",
        fader_track = "mixer.fader_track",
        fader_cap = "mixer.fader_cap",
        master = "mixer.master",
        rack_well = "rack.well",
    }
}

colors! {
    /// Meters, quiet to over, and what they sit in.
    Meters {
        safe = "meter.safe",
        warn = "meter.warn",
        danger = "meter.danger",
        well = "meter.well",
        peak = "meter.peak",
    }
}

colors! {
    /// The MIDI editor's surfaces: keys, rows, grid and what's drawn over them.
    Midi {
        ground = "editor.bg",
        row_white = "editor.row_a",
        row_black = "editor.row_b",
        grid_beat = "editor.grid_beat",
        grid_sub = "editor.grid_sub",
        octave_line = "editor.octave_line",
        gutter = "editor.gutter_bg",
        key_white = "editor.key_white",
        key_black = "editor.key_black",
        key_label = "editor.key_label",
        panel = "editor.panel",
        bar = "editor.surface_bar",
        text = "editor.text",
        selected = "editor.selected",
        playhead = "editor.playhead",
        razor = "editor.razor",
        zone = "editor.zone",
        microtonal = "editor.microtonal",
        reference = "editor.reference",
        handle = "editor.handle",
        peaks = "editor.peaks",
    }
}

colors! {
    /// An envelope's automation mode, lit.
    Automation {
        read = "automation.read",
        write = "automation.write",
        touch = "automation.touch",
        latch = "automation.latch",
        preview = "automation.preview",
        trim = "automation.trim",
        off = "automation.off",
    }
}

colors! {
    /// The transport bar.
    Transport {
        ground = "transport.ground",
        button = "transport.button",
        button_on = "transport.button_on",
        ink = "transport.ink",
        time = "transport.time",
        play = "transport.play",
        record = "transport.record",
    }
}

colors! {
    /// The song's progress bar.
    Progress {
        ground = "progress.ground",
        section = "progress.section",
        played = "progress.played",
        marker = "progress.marker",
        ink = "progress.ink",
    }
}

/// The twelve pitch classes, C first.
pub const PITCH: [&str; 12] = [
    "editor.pitch_0",
    "editor.pitch_1",
    "editor.pitch_2",
    "editor.pitch_3",
    "editor.pitch_4",
    "editor.pitch_5",
    "editor.pitch_6",
    "editor.pitch_7",
    "editor.pitch_8",
    "editor.pitch_9",
    "editor.pitch_10",
    "editor.pitch_11",
];
/// The kit's pieces: kick, snare, tom, hi-hat, ride, cymbal, other.
pub const DRUMS: [&str; 7] = [
    "editor.drum_kick",
    "editor.drum_snare",
    "editor.drum_tom",
    "editor.drum_hat",
    "editor.drum_ride",
    "editor.drum_cymbal",
    "editor.drum_other",
];
/// A folder item's drums, each drawn in its own colour over the rest: the
/// kick, the snare, the toms (anything else is the item's own ink).
pub const KIT: [&str; 3] = ["arrange.kick", "arrange.snare", "arrange.toms"];
/// Behind each piece's rows: kick, snare, tom, hi-hat, cymbal, ride, other.
pub const FAMILIES: [&str; 7] = [
    "editor.family_kick",
    "editor.family_snare",
    "editor.family_tom",
    "editor.family_hat",
    "editor.family_cymbal",
    "editor.family_ride",
    "editor.family_other",
];
/// Pinned controller lanes, in the order they're pinned.
pub const CC: [&str; 8] = [
    "editor.cc_0",
    "editor.cc_1",
    "editor.cc_2",
    "editor.cc_3",
    "editor.cc_4",
    "editor.cc_5",
    "editor.cc_6",
    "editor.cc_7",
];
/// A fretted part's strings, low to high.
pub const STRINGS: [&str; 8] = [
    "editor.string_0",
    "editor.string_1",
    "editor.string_2",
    "editor.string_3",
    "editor.string_4",
    "editor.string_5",
    "editor.string_6",
    "editor.string_7",
];
/// Spectral bands, low to high.
pub const BANDS: [&str; 4] = ["editor.band_0", "editor.band_1", "editor.band_2", "editor.band_3"];
/// The clip palette a track's colour snaps to.
pub const PALETTE: [&str; 16] = [
    "clip.0", "clip.1", "clip.2", "clip.3", "clip.4", "clip.5", "clip.6", "clip.7", "clip.8", "clip.9", "clip.10", "clip.11", "clip.12",
    "clip.13", "clip.14", "clip.15",
];

/// The MIDI editor's runs of hues.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hues {
    pub pitch: [Color; 12],
    pub drums: [Color; 7],
    /// A folder item's drums ([`KIT`]).
    pub kit: [Color; 3],
    pub families: [Color; 7],
    pub cc: [Color; 8],
    pub strings: [Color; 8],
    pub bands: [Color; 4],
}

/// How tracks are coloured.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tracks {
    /// `clip.0`…`clip.15`: a track's own colour snaps to the nearest.
    pub palette: [Color; 16],
    /// `track.none`: a track with no colour of its own.
    pub none: Color,
    /// `tint.strength`: how far a track's colour tints its panel, 0 to 1.
    pub tint: f32,
    /// `track.dim`: how much an unselected track's surfaces dim, 0 to 1.
    pub dim: f32,
    /// `clip.alpha`: how opaque an item's body is, 0 to 1.
    pub item_alpha: f32,
    /// `track.snap`: a track's own colour is drawn as the nearest palette
    /// entry (a pack with a fixed clip palette), else as it is.
    pub snap: bool,
}

impl Tracks {
    /// The palette entry nearest `color`.
    #[must_use]
    pub fn nearest(&self, color: Color) -> Color {
        self.palette
            .iter()
            .copied()
            .min_by(|a, b| a.distance(color).total_cmp(&b.distance(color)))
            .unwrap_or(color)
    }
}

/// Type: the families and the sizes, px.
#[derive(Clone, Debug, PartialEq)]
pub struct Type {
    /// `font.ui`
    pub ui: String,
    /// `font.mono`
    pub mono: String,
    /// `size.small`
    pub small: f32,
    /// `size.label`
    pub label: f32,
    /// `size.body`
    pub body: f32,
    /// `size.title`
    pub title: f32,
}

/// Spacing, px.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spacing {
    /// `space.unit`
    pub unit: f32,
    /// `space.gap`
    pub gap: f32,
    /// `space.pad`
    pub pad: f32,
}

/// Corner radii, px.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Radii {
    /// `radius.control`
    pub control: f32,
    /// `radius.panel`
    pub panel: f32,
    /// `radius.item`
    pub item: f32,
}

/// Light or dark: what a theme's ground is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Brightness {
    Dark,
    Light,
}

/// The whole app's look.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    /// The theme's name in its pack (`console`, `ableton-light`).
    pub name: String,
    /// What a person reads in a list.
    pub title: String,
    /// The pack it came from.
    pub pack: String,
    pub brightness: Brightness,
    pub chrome: Chrome,
    pub states: States,
    pub type_: Type,
    pub spacing: Spacing,
    pub radii: Radii,
    pub tracks: Tracks,
    pub tcp: Tcp,
    pub arrange: Arrange,
    pub ruler: Ruler,
    pub items: Items,
    pub lanes: Lanes,
    pub mixer: Mixer,
    pub meters: Meters,
    pub midi: Midi,
    pub hues: Hues,
    pub transport: Transport,
    pub progress: Progress,
    pub automation: Automation,
    /// The pack's `vectors/` folder, when it has one: drawn art a view may
    /// use in place of its own (a knob, a fader cap).
    pub vectors: Option<PathBuf>,
    /// The pack's pages over FTS's: what the views draw every row, item,
    /// band and control from ([`crate::pages`]).
    pub pages: Pages,
    /// The pack's folder and the files its theme is made of, when it was
    /// read from disk (a built-in pack's are in the app): what live reload
    /// watches ([`crate::Watch`]) and reads again.
    pub source: Option<(PathBuf, Vec<PathBuf>)>,
    /// Every colour by its token, for what names a token (the MIDI
    /// editor's view model says which hue, by token).
    by_token: BTreeMap<&'static str, Color>,
}

/// The ranges numbers may take.
const PX: (f64, f64) = (0.0, 256.0);
const UNIT: (f64, f64) = (0.0, 1.0);

impl Look {
    /// `theme` read as a look. A token nothing in the pack reaches is
    /// `base`'s; with no base, it is a [`TokenError::Missing`].
    ///
    /// # Errors
    /// Every token that is missing, of the wrong kind or out of range.
    pub fn read(theme: &Theme, base: Option<&Look>) -> Result<Look, LookError> {
        let mut r = Reader {
            tokens: Tokens::new(Some(theme)),
            errors: Vec::new(),
        };
        let chrome = Chrome::read(&mut r, base.map(|b| &b.chrome));
        let states = States::read(&mut r, base.map(|b| &b.states));
        let type_ = Type {
            ui: r.font("font.ui", base.map(|b| b.type_.ui.as_str())),
            mono: r.font("font.mono", base.map(|b| b.type_.mono.as_str())),
            small: r.number("size.small", PX, base.map(|b| b.type_.small)),
            label: r.number("size.label", PX, base.map(|b| b.type_.label)),
            body: r.number("size.body", PX, base.map(|b| b.type_.body)),
            title: r.number("size.title", PX, base.map(|b| b.type_.title)),
        };
        let spacing = Spacing {
            unit: r.number("space.unit", PX, base.map(|b| b.spacing.unit)),
            gap: r.number("space.gap", PX, base.map(|b| b.spacing.gap)),
            pad: r.number("space.pad", PX, base.map(|b| b.spacing.pad)),
        };
        let radii = Radii {
            control: r.number("radius.control", PX, base.map(|b| b.radii.control)),
            panel: r.number("radius.panel", PX, base.map(|b| b.radii.panel)),
            item: r.number("radius.item", PX, base.map(|b| b.radii.item)),
        };
        let tracks = Tracks {
            palette: run(&mut r, &PALETTE, base.map(|b| &b.tracks.palette)),
            none: r.color("track.none", base.map(|b| b.tracks.none)),
            tint: r.number("tint.strength", UNIT, base.map(|b| b.tracks.tint)),
            dim: r.number("track.dim", UNIT, base.map(|b| b.tracks.dim)),
            item_alpha: r.number("clip.alpha", UNIT, base.map(|b| b.tracks.item_alpha)),
            snap: r.flag("track.snap", base.map(|b| b.tracks.snap)),
        };
        let hues = Hues {
            pitch: run(&mut r, &PITCH, base.map(|b| &b.hues.pitch)),
            drums: run(&mut r, &DRUMS, base.map(|b| &b.hues.drums)),
            kit: run(&mut r, &KIT, base.map(|b| &b.hues.kit)),
            families: run(&mut r, &FAMILIES, base.map(|b| &b.hues.families)),
            cc: run(&mut r, &CC, base.map(|b| &b.hues.cc)),
            strings: run(&mut r, &STRINGS, base.map(|b| &b.hues.strings)),
            bands: run(&mut r, &BANDS, base.map(|b| &b.hues.bands)),
        };
        let mut look = Look {
            name: String::new(),
            title: String::new(),
            pack: String::new(),
            brightness: Brightness::Dark,
            chrome,
            states,
            type_,
            spacing,
            radii,
            tracks,
            tcp: Tcp::read(&mut r, base.map(|b| &b.tcp)),
            arrange: Arrange::read(&mut r, base.map(|b| &b.arrange)),
            ruler: Ruler::read(&mut r, base.map(|b| &b.ruler)),
            items: Items::read(&mut r, base.map(|b| &b.items)),
            lanes: Lanes::read(&mut r, base.map(|b| &b.lanes)),
            mixer: Mixer::read(&mut r, base.map(|b| &b.mixer)),
            meters: Meters::read(&mut r, base.map(|b| &b.meters)),
            midi: Midi::read(&mut r, base.map(|b| &b.midi)),
            hues,
            transport: Transport::read(&mut r, base.map(|b| &b.transport)),
            progress: Progress::read(&mut r, base.map(|b| &b.progress)),
            automation: Automation::read(&mut r, base.map(|b| &b.automation)),
            vectors: None,
            pages: Pages::fts(),
            source: None,
            by_token: BTreeMap::new(),
        };
        if !r.errors.is_empty() {
            return Err(LookError::Tokens(r.errors));
        }
        look.brightness = if look.chrome.surface.luminance() > 0.18 {
            Brightness::Light
        } else {
            Brightness::Dark
        };
        look.by_token = look.colors().into_iter().collect();
        Ok(look)
    }

    /// Theme `theme` (else the pack's first) of the pack in `folder`.
    ///
    /// # Errors
    /// The pack can't be read, its theme doesn't compile, or [`Look::read`]
    /// refuses it.
    pub fn open(folder: &Path, theme: Option<&str>, base: Option<&Look>) -> Result<Look, LookError> {
        let pack = Pack::open(folder)?;
        let def = pack.theme(theme)?;
        // A pack is only what it changes: its pages may place FTS's
        // components, so it may not compile alone. Its tokens are then read
        // from it layered over FTS (a token it leaves out is still `base`'s).
        let pages = pages_of(&pack::files(&def.layers), def.mode.as_deref())?;
        let mut look = match def.compile() {
            Ok(compiled) => Look::read(&compiled, base)?,
            Err(alone) => Look::read(pages.theme_of("tcp.row").ok_or(LookError::Pack(alone))?, base)?,
        };
        look.pages = pages;
        look.source = Some((folder.to_owned(), def.layers.clone()));
        look.name.clone_from(&def.name);
        look.title.clone_from(&def.title);
        look.pack.clone_from(&pack.name);
        let vectors = folder.join("vectors");
        look.vectors = vectors.is_dir().then_some(vectors);
        Ok(look)
    }

    /// Theme `theme` of a pack given as its files' text (a pack built into
    /// the app): `manifest` is its `pack.styx`, `files` each layer file by
    /// its path in the pack.
    ///
    /// # Errors
    /// As [`Look::open`].
    pub fn from_sources(manifest: &str, files: &[(&str, &str)], theme: Option<&str>, base: Option<&Look>) -> Result<Look, LookError> {
        let (pack, def) = pack::from_sources(manifest, files, theme)?;
        let mut look = Look::read(&def.1, base)?;
        // FTS's own pages are the base every look already has.
        if manifest != fts_theme::MANIFEST {
            look.pages = Pages::compile(&pack::chosen(&def.0, files), def.0.mode.as_deref())
                .map_err(|why| LookError::Pack(pack::Error::Compile(why)))?;
        }
        look.name = def.0.name;
        look.title = def.0.title;
        look.pack = pack;
        Ok(look)
    }

    /// The default look: FastTrackStudio's `console`, read from its pack
    /// built into the app (`fts-theme`), once.
    #[must_use]
    pub fn fts() -> Arc<Look> {
        // layout:allow(static) the default look, read once from the built-in pack: reading it compiles its Frame documents, and every view without a provider asks for it
        static FTS: OnceLock<Arc<Look>> = OnceLock::new();
        FTS.get_or_init(|| {
            // The pack is data compiled into the app, and its test reads it
            // with no base: every token set, every check passed.
            Arc::new(
                Look::from_sources(fts_theme::MANIFEST, fts_theme::FILES, Some(fts_theme::THEME), None)
                    .unwrap_or_else(|why| panic!("the built-in FTS pack reads (its test holds it): {why}")),
            )
        })
        .clone()
    }

    /// This look read again from its pack's files, as they are now: what a
    /// window shows after a file it's drawn from changed. `None` for a look
    /// built into the app.
    ///
    /// # Errors
    /// As [`Look::open`]: the window keeps the look it has.
    pub fn reopen(&self) -> Option<Result<Look, LookError>> {
        let (folder, _) = self.source.as_ref()?;
        Some(Look::open(folder, Some(&self.name), Some(&Look::fts())))
    }

    /// FTS read from its folder rather than from the app, once: in a
    /// development build when the source tree is there (`fts_theme::FOLDER`),
    /// or wherever `STUDIO_FTS` says (`built-in`: never). A look read from
    /// files is one a window watches, so editing FTS's files redraws it with
    /// no rebuild. `None`: the built-in pack ([`Look::fts`]).
    #[must_use]
    pub fn fts_here() -> Option<Arc<Look>> {
        // layout:allow(static) FTS read from its folder once: a window that opens on it watches its files from then on
        static HERE: OnceLock<Option<Arc<Look>>> = OnceLock::new();
        HERE.get_or_init(|| {
            let folder = match std::env::var_os("STUDIO_FTS") {
                Some(said) if said == "built-in" => return None,
                Some(said) => PathBuf::from(said),
                None if cfg!(debug_assertions) => PathBuf::from(fts_theme::FOLDER),
                None => return None,
            };
            if !folder.join(pack::MANIFEST).is_file() {
                return None;
            }
            // A folder that doesn't read: the built-in pack, as if it weren't there.
            Look::open(&folder, Some(fts_theme::THEME), None).ok().map(Arc::new)
        })
        .clone()
    }

    /// The look a window asks for by pack and theme: the built-in pack
    /// (`fts`), else the pack in `themes` (the folder people add packs to)
    /// named `pack` or `studio-<pack>-theme`, read over the default.
    ///
    /// # Errors
    /// No such pack, or it can't be read ([`Look::open`]).
    pub fn find(themes: Option<&Path>, pack: &str, theme: Option<&str>) -> Result<Arc<Look>, LookError> {
        let fts = Look::fts();
        if pack == fts_theme::NAME {
            let fts = Look::fts_here().unwrap_or(fts);
            return match theme {
                None => Ok(fts),
                Some(name) if name == fts_theme::THEME => Ok(fts),
                Some(name) => Err(LookError::Pack(pack::Error::NoTheme(name.to_owned(), fts_theme::THEME.to_owned()))),
            };
        }
        let Some(themes) = themes else {
            return Err(LookError::NoPack {
                pack: pack.to_owned(),
                looked: "no themes folder is configured".into(),
            });
        };
        let folder = [themes.join(pack), themes.join(format!("studio-{pack}-theme"))]
            .into_iter()
            .find(|folder| folder.is_dir());
        let Some(folder) = folder else {
            return Err(LookError::NoPack {
                pack: pack.to_owned(),
                looked: format!("not in {}", themes.display()),
            });
        };
        Look::open(&folder, theme, Some(&fts)).map(Arc::new)
    }

    /// Every colour with its token, area by area.
    #[must_use]
    pub fn colors(&self) -> Vec<(&'static str, Color)> {
        let mut out = Vec::with_capacity(256);
        self.chrome.list(&mut out);
        self.states.list(&mut out);
        self.tcp.list(&mut out);
        self.arrange.list(&mut out);
        self.ruler.list(&mut out);
        self.items.list(&mut out);
        self.lanes.list(&mut out);
        self.mixer.list(&mut out);
        self.meters.list(&mut out);
        self.midi.list(&mut out);
        self.transport.list(&mut out);
        self.progress.list(&mut out);
        self.automation.list(&mut out);
        out.push(("track.none", self.tracks.none));
        for (names, colors) in [
            (&PALETTE[..], &self.tracks.palette[..]),
            (&PITCH[..], &self.hues.pitch[..]),
            (&DRUMS[..], &self.hues.drums[..]),
            (&KIT[..], &self.hues.kit[..]),
            (&FAMILIES[..], &self.hues.families[..]),
            (&CC[..], &self.hues.cc[..]),
            (&STRINGS[..], &self.hues.strings[..]),
            (&BANDS[..], &self.hues.bands[..]),
        ] {
            out.extend(names.iter().copied().zip(colors.iter().copied()));
        }
        out
    }

    /// The colour of the token named `token`, if the look has one by it.
    #[must_use]
    pub fn color(&self, token: &str) -> Option<Color> {
        self.by_token.get(token).copied()
    }

    /// Every spec token a look reads, colours and numbers and fonts.
    #[must_use]
    pub fn tokens() -> Vec<&'static str> {
        let mut names: Vec<&'static str> = [
            Chrome::TOKENS,
            States::TOKENS,
            Tcp::TOKENS,
            Arrange::TOKENS,
            Ruler::TOKENS,
            Items::TOKENS,
            Lanes::TOKENS,
            Mixer::TOKENS,
            Meters::TOKENS,
            Midi::TOKENS,
            Transport::TOKENS,
            Progress::TOKENS,
            Automation::TOKENS,
            &PALETTE,
            &PITCH,
            &DRUMS,
            &KIT,
            &FAMILIES,
            &CC,
            &STRINGS,
            &BANDS,
        ]
        .concat();
        names.extend([
            "track.none",
            "tint.strength",
            "track.dim",
            "clip.alpha",
            "track.snap",
            "font.ui",
            "font.mono",
            "size.small",
            "size.label",
            "size.body",
            "size.title",
            "space.unit",
            "space.gap",
            "space.pad",
            "radius.control",
            "radius.panel",
            "radius.item",
        ]);
        names
    }

    /// A track's colour as this look draws it: its own (snapped to the
    /// palette when the look says so), or [`Tracks::none`] for a track
    /// with none.
    #[must_use]
    pub fn track(&self, own: Option<Color>) -> Color {
        match own {
            None => self.tracks.none,
            Some(c) if self.tracks.snap => self.tracks.nearest(c),
            Some(c) => c,
        }
    }
}

/// The pages of a pack's `files` (on disk) over FTS's, in `mode`.
fn pages_of(files: &[PathBuf], mode: Option<&str>) -> Result<Pages, LookError> {
    let mut sources = Vec::with_capacity(files.len());
    for path in files {
        let text = std::fs::read_to_string(path).map_err(|e| LookError::Pack(pack::Error::Io(path.clone(), e)))?;
        sources.push((path.display().to_string(), text));
    }
    let sources: Vec<(&str, &str)> = sources.iter().map(|(label, text)| (label.as_str(), text.as_str())).collect();
    Pages::compile(&sources, mode).map_err(|why| LookError::Pack(pack::Error::Compile(why)))
}

/// Whether a token name is one the spec has (for a test that the look and
/// the spec agree).
#[must_use]
pub fn in_spec(token: &str) -> bool {
    spec::token(token).is_some()
}

#[cfg(test)]
mod tests;
