//! The spec: every token, part and field a theme pack can implement.
//!
//! - A **token** is a named value a pack sets in its `<Variables>` (a
//!   colour, a size, a font, a switch). The views read them natively, and
//!   a pack's own pages read them as `$name`.
//! - A **part** is something a pack draws: a **page** a view asks for by
//!   name (`mcp.strip`, `tcp.row`, `editor.keys`, …) or a shared
//!   **component** the pages place (`mute`, `solo`, `volume`, …), so a mute
//!   looks the same on a strip as in the track panel.
//! - A **field** is a value a view hands a page while it draws
//!   (`track.name`, `button.on`, `meter.left`, …), bound as `bind:…`.
//!
//! - A **hit area** is a node named `@name` in a page: where a gesture
//!   lands or a script points (`@mute`, `@fade-in`). Each page lists the
//!   ones the view listens on ([`Part::targets`]); the view puts its
//!   `data-` names on them (`data-control="mute"`, `data-fade="in"`).
//! - A **slot** is a node named `%name` in a page: a place the view fills
//!   with what only the engine has (an audio item's `%peaks`, a MIDI
//!   item's `%notes`, a lighting item's `%swatches`, a row's `%meter`).
//!   The page decides where it is and how big, and how it's drawn through
//!   the slot's arguments (Frame's `arg:` on a `%` node, evaluated per
//!   instance and never painted): `arg:ink` is the colour the view draws
//!   the content in (`theme::pages`); a slot with no ink is drawn in the
//!   page's default ink. The data is never the page's.
//!
//! Every page of the spec is drawn from a pack: a pack that lacks one
//! draws FastTrackStudio's (`fts-theme`, the base layer), never code.
//!
//! The spec is versioned ([`VERSION`]): a pack says which version it was
//! written against, and a newer spec only ever adds names.

use frame::theme::runtime::Schema;

/// The spec's version. Bumped when a name is added; names are never taken
/// away or renamed within a major version. Version 2 added the app's
/// areas the views draw natively (type, spacing and radii, the track
/// panel's ink, items, automation and comping lanes, the mixer strip,
/// the transport and progress bar, the MIDI editor's controller, string
/// and band colours): a version 1 pack still loads, each name it lacks
/// falling back as below. Spec 2 also gave the arrangement a page for
/// everything it draws (rows, lanes, items by kind, the ruler and its
/// bands, envelopes, selections, cursors, the tool bar), each listing its
/// fields, hit areas and slots.
pub const VERSION: u32 = 2;

/// A pack's private tokens start with this, and are never reported as
/// unknown: `local.cap.shadow`, `local.groove`.
pub const LOCAL: &str = "local.";

/// What kind of value a token holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Color,
    /// A length in px, a ratio or a count.
    Number,
    /// A font family's name.
    Font,
    /// A switch.
    Flag,
}

/// What a token is when a pack does not set it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fallback {
    /// Whatever another token is (which may fall back in turn).
    Token(&'static str),
    /// A value of its own, in Frame's syntax (`#rrggbbaa`, `3`, `true`).
    Value(&'static str),
    /// The view's own built-in look.
    Host,
}

/// One token of the spec.
#[derive(Clone, Copy, Debug)]
pub struct Token {
    pub name: &'static str,
    pub kind: Kind,
    pub fallback: Fallback,
    pub doc: &'static str,
}

/// Whether a part is a page a view draws or a component pages place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartKind {
    Page,
    Component,
}

/// One part of the spec.
#[derive(Clone, Copy, Debug)]
pub struct Part {
    pub name: &'static str,
    pub kind: PartKind,
    /// Pages named `<name>.<anything>` are this part too, a more
    /// particular version of it (`fx.macro.tone.kick`).
    pub family: bool,
    pub doc: &'static str,
    /// The fields the view hands this page, every one listed.
    pub fields: &'static [&'static str],
    /// The hit areas (`@name`) the view listens on or a script points at.
    /// A page that leaves one out loses that gesture.
    pub targets: &'static [&'static str],
    /// The slots (`%name`) the view fills with what only the engine has.
    pub slots: &'static [&'static str],
}

/// When a view hands a field to a page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// When the page is recorded.
    Static,
    /// When the page is laid out.
    Layout,
    /// Every frame.
    Live,
}

/// One field of the spec.
#[derive(Clone, Copy, Debug)]
pub struct Field {
    pub name: &'static str,
    pub class: Class,
}

const fn color(name: &'static str, fallback: Fallback, doc: &'static str) -> Token {
    Token {
        name,
        kind: Kind::Color,
        fallback,
        doc,
    }
}

const fn number(name: &'static str, fallback: Fallback, doc: &'static str) -> Token {
    Token {
        name,
        kind: Kind::Number,
        fallback,
        doc,
    }
}

const fn flag(name: &'static str, fallback: Fallback, doc: &'static str) -> Token {
    Token {
        name,
        kind: Kind::Flag,
        fallback,
        doc,
    }
}

const fn font(name: &'static str, fallback: Fallback, doc: &'static str) -> Token {
    Token {
        name,
        kind: Kind::Font,
        fallback,
        doc,
    }
}

use Fallback::{Host, Token as To, Value as Is};

/// Every token, by group.
pub const TOKENS: &[Token] = &[
    // ── ink ───────────────────────────────────────────────────────────
    color("text", Host, "text on a surface"),
    color("text.dim", Host, "secondary text"),
    color("text.faint", Host, "tertiary text; a track with no colour"),
    color("text.bright", Host, "text that must stand out"),
    color("accent", Host, "selection, focus and the output route"),
    color("selected", Host, "a selected item's ring"),
    // ── surfaces ──────────────────────────────────────────────────────
    color("surface", Host, "the window's ground"),
    color("surface.raised", Host, "a panel over the ground"),
    color("surface.sunken", Host, "a well cut into a panel"),
    color("border", Host, "a panel's edge"),
    color("hardware", Host, "a control's face"),
    color("hardware.edge", Host, "a control's edge"),
    color("hardware.mark", Host, "the ink printed on a control"),
    color("plate", Is("#00000059"), "the plate a control sits on"),
    color("sheen", Is("#ffffff12"), "a control's highlight"),
    color("field", Host, "a text field's ground"),
    color("combo", Host, "a drop-down's ground"),
    // ── states ────────────────────────────────────────────────────────
    color("mute", Host, "mute, lit"),
    color("solo", Host, "solo, lit"),
    color("rec", Host, "record arm, lit"),
    color("pan", Host, "the pan knob's arc"),
    color("monitor.tape", Is("#f08c2e"), "input monitoring: tape style"),
    color("route.out", To("accent"), "the output route"),
    color("route.send", To("meter.warn"), "a send"),
    color("route.recv", To("meter.danger"), "a receive"),
    // ── meters ────────────────────────────────────────────────────────
    color("meter.safe", Host, "a meter below -18 dB"),
    color("meter.warn", Host, "a meter near 0 dB"),
    color("meter.danger", Host, "a meter over 0 dB"),
    color("meter.well", To("surface.sunken"), "behind a meter"),
    // ── the track panel and the mixer's rails ─────────────────────────
    color("tcp.tint", Host, "a track panel row's ground"),
    color("tcp.column", Host, "the track panel's control column"),
    color("rail.ground", Host, "the rail beside the track panel"),
    color("rail.rule", Host, "the rules between rows"),
    color("rail.button", Host, "a rail's button"),
    color("rack.well", Host, "the FX rack's well"),
    number("tint.strength", Host, "how much a track's colour tints its row, 0 to 1"),
    flag("strip.live", Is("false"), "the pack draws the live (performance) strip"),
    flag("strip.touch", Is("false"), "the pack draws the touch strip"),
    // ── the arrangement ───────────────────────────────────────────────
    color("arrange.ground", Host, "the arrangement behind its rows"),
    color("arrange.row", Host, "a row"),
    color("arrange.row_alt", To("arrange.row"), "every other row"),
    color("arrange.divider", Host, "the line under a row"),
    color("grid.bar", Host, "a bar line"),
    color("grid.beat", Host, "a beat line"),
    color("grid.sub", Host, "a line finer than a beat"),
    color("ruler.ground", Host, "the ruler"),
    color("ruler.ink", Host, "the ruler's bar numbers"),
    color("ruler.ink_dim", Host, "the ruler's beats"),
    color("playhead", Host, "the play cursor"),
    color("cursor.edit", Host, "the edit cursor"),
    color("clip.edge", Host, "a clip's outline"),
    number("clip.alpha", Host, "how opaque a clip's body is, 0 to 1"),
    color("clip.0", Host, "the clip palette: a track's colour snaps to the nearest entry"),
    color("clip.1", Host, "the clip palette"),
    color("clip.2", Host, "the clip palette"),
    color("clip.3", Host, "the clip palette"),
    color("clip.4", Host, "the clip palette"),
    color("clip.5", Host, "the clip palette"),
    color("clip.6", Host, "the clip palette"),
    color("clip.7", Host, "the clip palette"),
    color("clip.8", Host, "the clip palette"),
    color("clip.9", Host, "the clip palette"),
    color("clip.10", Host, "the clip palette"),
    color("clip.11", Host, "the clip palette"),
    color("clip.12", Host, "the clip palette"),
    color("clip.13", Host, "the clip palette"),
    color("clip.14", Host, "the clip palette"),
    color("clip.15", Host, "the clip palette"),
    // ── sizes and type, for a pack's pages ────────────────────────────
    number("radius.control", Is("3"), "a control's corner radius, px"),
    number("size.label", Is("11"), "a label's text size, px"),
    number("size.small", Is("9"), "small text (numbers, scales), px"),
    font("font.ui", Is("Inter"), "the family labels are set in"),
    // ── the MIDI editor ───────────────────────────────────────────────
    color("editor.bg", Host, "the editor's ground"),
    color("editor.row_a", Host, "a key row"),
    color("editor.row_b", Host, "a black key's row"),
    color("editor.grid_beat", Host, "a beat line"),
    color("editor.grid_sub", Host, "a line finer than a beat"),
    color("editor.panel", Host, "a panel"),
    color("editor.panel_border", Host, "a panel's edge"),
    color("editor.border_strong", Host, "a strong edge"),
    color("editor.surface_inset", Host, "an inset surface"),
    color("editor.surface_bar", Host, "the tool bar"),
    color("editor.gutter_bg", Host, "the keys' gutter"),
    color("editor.key_white", Host, "a white key"),
    color("editor.key_black", Host, "a black key"),
    color("editor.key_label", Host, "a key's label"),
    color("editor.text", Host, "text"),
    color("editor.text_dim", Host, "secondary text"),
    color("editor.text_bright", Host, "text that must stand out"),
    color("editor.text_faint", Host, "tertiary text"),
    color("editor.accent", Host, "focus"),
    color("editor.selected", Host, "a selected note"),
    color("editor.playhead", Host, "the play cursor"),
    color("editor.razor", Host, "a razor area"),
    color("editor.gold", Host, "the reference take"),
    color("editor.zone", Host, "a zone"),
    color("editor.reference", Host, "a reference lane"),
    color("editor.handle", Host, "a drag handle"),
    color("editor.control", Host, "a button"),
    color("editor.control_active", Host, "a button, on"),
    color("editor.control_hover", Host, "a button under the pointer"),
    color("editor.control_selected", Host, "a button, selected"),
    color("editor.octave_line", Host, "the line at every C"),
    color("editor.peaks", Host, "a waveform behind notes"),
    color("editor.pitch_0", Host, "a C"),
    color("editor.pitch_1", Host, "a C♯"),
    color("editor.pitch_2", Host, "a D"),
    color("editor.pitch_3", Host, "an E♭"),
    color("editor.pitch_4", Host, "an E"),
    color("editor.pitch_5", Host, "an F"),
    color("editor.pitch_6", Host, "an F♯"),
    color("editor.pitch_7", Host, "a G"),
    color("editor.pitch_8", Host, "an A♭"),
    color("editor.pitch_9", Host, "an A"),
    color("editor.pitch_10", Host, "a B♭"),
    color("editor.pitch_11", Host, "a B"),
    color("editor.drum_kick", Host, "a kick"),
    color("editor.drum_snare", Host, "a snare"),
    color("editor.drum_tom", Host, "a tom"),
    color("editor.drum_hat", Host, "a hi-hat"),
    color("editor.drum_ride", Host, "a ride"),
    color("editor.drum_cymbal", Host, "a cymbal"),
    color("editor.drum_other", Host, "any other piece of a kit"),
    color("arrange.kick", Host, "a folder item's kick"),
    color("arrange.snare", Host, "a folder item's snare"),
    color("arrange.toms", Host, "a folder item's toms"),
    // ── spec 2: the app's areas ───────────────────────────────────────
    // Each falls back to a version 1 token where one means the same, so a
    // version 1 pack keeps its own colours there.
    color("surface.deep", To("surface.sunken"), "the bottom of the surface ladder"),
    color("surface.bar", To("surface.raised"), "a tool bar or status bar"),
    color("border.strong", To("border"), "a divider that must read above `border`"),
    color("control", To("hardware"), "a button's or field's resting face"),
    color("control.active", To("accent"), "a button that is on"),
    font("font.mono", Is("Inter"), "the family numbers and times are set in"),
    number("size.body", Is("12"), "body text, px"),
    number("size.title", Is("14"), "a panel's title, px"),
    number("space.unit", Is("4"), "the spacing step every gap is a multiple of, px"),
    number("space.gap", Is("6"), "the gap between controls, px"),
    number("space.pad", Is("8"), "a panel's padding, px"),
    number("radius.panel", Is("6"), "a panel's corner radius, px"),
    number("radius.item", Is("3"), "an item's corner radius, px"),
    color("track.none", To("text.faint"), "a track with no colour"),
    flag(
        "track.snap",
        Is("false"),
        "a track's own colour snaps to the nearest of `clip.0`…`clip.15`",
    ),
    number("track.dim", Is("0.25"), "how much an unselected track's surfaces dim, 0 to 1"),
    color("tcp.ink", To("text"), "a track's name in the track panel"),
    color("tcp.index", To("text.dim"), "a track's number in the track panel"),
    color("tcp.rule", To("rail.rule"), "the line between track panel rows"),
    color("tcp.selected", To("selected"), "a selected track's ring"),
    color("arrange.selection", To("accent"), "the time selection"),
    color(
        "arrange.razor",
        To("rec"),
        "a razor area: a stretch of one track a move or copy takes",
    ),
    color("ruler.rule", To("border"), "the ruler's lower edge and ticks"),
    color("ruler.marker", To("accent"), "a marker on the ruler"),
    color("ruler.region", To("surface.raised"), "a section (region) band on the ruler"),
    color("item.peaks", To("text"), "an audio item's waveform"),
    color("item.label", To("text"), "an item's name"),
    color("item.selected", To("selected"), "a selected item's outline"),
    color("item.muted", To("text.faint"), "a muted item's body"),
    color("item.fade", To("text.dim"), "a fade's curve"),
    color(
        "score.ink",
        To("text.bright"),
        "an engraved MIDI item's music where its track has no colour",
    ),
    color("score.staff", To("text.dim"), "an engraved MIDI item's staff lines"),
    color(
        "score.paper",
        To("surface.sunken"),
        "the ground behind an engraved MIDI item's staff",
    ),
    color("score.playing", To("playhead"), "a note's light while it plays"),
    color(
        "notation.cursor",
        Is("#3b82f6"),
        "the playback blue on the engraved page: the bar playing and the beat sounding (on white paper, whatever the play line's colour)",
    ),
    color("lane.ground", To("surface.sunken"), "an automation lane"),
    color("lane.volume", To("meter.safe"), "a volume envelope"),
    color("lane.pan", To("pan"), "a pan envelope"),
    color("lane.other", To("accent"), "any other envelope"),
    color("lane.point", To("text.bright"), "an envelope's point"),
    color("comp.ground", To("surface.sunken"), "a comping lane"),
    color("comp.take", To("surface.raised"), "a take in a comping lane"),
    color("comp.active", To("accent"), "the take a comp plays"),
    color("comp.swipe", To("selected"), "a comp swipe being drawn"),
    color("mixer.strip", To("surface.raised"), "a mixer strip's body"),
    color("mixer.strip_selected", To("surface.raised"), "a selected strip's body"),
    color("mixer.ink", To("text"), "a strip's labels"),
    color("mixer.fader_track", To("surface.sunken"), "the slot a fader runs in"),
    color("mixer.fader_cap", To("hardware"), "a fader's cap"),
    color("mixer.master", To("surface.raised"), "the master strip's body"),
    color("meter.peak", To("text.bright"), "a meter's peak hold"),
    color("editor.microtonal", To("editor.zone"), "a microtonal centre or off-ET target"),
    color("editor.cc_0", Host, "the first pinned controller lane"),
    color("editor.cc_1", Host, "a pinned controller lane"),
    color("editor.cc_2", Host, "a pinned controller lane"),
    color("editor.cc_3", Host, "a pinned controller lane"),
    color("editor.cc_4", Host, "a pinned controller lane"),
    color("editor.cc_5", Host, "a pinned controller lane"),
    color("editor.cc_6", Host, "a pinned controller lane"),
    color("editor.cc_7", Host, "a controller lane past the first seven"),
    color("editor.string_0", Host, "a note on the lowest string"),
    color("editor.string_1", Host, "a note on string 2"),
    color("editor.string_2", Host, "a note on string 3"),
    color("editor.string_3", Host, "a note on string 4"),
    color("editor.string_4", Host, "a note on string 5"),
    color("editor.string_5", Host, "a note on string 6"),
    color("editor.string_6", Host, "a note on string 7"),
    color("editor.string_7", Host, "a note on string 8"),
    color("editor.band_0", Host, "the lowest spectral band"),
    color("editor.band_1", Host, "a spectral band"),
    color("editor.band_2", Host, "a spectral band"),
    color("editor.band_3", Host, "the highest spectral band"),
    color("editor.family_kick", Host, "behind a kick's rows"),
    color("editor.family_snare", Host, "behind a snare's rows"),
    color("editor.family_tom", Host, "behind a tom's rows"),
    color("editor.family_hat", Host, "behind a hi-hat's rows"),
    color("editor.family_cymbal", Host, "behind a cymbal's rows"),
    color("editor.family_ride", Host, "behind a ride's rows"),
    color("editor.family_other", Host, "behind any other piece's rows"),
    color("transport.ground", To("surface.bar"), "the transport bar"),
    color("transport.button", To("control"), "a transport button"),
    color("transport.button_on", To("control.active"), "a transport button that is on"),
    color("transport.ink", To("text"), "the transport's labels"),
    color("transport.time", To("text.bright"), "the transport's time readout"),
    color("transport.play", To("meter.safe"), "play, lit"),
    color("transport.record", To("rec"), "record, lit"),
    color("progress.ground", To("surface.sunken"), "the progress bar"),
    color("progress.section", To("surface.raised"), "a section on the progress bar"),
    color("progress.played", To("accent"), "what has played"),
    color("progress.marker", To("text.bright"), "the playhead and markers on the progress bar"),
    color("progress.ink", To("text"), "a section's name on the progress bar"),
    // An envelope's automation mode, lit (the track panel's and an
    // envelope lane's mode button).
    color("automation.read", To("meter.safe"), "automation mode: read"),
    color("automation.write", To("rec"), "automation mode: write"),
    color("automation.touch", To("meter.warn"), "automation mode: touch"),
    color("automation.latch", Is("#bd62db"), "automation mode: latch"),
    color("automation.preview", To("accent"), "automation mode: latch preview"),
    color(
        "automation.trim",
        To("text"),
        "automation mode: trim-read (the control trims the envelope)",
    ),
    color("automation.off", Is("#4b5160"), "automation off, or an envelope bypassed"),
];

const fn page(name: &'static str, doc: &'static str) -> Part {
    Part {
        name,
        kind: PartKind::Page,
        family: false,
        doc,
        fields: &[],
        targets: &[],
        slots: &[],
    }
}

/// A page the arrangement draws, with what it binds, where it is hit and
/// what the view fills.
const fn drawn(
    name: &'static str,
    doc: &'static str,
    fields: &'static [&'static str],
    targets: &'static [&'static str],
    slots: &'static [&'static str],
) -> Part {
    Part {
        name,
        kind: PartKind::Page,
        family: false,
        doc,
        fields,
        targets,
        slots,
    }
}

const fn component(name: &'static str, doc: &'static str) -> Part {
    Part {
        name,
        kind: PartKind::Component,
        family: false,
        doc,
        fields: &[],
        targets: &[],
        slots: &[],
    }
}

/// Who a presence page is about: every presence page binds these.
const PERSON: &[&str] = &[
    "person.name",
    "person.color",
    "person.initials",
    "person.role",
    "person.seat",
    "person.is_me",
    "person.active",
    "person.idle",
    "person.following",
];

/// A selection someone has made, or is making.
const SELECTION: &[&str] = &[
    "person.name",
    "person.color",
    "person.initials",
    "person.role",
    "person.seat",
    "person.is_me",
    "person.active",
    "person.idle",
    "person.following",
    "gesture.drawing",
];

/// Someone's pointer.
const POINTER: &[&str] = &[
    "person.name",
    "person.color",
    "person.initials",
    "person.role",
    "person.seat",
    "person.is_me",
    "person.active",
    "person.idle",
    "person.following",
    "pointer.tool",
    "pointer.track",
];

/// Someone's pointer in the MIDI editor.
const EDITOR_POINTER: &[&str] = &[
    "person.name",
    "person.color",
    "person.initials",
    "person.role",
    "person.seat",
    "person.is_me",
    "person.active",
    "person.idle",
    "person.following",
    "pointer.row",
];

/// An item someone has selected.
const SELECTED_ITEM: &[&str] = &[
    "person.name",
    "person.color",
    "person.initials",
    "person.role",
    "person.seat",
    "person.is_me",
    "person.active",
    "person.idle",
    "person.following",
    "item.name",
    "item.color",
];

/// A track someone has selected.
const SELECTED_TRACK: &[&str] = &[
    "person.name",
    "person.color",
    "person.initials",
    "person.role",
    "person.seat",
    "person.is_me",
    "person.active",
    "person.idle",
    "person.following",
    "track.name",
];

/// An item on its way.
const GHOST: &[&str] = &[
    "person.name",
    "person.color",
    "person.initials",
    "person.role",
    "person.seat",
    "person.is_me",
    "person.active",
    "person.idle",
    "person.following",
    "gesture.how",
    "item.name",
    "item.color",
    "item.fade_in",
    "item.fade_out",
];

/// Tracks on their way in the track panel.
const DROP: &[&str] = &[
    "person.name",
    "person.color",
    "person.initials",
    "person.role",
    "person.seat",
    "person.is_me",
    "person.active",
    "person.idle",
    "person.following",
    "drop.depth",
    "drop.into",
    "drop.inside",
    "drop.name",
    "drop.count",
];

/// What a mixer strip binds.
const MCP_STRIP: &[&str] = &[
    "track.name",
    "track.label",
    "track.label_size",
    "track.number",
    "track.color",
    "track.has_color",
    "track.selected",
    "track.folder",
    "track.collapsed",
    "track.depth",
    "track.input",
    "track.ground",
    "track.has_edge",
    "track.edge",
    "track.tint",
    "track.band",
    "track.parent_send",
    "ui.rack",
    "mixer.h",
    "ui.mixing",
    "row.icon_kind",
    "ui.fingers",
    "ui.compact",
    "ui.recording",
    "track.mute",
    "track.solo",
    "track.armed",
    "track.monitor",
    "track.phase",
    "track.fader",
    "track.volume",
    "track.pan",
    "track.fx",
    "track.sends",
    "track.receives",
    "track.volume_label",
    "track.volume_label_w",
    "meter.left",
    "meter.right",
    "meter.hold_left",
    "meter.hold_right",
    "meter.peak",
    "meter.clip",
    "ui.hover",
    "ui.pressed",
    // Every control the mixer epic (#839) names, listed once so a pack's
    // strip is written once; a field the mixer doesn't serve yet is handed
    // missing, and the page hides what it binds.
    "track.trim",
    "track.trim_label",
    "track.width",
    "track.pan_mode",
    "track.pan_left",
    "track.pan_right",
    "track.solo_safe",
    // Something of it no mix snapshot changes.
    "track.recall_safe",
    "track.volume_locked",
    "track.vca_control",
    "track.vca_muted",
    "track.automation",
    "track.output",
    // The send a strip shows: where it goes, its level, and that it is
    // muted or its envelope's.
    "track.send_name",
    "track.send_level",
    "track.send_quiet",
    "track.notes",
    "track.has_notes",
    "track.icon",
    "track.group",
    "track.vca",
    "track.held_by",
    "track.held_color",
    "track.pan_holder",
    "track.pan_color",
    "track.trim_holder",
    "track.width_holder",
    "track.trim_color",
    "track.width_color",
    "track.send_holder",
    "track.send_color",
    "meter.rms_left",
    "meter.rms_right",
    "meter.lufs_m",
    "meter.lufs_s",
    "meter.lufs_i",
    "meter.true_peak",
    "meter.correlation",
    "meter.gr",
];

/// Where a mixer strip is hit: the mixer view model's `hit::Control`
/// names, every one.
const MCP_TARGETS: &[&str] = &[
    "input",
    "trim",
    "phase",
    "fx",
    "sends",
    "send-level",
    "routing",
    "output",
    "pan-mode",
    "pan",
    "width",
    "clip",
    "fader",
    "readout",
    "mute",
    "solo",
    "solo-safe",
    "arm",
    "monitor",
    "automation",
    "group",
    "icon",
    "name",
    "notes",
    "folder",
];

/// What the mixer fills in a strip: its inserts, its sends, its channel
/// EQ's thumbnail, and who is holding one of its controls.
const MCP_SLOTS: &[&str] = &["inserts", "sends", "eq", "presence"];

/// What a track panel row binds.
const TCP_ROW: &[&str] = &[
    "track.name",
    "track.number",
    "track.color",
    "track.has_color",
    "track.selected",
    "track.folder",
    "track.collapsed",
    "track.depth",
    "track.tint",
    "track.band",
    "track.parent_send",
    "track.mute",
    "track.solo",
    "track.vca_control",
    "track.vca_muted",
    "track.armed",
    "track.monitor",
    "track.phase",
    "track.fader",
    "track.volume_label",
    "track.volume",
    "track.volume_locked",
    "track.pan",
    "track.fx",
    "track.lanes",
    "track.hits",
    "track.takes",
    "track.sends",
    "track.receives",
    "row.indent",
    "row.number",
    "row.number_size",
    "row.number_x",
    "row.number_baseline",
    "row.has_number",
    "row.icon",
    "row.icon_x",
    "row.icon_y",
    "row.icon_size",
    "row.icon_kind",
    "row.lead",
    "row.less",
    "row.name",
    "row.name_size",
    "row.input",
    "row.renaming",
    "track.automation",
    "ui.recording",
    "ui.fingers",
    "ui.automation",
    "ui.hover",
    "ui.pressed",
];

/// Where a track panel row is hit.
const TCP_TARGETS: &[&str] = &[
    "number",
    "name",
    "folder",
    "arm",
    "input",
    "monitor",
    "volume",
    "pan",
    "routing",
    "fx",
    "mute",
    "solo",
    "phase",
    "envelopes",
    "hits",
    "best-comp",
    "lanes",
];

/// What a track's lane binds.
const LANE: &[&str] = &[
    "track.color",
    "track.has_color",
    "track.selected",
    "track.tint",
    "track.mute",
    "lane.alt",
    "lane.takes",
];

/// What an item binds, whatever its kind.
const ITEM: &[&str] = &[
    "item.name",
    "item.labelled",
    "item.color",
    "item.selected",
    "item.muted",
    "item.locked",
    "item.offline",
    "item.fade_in",
    "item.fade_out",
    "item.handles",
    "item.loops",
    "item.loop_x",
    "item.takes",
    "item.take",
    "item.folder",
    "item.in_lane",
];

/// Where an item is pointed at (a press is the view model's to decide, by
/// where it lands: these are where a person or a script aims).
const ITEM_TARGETS: &[&str] = &["start", "end", "fade-in", "fade-out"];

/// Every part.
pub const PARTS: &[Part] = &[
    // ── the mixer ─────────────────────────────────────────────────────
    drawn(
        "mcp.strip",
        "one mixer channel strip, the mixer's height",
        MCP_STRIP,
        MCP_TARGETS,
        MCP_SLOTS,
    ),
    drawn(
        "mcp.overview",
        "mixer navigation and master switch",
        &["track.has_color", "track.band", "track.mute", "ui.fingers"],
        &["master"],
        &["wash", "level", "rail", "focus", "ground", "active"],
    ),
    page("mcp.rackback", "behind a strip's FX rack"),
    drawn(
        "mcp.step",
        "one folder step over a nested strip",
        &["folder.tint", "folder.level"],
        &[],
        &[],
    ),
    page("rails", "the mixer's rails"),
    page("rail.button", "one rail button"),
    page("rack.column", "a strip's inserts in the mixer, behind their rows"),
    drawn(
        "rack.add",
        "over a strip's inserts: one to add, and what's said beside it",
        &["rack.side"],
        &["add", "all"],
        &[],
    ),
    drawn(
        "rack.row",
        "one insert of a strip in the mixer; `%label` is the room its name has",
        &[
            "unit.name",
            "unit.label_size",
            "unit.bypassed",
            "unit.unloaded",
            "unit.missing",
            "unit.held",
            "unit.curve",
        ],
        &["lamp", "name", "more"],
        &["label", "curve"],
    ),
    drawn(
        "rack.originals",
        "under a strip's inserts: how many plug-ins ours replaced",
        &["rack.kept"],
        &["originals"],
        &[],
    ),
    page("rack.landing", "where a dragged insert would land"),
    page("rack.unit", "one unit of the FX rack"),
    page("rack.rail", "the FX rack's rail row"),
    page("rack.phase", "a mix phase's header in the rack"),
    page("fx.phase", "a mix phase's header in the FX view"),
    Part {
        name: "fx.macro",
        kind: PartKind::Page,
        family: true,
        doc: "a macro knob; `fx.macro.<phase>` and `fx.macro.<phase>.<track>` are particular ones",
        fields: &[],
        targets: &[],
        slots: &[],
    },
    // ── the arrangement (spec 2: everything it draws) ─────────────────
    drawn(
        "tcp.row",
        "one track control panel row, the track's height",
        TCP_ROW,
        TCP_TARGETS,
        &["steps", "icon", "meter", "meter-cap"],
    ),
    drawn(
        "tcp.envelope",
        "an envelope lane's row in the track panel, the lane's height",
        &[
            "lane.name",
            "envelope.armed",
            "envelope.bypassed",
            "envelope.fx_param",
            "envelope.value",
            "envelope.readout",
            "lane.tint",
        ],
        &["arm", "bypass", "hide"],
        &[],
    ),
    drawn("tcp.empty", "the track panel under its last track", &[], &["add"], &[]),
    drawn(
        "lane.track",
        "a track's lane behind its items: its ground and the line under it",
        LANE,
        &[],
        &[],
    ),
    drawn(
        "lane.name",
        "a track's name on its lane, where there's no track panel (a phone's page), from the lanes' left edge",
        TCP_ROW,
        &[],
        &[],
    ),
    drawn(
        "lane.take",
        "one take lane across a track whose lanes show",
        &["take.index", "take.count", "take.active", "track.color", "track.has_color"],
        &[],
        &[],
    ),
    drawn(
        "comp.area",
        "the part of a take lane a comp plays, faded into its neighbours",
        &["take.index", "take.count", "item.fade_in", "item.fade_out"],
        &[],
        &[],
    ),
    drawn(
        "grid.bar",
        "a bar line down the lanes (1 wide)",
        &["tick.bar", "tick.label"],
        &[],
        &[],
    ),
    drawn("grid.beat", "a beat line down the lanes (1 wide)", &[], &[], &[]),
    drawn("item.audio", "an audio item", ITEM, ITEM_TARGETS, &["peaks"]),
    drawn("item.midi", "a MIDI item", ITEM, ITEM_TARGETS, &["notes"]),
    drawn(
        "item.score",
        "a MIDI item as notation: its staff engraved in its slot once zoomed in far enough to read, its notes as bars below that",
        ITEM,
        ITEM_TARGETS,
        &["staff"],
    ),
    drawn(
        "score.playing",
        "over a notehead while it sounds, the notehead's box",
        &["item.color"],
        &[],
        &[],
    ),
    drawn("item.lighting", "a lighting item", ITEM, ITEM_TARGETS, &["swatches"]),
    drawn("item.video", "a video item", ITEM, ITEM_TARGETS, &["frames"]),
    drawn(
        "item.empty",
        "an item with no content yet (or none the view can show)",
        ITEM,
        ITEM_TARGETS,
        &[],
    ),
    drawn(
        "lane.envelope",
        "an envelope in its own lane under its track",
        &["lane.name", "lane.tint", "lane.gain", "track.color", "track.has_color"],
        &["foot"],
        &["curve"],
    ),
    drawn(
        "tool.multi.zone",
        "one zone of the multi-tool, over the points selected on an envelope or the velocities of the notes selected (its label empty where it wouldn't fit)",
        &["zone.label"],
        &[],
        &[],
    ),
    drawn(
        "envelope.point",
        "one point of an envelope, 7 square; point.authored: written by a leveler, a plug-in, an agent or a section move, not by hand",
        &["lane.tint", "point.selected", "point.authored"],
        &[],
        &[],
    ),
    drawn(
        "automation.item",
        "an automation item on an envelope lane",
        &["item.name", "automation.pooled", "lane.tint"],
        &[],
        &["curve"],
    ),
    drawn("ruler", "the ruler's ground, the lanes' width", &[], &[], &[]),
    drawn(
        "ruler.bar",
        "one bar on the ruler: its line and number",
        &["tick.bar", "tick.label", "tick.labelled", "tick.beats", "tick.beat_w"],
        &[],
        &[],
    ),
    drawn(
        "ruler.tick",
        "one tick on the ruler: a bar's line and number (tick.level 0), a beat's (1) or a subdivision's (2); on the lit loop range, tick.on_cycle",
        &["tick.level", "tick.label", "tick.labelled", "tick.on_cycle"],
        &[],
        &[],
    ),
    drawn(
        "ruler.cycle",
        "the loop range across the ruler, behind its numbers: lit while the transport loops it (cycle.on)",
        &["cycle.on"],
        &[],
        &[],
    ),
    drawn(
        "ruler.meter",
        "a meter change, numerator over denominator, ending just before its barline, twice the ruler's height: the numerator in the ruler, the denominator in the band under it (on the lit loop range, tick.on_cycle)",
        &["meter.numerator", "meter.denominator", "tick.on_cycle"],
        &[],
        &[],
    ),
    drawn(
        "ruler.notch",
        "a notch at the foot of the ruler and its bands: a bar's (tick.level 0), a beat's (1), a subdivision's (2)",
        &["tick.level"],
        &[],
        &[],
    ),
    drawn(
        "ruler.end",
        "one tile of the ruler past the project's end (hatched), 8 wide, laid side by side",
        &[],
        &[],
        &[],
    ),
    drawn("ruler.corner", "the ruler over the track panel", &[], &[], &[]),
    drawn(
        "band",
        "one band under the ruler (regions, markers, tempo, key, chords), the lanes' width",
        &["band.label"],
        &[],
        &[],
    ),
    drawn("band.head", "a band's name, over the track panel", &["band.label"], &[], &[]),
    drawn(
        "band.region",
        "a region (section) on its band (marker.from: how far from the view's left edge it starts, up to 20, on a phone's page)",
        &["marker.label", "marker.color", "marker.has_color", "marker.from"],
        &[],
        &[],
    ),
    drawn(
        "band.marker",
        "a marker on its band (on a section's start in the condensed ruler, its flag alone, its name beside the section when space permits)",
        &["marker.label", "marker.color", "marker.has_color", "marker.hangs"],
        &[],
        &[],
    ),
    drawn(
        "band.tag",
        "a marker or key change label beside the section name in the condensed ruler",
        &["marker.label", "marker.color", "marker.has_color", "tag.width"],
        &[],
        &[],
    ),
    drawn(
        "band.tempo",
        "a tempo change on the tempo band",
        &["mark.text", "mark.typing"],
        &[],
        &[],
    ),
    drawn(
        "band.signature",
        "a meter change on the tempo band",
        &["mark.text", "mark.typing"],
        &[],
        &[],
    ),
    drawn(
        "band.key",
        "a key change on the key band, or in the condensed ruler's lane (faint, its name alone: mark.faint; beside the section name when marker.hangs)",
        &["mark.text", "mark.typing", "mark.faint", "marker.hangs"],
        &[],
        &[],
    ),
    drawn(
        "band.chord",
        "a chord on the chord band (carried on into a bar, faint: mark.faint)",
        &["mark.text", "mark.typing", "mark.faint"],
        &[],
        &[],
    ),
    // Presence: what each person here is doing, this person's own with
    // `person.is_me`. Every page carries the person (PERSON), so a theme
    // decides how collaboration looks.
    drawn(
        "selection.time",
        "someone's time selection, over every lane (being dragged: gesture.drawing)",
        SELECTION,
        &[],
        &[],
    ),
    drawn(
        "razor",
        "one of someone's razor areas on a track (being drawn or moved: gesture.drawing)",
        SELECTION,
        &[],
        &[],
    ),
    drawn("marquee", "a marquee someone is dragging", PERSON, &[], &[]),
    drawn("cursor.play", "the play cursor, 1 wide, the lanes' height", &[], &[], &[]),
    drawn(
        "cursor.play.knob",
        "the play cursor in the header over the lanes, the header's height, its middle where the song is (a phone's page)",
        &[],
        &[],
        &[],
    ),
    drawn("cursor.edit", "someone's edit cursor, 1 wide, the lanes' height", PERSON, &[], &[]),
    drawn(
        "cursor.other",
        "someone else's pointer over the lanes, the tool it holds, the track it's over",
        POINTER,
        &[],
        &[],
    ),
    drawn(
        "presence.tag",
        "who has it open, on the row of what's open: an effect in the mixer's inserts, a clip in the cue editor",
        PERSON,
        &[],
        &[],
    ),
    drawn("selection.item", "over an item someone has selected", SELECTED_ITEM, &[], &[]),
    drawn(
        "selection.along",
        "over an item an edit of your selection takes along (its group, a kit's other mics)",
        SELECTED_ITEM,
        &[],
        &[],
    ),
    drawn(
        "selection.track",
        "along the lane of a track someone has selected",
        SELECTED_TRACK,
        &[],
        &[],
    ),
    drawn(
        "drag.ghost",
        "where an item someone is dragging would land (moved, copied, trimmed, faded, slipped, or a swipe on a take lane)",
        GHOST,
        &[],
        &[],
    ),
    drawn(
        "drag.tracks",
        "where tracks someone is dragging in the track panel would land: a line between rows, as deep as the folder they'd go in (drop.depth), its name (drop.into) and whether it's the row above (drop.inside)",
        DROP,
        &[],
        &[],
    ),
    // ── the setlist in the title bar (old Studio's top bar), and its navigator ──
    drawn(
        "setlist.bar",
        "the setlist's part of the window's title bar: its ground",
        &[],
        &[],
        &[],
    ),
    drawn(
        "setlist.navigator",
        "the navigator's switch at the setlist's left: lit while the column is open",
        &["button.on", "button.hover"],
        &[],
        &[],
    ),
    drawn(
        "setlist.rule",
        "the hairline between the setlist's parts in the title bar",
        &[],
        &[],
        &[],
    ),
    drawn(
        "setlist.song",
        "one song of the set as a tab: its colour, its title, raised when it's the song loaded, a line along its foot filled as far as the set has got",
        &[
            "song.title",
            "song.color",
            "song.current",
            "song.here",
            "song.divider",
            "song.pad",
            "song.progress",
        ],
        &[],
        &[],
    ),
    drawn(
        "setlist.switcher",
        "the setlist shown, by the navigator's switch: pressed, the switcher's menu",
        &["setlist.name", "button.on", "button.hover"],
        &[],
        &[],
    ),
    drawn(
        "setlist.menu.row",
        "one setlist in the switcher's menu: shown, open or the library's",
        &["setlist.name", "setlist.open", "setlist.shown", "button.hover"],
        &[],
        &[],
    ),
    drawn(
        "setlist.step",
        "the song before or after, beside the setlist's tabs: a chevron",
        &["button.forward", "button.enabled"],
        &[],
        &[],
    ),
    drawn(
        "setlist.nav.bar",
        "a song (or a section of the one playing) in the navigator, filled as far as the set has got",
        &["nav.label", "nav.color", "nav.progress", "nav.lit"],
        &[],
        &[],
    ),
    drawn(
        "setlist.nav.edge",
        "the song playing's progress down the navigator's edge",
        &["nav.color", "nav.progress"],
        &[],
        &[],
    ),
    // ── Home (#985) and the places rail ──
    drawn("home.ground", "Home's ground, the whole page", &[], &[], &[]),
    drawn(
        "home.title",
        "a Home page's name and the line under it",
        &["home.title", "home.detail"],
        &[],
        &[],
    ),
    drawn(
        "home.button",
        "a button on Home (New project the primary one), its key at its right",
        &["button.label", "button.hint", "button.primary", "button.hover"],
        &[],
        &[],
    ),
    drawn(
        "home.heading",
        "a list's name on Home (Recent projects, Setlists)",
        &["heading.text"],
        &[],
        &[],
    ),
    drawn(
        "home.card",
        "a project or a setlist in a list on Home: its name, a line about it, a count",
        &["card.title", "card.detail", "card.count", "button.hover"],
        &[],
        &[],
    ),
    drawn(
        "home.empty",
        "Home with nothing opened lately and no setlists: how to start",
        &["empty.title", "empty.text", "empty.more"],
        &[],
        &[],
    ),
    drawn(
        "home.row",
        "a line of a setlist's running order on Home: a song, a section or an item",
        &[
            "row.number",
            "row.title",
            "row.detail",
            "row.key",
            "row.keycolour",
            "row.here",
            "row.section",
            "button.hover",
        ],
        &[],
        &[],
    ),
    drawn("place.rail", "the places down the window's left: its ground", &[], &[], &[]),
    drawn(
        "place.item",
        "a place on the rail (place.icon 0 Home, 1 the project open), lit while showing",
        &["place.label", "place.icon", "button.on", "button.hover"],
        &[],
        &[],
    ),
    drawn(
        "home.place",
        "a row of Home's sidebar, drawer or More sheet: a place, a setlist, the project open; its count at its right",
        &["place.label", "card.count", "button.on", "button.hover"],
        &[],
        &[],
    ),
    drawn(
        "home.icon",
        "an icon on Home, by number: the places, back, the drawer, new, play, the tabs, the More sheet's",
        &["icon.n", "icon.ink"],
        &[],
        &[],
    ),
    drawn(
        "home.round",
        "a round button on Home: back, the drawer, the primary at the pill's side, the transport's",
        &["button.primary", "button.hover"],
        &[],
        &[],
    ),
    drawn(
        "home.hero",
        "a detail page's head on Home: a tile with the first letter, a line over the title, the title, two lines under it",
        &[
            "hero.initial",
            "hero.kicker",
            "hero.title",
            "hero.sub",
            "hero.count",
            "hero.colour",
            "hero.compact",
        ],
        &[],
        &[],
    ),
    drawn(
        "home.pill",
        "the tab pill at Home's foot, and the transport's ground",
        &[],
        &[],
        &[],
    ),
    drawn(
        "home.tab",
        "a tab in Home's pill: a place, or a detail page's tab",
        &["tab.label", "button.on", "button.hover"],
        &[],
        &[],
    ),
    drawn(
        "home.songhead",
        "over a song's chart or lyrics on Home: its place in the set, its title, its key and tempo",
        &["song.number", "song.title", "song.key"],
        &[],
        &[],
    ),
    drawn(
        "home.segment",
        "a section of a song in Home's progress bar, coloured by its kind",
        &["segment.label", "segment.colour", "button.on"],
        &[],
        &[],
    ),
    drawn(
        "home.sheet",
        "a sheet up from Home's foot (More): its grab handle and title",
        &["sheet.title"],
        &[],
        &[],
    ),
    drawn("home.scrim", "Home's page dimmed behind the drawer or a sheet", &[], &[], &[]),
    drawn("toolbar", "the bar over the arrangement", &[], &[], &[]),
    drawn(
        "toolbar.button",
        "a tool bar button",
        &[
            "button.label",
            "button.on",
            "button.hover",
            "button.enabled",
            "button.tint",
            "button.has_tint",
        ],
        &[],
        &[],
    ),
    drawn(
        "browser.head",
        "a browser's name in the tool bar (Media, Templates)",
        &["band.label"],
        &[],
        &[],
    ),
    drawn(
        "browser.chip",
        "a file or template in a browser, to drag onto the lanes",
        &["chip.label"],
        &[],
        &[],
    ),
    // ── the engraved page (Keyflow's notation editor) ─────────────────
    // The engraver fills the paper's slot; the boxes the rest are placed on
    // are the engraver's published geometry (a bar, a beat).
    drawn(
        "notation.paper",
        "one engraved page: the paper around the music, which the engraver draws in its slot",
        &[],
        &[],
        &["engraving"],
    ),
    drawn(
        "notation.selection",
        "a bar selected on the engraved page, this person's or someone else's",
        PERSON,
        &[],
        &[],
    ),
    drawn(
        "notation.caret",
        "where the next chord or note goes on the engraved page, the staff's height",
        &["typing"],
        &[],
        &[],
    ),
    drawn(
        "notation.typing",
        "a chord symbol being typed, over its beat",
        &["typed", "replaced"],
        &[],
        &[],
    ),
    drawn(
        "notation.playing",
        "the bar playing on the engraved page (a Music Stand following the song)",
        &[],
        &[],
        &[],
    ),
    drawn(
        "notation.beat",
        "the beat sounding in the bar playing, the playback cursor: the slot's box padded, past the staff's top and bottom",
        &[],
        &[],
        &[],
    ),
    drawn(
        "notation.status",
        "the engraved page's status line: where the selection is, what is typed, why an edit was refused",
        &["status.text"],
        &[],
        &[],
    ),
    // ── the MIDI editor ───────────────────────────────────────────────
    page("editor.bar", "the tool bar"),
    drawn(
        "editor.pointer",
        "someone else's pointer in the MIDI editor: a line down the notes at its time, its chip at the row it's over (pointer.row, -1 over none)",
        EDITOR_POINTER,
        &[],
        &[],
    ),
    drawn(
        "editor.cursor.edit",
        "where the MIDI editor's keys write next: a line down the notes at its time, marked on its row (cursor.row pixels down, cursor.tall tall)",
        &["cursor.row", "cursor.tall"],
        &[],
        &[],
    ),
    drawn(
        "editor.note.other",
        "over a note someone else has selected in the MIDI editor",
        PERSON,
        &[],
        &[],
    ),
    page("editor.button", "a tool bar button"),
    drawn(
        "editor.dial",
        "a panel's dial on the tool bar: its name, what it's at, how far along its range (dial.fill, 0 to 1), and whether it's been turned",
        &["dial.label", "dial.value", "dial.fill", "dial.set"],
        &[],
        &[],
    ),
    drawn(
        "editor.swatch",
        "a colour a named row can take (swatch.none: the pitch's own)",
        &["swatch.color", "swatch.none", "swatch.on"],
        &[],
        &[],
    ),
    drawn(
        "editor.row.named",
        "a row with a name of its own, in the keys' place: its colour, whether it's the one being named, whether it has notes, all muted, or alone in playing",
        &[
            "row.name",
            "row.tinted",
            "row.tint",
            "row.chosen",
            "row.sounds",
            "row.muted",
            "row.soloed",
        ],
        &["mute", "solo"],
        &[],
    ),
    drawn(
        "editor.row.group",
        "the header of a group of named rows (group.folded: put away; group.sounds: with notes under it)",
        &["group.label", "group.folded", "group.sounds"],
        &[],
        &[],
    ),
    drawn(
        "editor.note.density",
        "far out, neighbours on a row too narrow to tell apart: note.density how much of it they fill, note.velocity the loudest's",
        &[
            "note.color",
            "note.velocity",
            "note.density",
            "note.selected",
            "note.muted",
            "note.dimmed",
        ],
        &[],
        &[],
    ),
    drawn(
        "editor.note.hit",
        "a note on a row whose notes are marks: as wide as it's tall, round where it starts",
        &[
            "note.color",
            "note.velocity",
            "note.selected",
            "note.muted",
            "note.dimmed",
            "note.ghost",
        ],
        &[],
        &[],
    ),
    drawn(
        "editor.itemlist",
        "an item open in the editor, in the list of them: its track's colour and name, whether it's in front, drawn and locked",
        &["item.name", "item.color", "item.focused", "item.shown", "item.locked"],
        &["eye", "lock"],
        &[],
    ),
    drawn(
        "editor.item.bounds",
        "where an open item starts and ends, over the roll: only with more than one open",
        &["item.color", "item.focused"],
        &[],
        &[],
    ),
    drawn(
        "editor.band.chords",
        "a chord of the song over the roll, as long as it lasts",
        &["band.name"],
        &[],
        &[],
    ),
    drawn(
        "editor.band.markers",
        "a marker of the song over the roll (until the next), or a region (band.region)",
        &["band.name", "band.color", "band.region"],
        &[],
        &[],
    ),
    drawn(
        "editor.staff",
        "the staff over the roll: the music in its slot from staff.left (the keys' width) on, its name beside it; staff.far: too far out to read, so it says so",
        &["staff.left", "staff.name", "staff.far"],
        &[],
        &["staff"],
    ),
    drawn(
        "editor.staff.head",
        "over a selected note's head on the staff, the head's box",
        &[],
        &[],
        &[],
    ),
    drawn("editor.trail", "a dot of the line a tool has been drawn along", &[], &[], &[]),
    page("editor.keys", "the keyboard"),
    page("editor.key", "one key"),
    page("editor.keygroup", "a group of keys (a drum kit's piece)"),
    page("editor.lane", "a lane"),
    page("editor.ruler", "the ruler"),
    page("editor.tick", "one ruler tick"),
    page("editor.marker", "a marker on the ruler"),
    page("editor.strip", "the controller strip"),
    page("editor.menu", "a menu"),
    page("editor.menuitem", "a menu item"),
    drawn(
        "editor.row",
        "a key's row across the roll (roll.black: a black key's; roll.octave: a C's, the octave's foot; roll.outside: off the scale shown)",
        &["roll.black", "roll.octave", "roll.outside"],
        &[],
        &[],
    ),
    drawn(
        "editor.grid",
        "a line down the roll, the editor's height (grid.kind: 0 finer than a beat, 1 a beat, 2 a bar)",
        &["grid.kind"],
        &[],
        &[],
    ),
    drawn("editor.past", "the roll past the item's end", &[], &[], &[]),
    drawn(
        "editor.note",
        "a note: note.color its pitch class's hue, note.velocity 0 to 1, its name when there's room",
        &[
            "note.color",
            "note.velocity",
            "note.selected",
            "note.muted",
            "note.dimmed",
            "note.ghost",
            "note.label",
            "note.labelled",
        ],
        &["start", "end"],
        &[],
    ),
    drawn(
        "editor.stem",
        "a note's velocity in the velocity lane: a stem as tall as it's loud",
        &["note.color", "note.velocity", "note.selected", "note.dimmed"],
        &[],
        &[],
    ),
    drawn("editor.point", "a controller lane's point", &["point.selected"], &[], &[]),
    drawn(
        "editor.hold",
        "a controller lane's value held from a point to the next",
        &[],
        &[],
        &[],
    ),
    drawn("editor.marquee", "the box a marquee drag sweeps over the notes", &[], &[], &[]),
    drawn(
        "editor.empty",
        "the whole editor when there's no MIDI item to edit, saying so",
        &["empty.text"],
        &[],
        &[],
    ),
    // ── a pack's own pages of components ──────────────────────────────
    page("controls", "a page holding the shared components"),
    // ── the shared controls ───────────────────────────────────────────
    component("mute", "mute"),
    component("solo", "solo"),
    component("arm", "record arm"),
    component("monitor", "input monitoring"),
    component("phase", "polarity"),
    component("pan", "the pan knob"),
    component("volume", "the volume control"),
    component("fx", "the FX button"),
    component("routing", "the routing button"),
];

const fn field(name: &'static str) -> Field {
    Field {
        name,
        class: Class::Static,
    }
}

const fn layout(name: &'static str) -> Field {
    Field {
        name,
        class: Class::Layout,
    }
}

const fn live(name: &'static str) -> Field {
    Field { name, class: Class::Live }
}

/// Every field, in the order a view's values are slotted.
pub const FIELDS: &[Field] = &[
    field("track.name"),
    field("track.label"),
    field("track.number"),
    field("track.color"),
    field("track.has_color"),
    field("track.selected"),
    field("track.folder"),
    field("track.collapsed"),
    field("track.depth"),
    field("track.input"),
    field("track.ground"),
    field("track.edge"),
    field("track.has_edge"),
    field("track.tint"),
    field("track.band"),
    field("track.label_size"),
    field("track.parent_send"),
    field("ui.rack"),
    field("folder.tint"),
    field("folder.level"),
    field("button.label"),
    field("button.label_size"),
    field("button.on"),
    field("button.hover"),
    field("button.pressed"),
    field("button.has_icon"),
    field("button.enabled"),
    field("button.readout"),
    field("key.black"),
    field("key.piano"),
    field("key.label"),
    field("key.labelled"),
    field("group.label"),
    field("group.folded"),
    field("group.sounds"),
    field("staff.left"),
    field("staff.name"),
    field("staff.far"),
    field("swatch.color"),
    field("swatch.none"),
    field("swatch.on"),
    field("band.name"),
    field("band.color"),
    field("band.region"),
    field("item.focused"),
    field("item.shown"),
    field("row.tinted"),
    field("row.tint"),
    field("row.chosen"),
    field("row.sounds"),
    field("row.muted"),
    field("row.soloed"),
    field("lane.name"),
    field("lane.active"),
    field("lane.reference"),
    field("lane.tinted"),
    field("lane.tint"),
    field("lane.gain"),
    field("tick.bar"),
    field("tick.label"),
    field("tick.labelled"),
    field("marker.label"),
    field("strip.label"),
    field("menu.label"),
    field("menu.shortcut"),
    field("menu.enabled"),
    field("menu.hover"),
    field("menu.rule"),
    field("unit.name"),
    field("unit.value"),
    field("unit.bypassed"),
    field("unit.glyph"),
    field("unit.expands"),
    field("unit.zoom_lit"),
    field("unit.label_size"),
    field("unit.unloaded"),
    field("unit.missing"),
    field("unit.held"),
    field("unit.curve"),
    field("rack.side"),
    field("rack.kept"),
    field("phase.name"),
    field("phase.tint"),
    field("phase.blank"),
    field("phase.shut"),
    field("phase.held"),
    field("macro.name"),
    field("macro.value"),
    field("macro.says"),
    field("macro.tint"),
    field("macro.held"),
    field("row.indent"),
    field("row.number"),
    field("row.number_size"),
    field("row.number_x"),
    field("row.number_baseline"),
    field("row.has_number"),
    field("row.icon"),
    field("row.icon_x"),
    field("row.icon_kind"),
    field("row.lead"),
    field("row.less"),
    field("row.icon_y"),
    field("row.icon_size"),
    field("row.name"),
    field("row.name_size"),
    field("row.input"),
    // spec 2: the arrangement's pages.
    field("row.renaming"),
    field("lane.alt"),
    field("lane.takes"),
    field("take.index"),
    field("take.count"),
    field("take.active"),
    field("item.name"),
    field("item.labelled"),
    field("item.color"),
    field("item.selected"),
    field("item.muted"),
    field("item.locked"),
    field("item.offline"),
    field("item.fade_in"),
    field("item.fade_out"),
    field("item.handles"),
    field("item.loops"),
    field("item.loop_x"),
    field("item.takes"),
    field("item.take"),
    field("item.folder"),
    field("item.in_lane"),
    field("automation.pooled"),
    field("envelope.armed"),
    field("envelope.bypassed"),
    field("envelope.fx_param"),
    field("envelope.value"),
    field("envelope.readout"),
    field("point.selected"),
    field("point.authored"),
    field("note.color"),
    field("note.velocity"),
    field("note.density"),
    field("note.selected"),
    field("note.muted"),
    field("note.dimmed"),
    field("note.ghost"),
    field("note.label"),
    field("note.labelled"),
    field("empty.text"),
    field("dial.label"),
    field("dial.value"),
    field("dial.fill"),
    field("dial.set"),
    field("roll.black"),
    field("roll.octave"),
    field("roll.outside"),
    field("grid.kind"),
    field("tick.level"),
    field("tick.beats"),
    field("tick.beat_w"),
    field("tick.on_cycle"),
    field("cycle.on"),
    field("meter.numerator"),
    field("meter.denominator"),
    field("band.label"),
    field("marker.color"),
    field("marker.has_color"),
    field("marker.hangs"),
    field("marker.from"),
    field("tag.width"),
    field("mark.text"),
    field("mark.typing"),
    field("mark.faint"),
    field("zone.label"),
    field("person.name"),
    field("person.color"),
    field("person.initials"),
    field("person.role"),
    field("person.seat"),
    field("person.is_me"),
    field("person.active"),
    field("person.idle"),
    field("person.following"),
    field("pointer.tool"),
    field("pointer.track"),
    field("pointer.row"),
    field("cursor.row"),
    field("cursor.tall"),
    field("gesture.drawing"),
    field("gesture.how"),
    field("drop.depth"),
    field("drop.into"),
    field("drop.inside"),
    field("drop.name"),
    field("drop.count"),
    field("typing"),
    field("typed"),
    field("replaced"),
    field("status.text"),
    field("chip.label"),
    field("setlist.name"),
    field("setlist.open"),
    field("setlist.shown"),
    field("song.title"),
    field("song.color"),
    field("song.current"),
    field("song.here"),
    field("song.divider"),
    field("song.pad"),
    field("button.forward"),
    field("song.progress"),
    field("nav.label"),
    field("nav.color"),
    field("nav.progress"),
    field("nav.lit"),
    field("button.tint"),
    field("button.has_tint"),
    // Home and the places rail (#985).
    field("home.title"),
    field("home.detail"),
    field("button.hint"),
    field("button.primary"),
    field("heading.text"),
    field("card.title"),
    field("card.detail"),
    field("card.count"),
    field("empty.title"),
    field("empty.more"),
    field("row.title"),
    field("row.key"),
    field("row.keycolour"),
    field("row.detail"),
    field("row.here"),
    field("row.section"),
    field("place.label"),
    field("place.icon"),
    field("icon.n"),
    field("icon.ink"),
    field("hero.initial"),
    field("hero.kicker"),
    field("hero.title"),
    field("hero.sub"),
    field("hero.count"),
    field("hero.colour"),
    field("hero.compact"),
    field("tab.label"),
    field("song.number"),
    field("song.key"),
    field("segment.label"),
    field("segment.colour"),
    field("sheet.title"),
    // A mixer strip's (#839), set rarely.
    field("track.output"),
    field("track.send_name"),
    field("track.notes"),
    field("track.has_notes"),
    field("track.icon"),
    field("track.group"),
    field("track.vca"),
    field("track.held_by"),
    field("track.held_color"),
    field("track.pan_holder"),
    field("track.pan_color"),
    field("track.trim_holder"),
    field("track.width_holder"),
    field("track.trim_color"),
    field("track.width_color"),
    field("track.send_holder"),
    field("track.send_color"),
    layout("mixer.h"),
    layout("ui.mixing"),
    layout("ui.fingers"),
    layout("ui.compact"),
    layout("ui.recording"),
    layout("ui.automation"),
    live("track.mute"),
    live("track.solo"),
    live("track.armed"),
    live("track.monitor"),
    live("track.phase"),
    live("track.fader"),
    live("track.volume"),
    live("track.pan"),
    live("track.fx"),
    live("track.lanes"),
    live("track.hits"),
    live("track.takes"),
    live("track.sends"),
    live("track.receives"),
    live("meter.left"),
    live("meter.right"),
    live("meter.hold_left"),
    live("meter.hold_right"),
    live("meter.clip"),
    live("ui.hover"),
    live("ui.pressed"),
    live("meter.peak"),
    live("track.volume_label"),
    live("track.volume_label_w"),
    // A mixer strip's (#839): what an edit or a gesture changes is live,
    // painted over the strip's recording.
    live("track.trim"),
    live("track.trim_label"),
    live("track.send_level"),
    live("track.send_quiet"),
    live("track.width"),
    live("track.pan_mode"),
    live("track.pan_left"),
    live("track.pan_right"),
    live("track.solo_safe"),
    live("track.recall_safe"),
    live("track.volume_locked"),
    live("track.vca_control"),
    live("track.vca_muted"),
    live("track.automation"),
    live("meter.rms_left"),
    live("meter.rms_right"),
    live("meter.lufs_m"),
    live("meter.lufs_s"),
    live("meter.lufs_i"),
    live("meter.true_peak"),
    live("meter.correlation"),
    live("meter.gr"),
];

/// The token named `name`.
#[must_use]
pub fn token(name: &str) -> Option<&'static Token> {
    TOKENS.iter().find(|t| t.name == name)
}

/// The part a page or component named `name` is: itself, or the family it
/// is a particular one of.
#[must_use]
pub fn part(name: &str) -> Option<&'static Part> {
    PARTS
        .iter()
        .find(|p| p.name == name || (p.family && name.strip_prefix(p.name).is_some_and(|rest| rest.starts_with('.'))))
}

/// The field named `name`.
#[must_use]
pub fn field_named(name: &str) -> Option<&'static Field> {
    FIELDS.iter().find(|f| f.name == name)
}

/// The fields as the Frame schema a pack compiles against: every page of
/// every view can bind any of them.
#[must_use]
pub fn schema() -> Schema {
    schema_live_where(|_| true)
}

/// What moves on a page by itself, while its song plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Moving {
    /// Its meters.
    Meters,
    /// And the controls an envelope rides: the fader, the pan and the send.
    Ridden,
}

impl Moving {
    /// Whether field `name` moves.
    #[must_use]
    pub fn has(self, name: &str) -> bool {
        let ridden = [
            "track.fader",
            "track.volume",
            "track.volume_label",
            "track.volume_label_w",
            "track.pan",
            "track.send_level",
        ];
        name.starts_with("meter.") || (self == Moving::Ridden && ridden.contains(&name))
    }

    /// [`schema`] with only these live: what an edit or a gesture changes is
    /// drawn with a page's still parts, for a host that keeps those by every
    /// other field ([`crate::pages::Pages::moving`]).
    #[must_use]
    pub fn schema(self) -> Schema {
        schema_live_where(|name| self.has(name))
    }
}

fn schema_live_where(live: impl Fn(&str) -> bool) -> Schema {
    FIELDS.iter().fold(Schema::new(), |s, f| match f.class {
        Class::Layout => s.layout(f.name),
        Class::Live if live(f.name) => s.live(f.name),
        Class::Static | Class::Live => s.field(f.name),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_unique() {
        let mut seen = std::collections::BTreeSet::new();
        for t in TOKENS {
            assert!(seen.insert(t.name), "token {} twice", t.name);
        }
        let mut seen = std::collections::BTreeSet::new();
        for p in PARTS {
            assert!(seen.insert(p.name), "part {} twice", p.name);
        }
        let mut seen = std::collections::BTreeSet::new();
        for f in FIELDS {
            assert!(seen.insert(f.name), "field {} twice", f.name);
        }
    }

    #[test]
    fn every_fallback_token_is_in_the_spec_and_ends() {
        for t in TOKENS {
            let mut at = t;
            for _ in 0..TOKENS.len() {
                match at.fallback {
                    To(next) => {
                        at = token(next).unwrap_or_else(|| panic!("{} falls back to {next}, not in the spec", t.name));
                    }
                    Is(_) | Host => break,
                }
            }
            assert!(!matches!(at.fallback, To(_)), "{} falls back in a loop", t.name);
        }
    }

    #[test]
    fn every_field_target_and_slot_a_page_lists_is_named_once_and_in_the_spec() {
        for p in PARTS {
            for f in p.fields {
                assert!(field_named(f).is_some(), "{} binds {f}, not a field of the spec", p.name);
            }
            for list in [p.fields, p.targets, p.slots] {
                let mut seen = std::collections::BTreeSet::new();
                for n in list {
                    assert!(seen.insert(n), "{} lists {n} twice", p.name);
                }
            }
        }
    }

    #[test]
    fn every_presence_page_carries_the_whole_person() {
        let presence: Vec<&Part> = PARTS.iter().filter(|p| p.fields.contains(&"person.name")).collect();
        assert!(
            presence.len() >= 8,
            "the arrangement's presence pages: {:?}",
            presence.iter().map(|p| p.name).collect::<Vec<_>>()
        );
        for p in presence {
            for f in PERSON {
                assert!(p.fields.contains(f), "{} is presence but doesn't bind {f}", p.name);
            }
        }
    }

    #[test]
    fn a_family_takes_its_particular_pages() {
        assert_eq!(part("fx.macro.tone.kick").map(|p| p.name), Some("fx.macro"));
        assert_eq!(part("fx.macro").map(|p| p.name), Some("fx.macro"));
        assert!(part("fx.macroish").is_none());
        assert!(part("mcp.strips").is_none());
    }

    #[test]
    fn the_schema_slots_every_field() {
        let s = schema();
        for f in FIELDS {
            assert!(s.slot(f.name).is_some(), "{}", f.name);
        }
    }
}
