//! The gallery: the named showcase shots a theme pack is pictured in.
//!
//! Every pack is shown the same way: the same song (the views' golden
//! session, built by code in the host's view tools), framed the same way,
//! at the same sizes. A shot says which view it is of, how that view is
//! framed and how big the picture is, and which of the spec's tokens and
//! parts it puts on screen. A renderer (Studio's `daw-view-tools
//! gallery`) draws each shot for each theme of a pack, and [`readme`]
//! writes the page a pack repository keeps beside the pictures
//! (`gallery/README.md`).
//!
//! [`uncovered`] holds the manifest to the spec: every token and part is
//! on screen in at least one shot, or named in [`UNSHOWN`] with the reason
//! no shot can show it.
//!
//! The frames name the golden session's tracks and times, so a shot is
//! only meaningful against the session version it was written for:
//! [`SESSION`]. A renderer refuses a manifest written for another one.

use crate::spec;

/// The golden session's version these shots frame.
pub const SESSION: u32 = 1;

/// The view a shot is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    /// The arrangement: the track panel, the ruler, the lanes.
    Arrangement,
    /// The mixer: its strips, the racks and the rails.
    Mixer,
    /// The FX view: a strip's mix phases, macro by macro.
    Fx,
    /// The MIDI editor, its notes on a kit's lanes.
    Drums,
    /// The MIDI editor, its notes on a piano roll.
    Piano,
    /// The MIDI editor on the piano roll's take, its controller lanes
    /// and expression strip opened out.
    Controllers,
    /// The editor on a sung (pitched audio) take: its waveform behind the
    /// notes, a note's handles and zones.
    Vocal,
    /// The editor's stacked lanes: a tracked kit, mic by mic.
    Stack,
    /// The transport bar and the song's progress bar under it.
    Transport,
}

impl View {
    /// The view's name, as a host's `Uses` names it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Arrangement => "arrangement",
            Self::Mixer => "mixer",
            Self::Fx => "fx",
            Self::Drums | Self::Piano | Self::Controllers | Self::Vocal | Self::Stack => "editor",
            Self::Transport => "transport",
        }
    }
}

/// A picture's size, in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub width: u32,
    pub height: u32,
}

/// A desktop window.
pub const DESKTOP: Size = Size { width: 1600, height: 900 };

/// A phone held upright.
pub const PHONE: Size = Size { width: 390, height: 844 };

/// A close look at a few tracks or strips.
pub const CLOSEUP: Size = Size { width: 900, height: 600 };

/// A stretch of the timeline, in seconds: `from` at the lanes' left edge,
/// `to` at their right.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub from: f64,
    pub to: f64,
}

/// What is open over the view when it is shot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Overlay {
    None,
    /// The view's context menu, open where a right-click left it.
    Menu,
}

/// Which strips the mixer lays out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Strips {
    /// The full strips of mixing.
    Full,
    /// The live (performance) strips: the short band.
    Live,
}

/// How a view is framed for a shot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    /// The time across the view; `None` is the whole song.
    pub time: Option<Span>,
    /// The track (or strip) at the top (or the left), by its name in the
    /// golden session; `None` is the first.
    pub first: Option<&'static str>,
    /// The rows' height against the view's own, 1 being as it opens.
    pub zoom_y: f64,
    pub overlay: Overlay,
    pub strips: Strips,
    /// Who else is here.
    pub people: People,
}

/// Who else is in a shot's session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum People {
    /// Only the person looking.
    Alone,
    /// The `people` fixture: Sam and Ana at work, Carter idle.
    Three,
}

impl Frame {
    /// The view as it opens on the golden session.
    pub const OPENING: Self = Self {
        time: None,
        first: None,
        zoom_y: 1.0,
        overlay: Overlay::None,
        strips: Strips::Full,
        people: People::Alone,
    };
}

/// One showcase shot.
#[derive(Clone, Copy, Debug)]
pub struct Shot {
    /// `<view>.<subject>`, and `.phone` for a phone's version of one.
    pub name: &'static str,
    pub title: &'static str,
    /// What the shot is for, a sentence.
    pub about: &'static str,
    pub view: View,
    pub size: Size,
    pub frame: Frame,
    /// The spec's tokens the shot puts on screen, in groups.
    pub tokens: &'static [&'static [&'static str]],
    /// The spec's parts (pages and components) it draws, in groups.
    pub parts: &'static [&'static [&'static str]],
}

impl Shot {
    /// The shot named `name`.
    #[must_use]
    pub fn named(name: &str) -> Option<&'static Self> {
        SHOTS.iter().find(|s| s.name == name)
    }

    /// The tokens the shot puts on screen.
    pub fn tokens(&self) -> impl Iterator<Item = &'static str> {
        self.tokens.iter().flat_map(|g| g.iter().copied())
    }

    /// The parts it draws.
    pub fn parts(&self) -> impl Iterator<Item = &'static str> {
        self.parts.iter().flat_map(|g| g.iter().copied())
    }

    /// Whether this shot puts `name`, a token or a part, on screen.
    #[must_use]
    pub fn shows(&self, name: &str) -> bool {
        self.tokens().chain(self.parts()).any(|n| n == name)
    }
}

// The groups of names the views draw everywhere they appear.

/// The ink and the ground every view sets text on.
const INK: &[&str] = &["text", "text.dim", "text.faint", "surface", "accent"];

/// The arrangement's ground, its grid and its ruler.
const LANES: &[&str] = &[
    "arrange.ground",
    "arrange.row",
    "arrange.row_alt",
    "arrange.divider",
    "grid.bar",
    "grid.beat",
    "grid.sub",
    "ruler.ground",
    "ruler.ink",
    "ruler.ink_dim",
    "playhead",
    "cursor.edit",
    "clip.edge",
    "clip.alpha",
];

/// The chrome every view of spec 2 draws natively: the surface ladder's
/// ends, bars, strong borders, controls, and its type, spacing and radii.
const CHROME: &[&str] = &[
    "surface.deep",
    "surface.bar",
    "border.strong",
    "control",
    "control.active",
    "font.mono",
    "size.body",
    "size.title",
    "space.unit",
    "space.gap",
    "space.pad",
    "radius.panel",
    "radius.item",
];

/// How tracks and their items are coloured, and what sits on the ruler.
const ITEMS: &[&str] = &[
    "track.none",
    "track.snap",
    "track.dim",
    "arrange.selection",
    "arrange.razor",
    "ruler.rule",
    "ruler.marker",
    "ruler.region",
    "item.peaks",
    "item.label",
    "item.selected",
    "item.muted",
    "item.fade",
    "score.ink",
    "score.staff",
    "score.paper",
    "score.playing",
];

/// Automation lanes.
const AUTOMATION: &[&str] = &[
    "lane.ground",
    "lane.volume",
    "lane.pan",
    "lane.other",
    "lane.point",
    "automation.read",
    "automation.write",
    "automation.touch",
    "automation.latch",
    "automation.preview",
    "automation.trim",
    "automation.off",
];

/// Comping lanes.
const COMPING: &[&str] = &["comp.ground", "comp.take", "comp.active", "comp.swipe"];

/// The track panel's ink and rules, natively drawn.
const PANEL_INK: &[&str] = &["tcp.ink", "tcp.index", "tcp.rule", "tcp.selected"];

/// A strip's body, fader and peak hold, natively drawn.
const STRIP_BODY: &[&str] = &[
    "mixer.strip",
    "mixer.strip_selected",
    "mixer.ink",
    "mixer.fader_track",
    "mixer.fader_cap",
    "mixer.master",
    "meter.peak",
];

/// The transport bar and the progress bar.
const TRANSPORT: &[&str] = &[
    "transport.ground",
    "transport.button",
    "transport.button_on",
    "transport.ink",
    "transport.time",
    "transport.play",
    "transport.record",
    "progress.ground",
    "progress.section",
    "progress.played",
    "progress.marker",
    "progress.ink",
];

/// The MIDI editor's runs of hues: controller lanes, strings, bands and
/// the rows behind a kit's pieces.
const CC_HUES: &[&str] = &[
    "editor.cc_0",
    "editor.cc_1",
    "editor.cc_2",
    "editor.cc_3",
    "editor.cc_4",
    "editor.cc_5",
    "editor.cc_6",
    "editor.cc_7",
];
const STRING_HUES: &[&str] = &[
    "editor.string_0",
    "editor.string_1",
    "editor.string_2",
    "editor.string_3",
    "editor.string_4",
    "editor.string_5",
    "editor.string_6",
    "editor.string_7",
];
const BAND_HUES: &[&str] = &[
    "editor.band_0",
    "editor.band_1",
    "editor.band_2",
    "editor.band_3",
    "editor.microtonal",
];
const FAMILY_HUES: &[&str] = &[
    "editor.family_kick",
    "editor.family_snare",
    "editor.family_tom",
    "editor.family_hat",
    "editor.family_cymbal",
    "editor.family_ride",
    "editor.family_other",
];

/// The track panel: its rows, its column and the controls a row places.
const PANEL: &[&str] = &[
    "tcp.tint",
    "tcp.column",
    "tint.strength",
    "surface.raised",
    "surface.sunken",
    "border",
    "hardware",
    "hardware.edge",
    "hardware.mark",
    "field",
    "selected",
];

/// The tokens a pack's own pages read as `$name` (a strip's label, its
/// corners, its type). The views never read them natively; a shot of a
/// pack's pages shows them when the pack uses them.
const PAGE_TYPE: &[&str] = &["text.bright", "radius.control", "size.label", "size.small", "font.ui"];

/// The shared controls a track panel row and a mixer strip both place.
/// The arrangement's own pages (spec 2), in the overview.
const ARRANGEMENT_PAGES: &[&str] = &[
    "tcp.empty",
    "lane.track",
    "grid.bar",
    "grid.beat",
    "selection.time",
    "razor",
    "marquee",
    "cursor.play",
    "cursor.edit",
    "cursor.other",
    "toolbar",
    "toolbar.button",
    "browser.head",
    "browser.chip",
];

/// An item of every kind.
const ITEM_PAGES: &[&str] = &["item.audio", "item.midi", "item.lighting", "item.video", "item.empty"];

/// The ruler and its bands.
const RULER_PAGES: &[&str] = &[
    "ruler",
    "ruler.bar",
    "ruler.tick",
    "ruler.cycle",
    "ruler.meter",
    "ruler.notch",
    "ruler.end",
    "ruler.corner",
    "band",
    "band.head",
    "band.region",
    "band.marker",
    "band.tag",
    "band.tempo",
    "band.signature",
    "band.key",
    "band.chord",
];

const CONTROLS: &[&str] = &["mute", "solo", "arm", "monitor", "phase", "pan", "volume", "fx", "routing"];

/// The clip palette, every entry.
const CLIPS: &[&str] = &[
    "clip.0", "clip.1", "clip.2", "clip.3", "clip.4", "clip.5", "clip.6", "clip.7", "clip.8", "clip.9", "clip.10", "clip.11", "clip.12",
    "clip.13", "clip.14", "clip.15",
];

/// A mixer strip's states and its meters.
const STRIP: &[&str] = &[
    "mute",
    "solo",
    "rec",
    "pan",
    "monitor.tape",
    "route.out",
    "route.send",
    "route.recv",
    "plate",
    "sheen",
    "combo",
    "meter.safe",
    "meter.warn",
    "meter.danger",
    "meter.well",
];

/// The mixer's rails and its FX rack.
const RACK: &[&str] = &["rail.ground", "rail.rule", "rail.button", "rack.well"];

/// The MIDI editor's chrome, common to both of its row spaces.
const EDITOR: &[&str] = &[
    "editor.bg",
    "editor.grid_beat",
    "editor.grid_sub",
    "editor.panel",
    "editor.panel_border",
    "editor.border_strong",
    "editor.surface_inset",
    "editor.surface_bar",
    "editor.gutter_bg",
    "editor.text",
    "editor.text_dim",
    "editor.text_bright",
    "editor.text_faint",
    "editor.accent",
    "editor.selected",
    "editor.playhead",
    "editor.control",
    "editor.control_active",
    "editor.control_selected",
];

/// The pitch classes' colours on a piano roll.
const PITCHES: &[&str] = &[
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

/// A kit's pieces' colours on drum lanes.
const KIT: &[&str] = &[
    "editor.drum_kick",
    "editor.drum_snare",
    "editor.drum_tom",
    "editor.drum_hat",
    "editor.drum_ride",
    "editor.drum_cymbal",
    "editor.drum_other",
];

/// The editor's pages on every shot of it.
const EDITOR_PAGES: &[&str] = &[
    "editor.row",
    "editor.grid",
    "editor.past",
    "editor.note",
    "editor.stem",
    "editor.point",
    "editor.hold",
    "editor.marquee",
    "editor.bar",
    "editor.button",
    "editor.lane",
    "editor.ruler",
    "editor.tick",
    "editor.marker",
    "editor.strip",
];

/// The golden session's song runs this long: the overview frames it all.
const SONG: Span = Span { from: 0.0, to: 96.0 };

/// Every shot, in the order a gallery shows them.
pub const SHOTS: &[Shot] = &[
    Shot {
        name: "arrangement.overview",
        title: "Arrangement",
        about: "The whole song: folders three deep, every clip colour, sections, markers, tempo and meter changes, the edit cursor, a time selection and the playhead.",
        view: View::Arrangement,
        size: DESKTOP,
        frame: Frame {
            time: Some(SONG),
            ..Frame::OPENING
        },
        tokens: &[INK, CHROME, LANES, ITEMS, PANEL, PAGE_TYPE, CLIPS, &["mute", "solo", "rec", "pan"]],
        parts: &[&["tcp.row", "controls"], CONTROLS, ARRANGEMENT_PAGES],
    },
    Shot {
        name: "arrangement.track-states",
        title: "Track states",
        about: "One track per state: muted, soloed, solo-safe, armed, monitoring on and auto, polarity flipped, FX bypassed and missing, selected, several selected, a focused track, and a track with no colour.",
        view: View::Arrangement,
        size: DESKTOP,
        frame: Frame {
            time: Some(Span { from: 0.0, to: 32.0 }),
            first: Some("States"),
            zoom_y: 1.0,
            ..Frame::OPENING
        },
        tokens: &[INK, PANEL, &["mute", "solo", "rec", "pan", "combo"]],
        parts: &[&["tcp.row"], CONTROLS],
    },
    Shot {
        name: "arrangement.clips",
        title: "Clips",
        about: "Audio drawn from synthesized waveforms (a kick, a tone, noise, silence, a clipped bus) and MIDI notes; clips selected, muted, locked, faded, crossfaded, overlapping, on take lanes, and past both edges of the view.",
        view: View::Arrangement,
        size: DESKTOP,
        frame: Frame {
            time: Some(Span { from: 4.0, to: 36.0 }),
            first: Some("Clips"),
            zoom_y: 1.4,
            ..Frame::OPENING
        },
        tokens: &[INK, LANES, CLIPS, &["selected"]],
        parts: &[&["tcp.row"], ITEM_PAGES],
    },
    Shot {
        name: "arrangement.ruler-tempo",
        title: "Ruler and tempo",
        about: "The ruler close up across the tempo and meter changes (4/4, 7/8, 3/4), the sections of every colour and the markers above them.",
        view: View::Arrangement,
        size: DESKTOP,
        frame: Frame {
            time: Some(Span { from: 28.0, to: 60.0 }),
            ..Frame::OPENING
        },
        tokens: &[INK, LANES],
        parts: &[RULER_PAGES],
    },
    Shot {
        name: "arrangement.automation",
        title: "Automation",
        about: "Volume, pan, mute and a plugin parameter, each in its mode, with points of every shape.",
        view: View::Arrangement,
        size: DESKTOP,
        frame: Frame {
            time: Some(Span { from: 0.0, to: 32.0 }),
            first: Some("Automation"),
            zoom_y: 1.0,
            ..Frame::OPENING
        },
        tokens: &[INK, LANES, AUTOMATION, &["surface.sunken", "tcp.column"]],
        parts: &[&[
            "tcp.row",
            "tcp.envelope",
            "lane.envelope",
            "envelope.point",
            "automation.item",
            "tool.multi.zone",
        ]],
    },
    Shot {
        name: "arrangement.comping",
        title: "Comping",
        about: "A vocal's takes in its comping lanes: the takes, the comp the track plays, and a swipe being drawn across a take.",
        view: View::Arrangement,
        size: DESKTOP,
        frame: Frame {
            time: Some(Span { from: 0.0, to: 32.0 }),
            first: Some("Vocal"),
            zoom_y: 1.5,
            ..Frame::OPENING
        },
        tokens: &[INK, LANES, COMPING],
        parts: &[&["tcp.row", "lane.take", "comp.area"]],
    },
    Shot {
        name: "tcp.closeup",
        title: "Track panel",
        about: "A few rows of the track panel tall enough to read every control: names, numbers, the folder buttons, the controls a row places, a long name cut short.",
        view: View::Arrangement,
        size: CLOSEUP,
        frame: Frame {
            time: Some(Span { from: 0.0, to: 16.0 }),
            first: Some("States"),
            zoom_y: 2.5,
            ..Frame::OPENING
        },
        tokens: &[INK, PANEL, PANEL_INK, PAGE_TYPE, &["mute", "solo", "rec", "pan"]],
        parts: &[&["tcp.row", "controls"], CONTROLS],
    },
    Shot {
        name: "mixer.overview",
        title: "Mixer",
        about: "Every strip of the song with its rails: folders nested and stepped, the busses and the master with its FX, faders across their range, pans hard left, centre and right.",
        view: View::Mixer,
        size: DESKTOP,
        frame: Frame::OPENING,
        tokens: &[
            INK,
            STRIP,
            RACK,
            PAGE_TYPE,
            &[
                "surface.raised",
                "surface.sunken",
                "border",
                "hardware",
                "hardware.edge",
                "hardware.mark",
                "field",
                "selected",
                "tcp.tint",
                "tcp.column",
                "tint.strength",
            ],
        ],
        parts: &[
            &["mcp.strip", "mcp.step", "mcp.rackback", "rails", "rail.button", "controls"],
            CONTROLS,
        ],
    },
    Shot {
        name: "mixer.strip-states",
        title: "Strip states",
        about: "The strips of the state tracks: muted, soloed, armed, monitoring, polarity, FX bypassed and missing, sends and receives, selected.",
        view: View::Mixer,
        size: DESKTOP,
        frame: Frame {
            first: Some("States"),
            ..Frame::OPENING
        },
        tokens: &[INK, STRIP, STRIP_BODY, &["selected", "hardware", "hardware.mark"]],
        parts: &[&["mcp.strip"], CONTROLS],
    },
    Shot {
        name: "mixer.inserts-signal",
        title: "Inserts and Signal",
        about: "The Tone rack's units on the kit, and a Signal FX open block by block beside one shut, with a block bypassed, one in error and one unavailable.",
        view: View::Mixer,
        size: DESKTOP,
        frame: Frame {
            first: Some("Kick"),
            ..Frame::OPENING
        },
        tokens: &[INK, RACK, &["meter.safe", "meter.warn", "hardware"]],
        parts: &[&[
            "mcp.strip",
            "mcp.rackback",
            "rack.unit",
            "rack.rail",
            "rack.phase",
            "rack.column",
            "rack.add",
            "rack.row",
            "rack.originals",
            "rack.landing",
        ]],
    },
    Shot {
        name: "mixer.meters",
        title: "Meters",
        about: "Meters frozen at chosen levels: quiet, near 0 dB, over, clipped, with their peak holds.",
        view: View::Mixer,
        size: CLOSEUP,
        frame: Frame {
            first: Some("Meters"),
            ..Frame::OPENING
        },
        tokens: &[INK, &["meter.safe", "meter.warn", "meter.danger", "meter.well"]],
        parts: &[&["mcp.strip", "volume"]],
    },
    Shot {
        name: "fx.phases",
        title: "FX phases",
        about: "The FX view on the snare: each mix phase's header and its macros.",
        view: View::Fx,
        size: DESKTOP,
        frame: Frame {
            first: Some("Snare"),
            ..Frame::OPENING
        },
        tokens: &[INK, &["surface.raised", "hardware", "hardware.mark"]],
        parts: &[&["fx.phase", "fx.macro"]],
    },
    Shot {
        name: "editor.drums",
        title: "Drum lanes",
        about: "The drum groove on the kit's lanes, every piece in its colour: accents and ghost notes, a flam, a tom fill, bar 2's snares selected, velocities in the strip and the song's markers on the ruler.",
        view: View::Drums,
        size: DESKTOP,
        frame: Frame {
            first: Some("Drum MIDI"),
            ..Frame::OPENING
        },
        tokens: &[EDITOR, KIT, &["editor.row_a", "editor.row_b", "editor.gold"]],
        parts: &[EDITOR_PAGES, &["editor.keygroup"]],
    },
    Shot {
        name: "editor.piano",
        title: "Piano roll",
        about: "The melody on a piano roll: notes from C1 to C7, every pitch class in its colour, velocities from soft to hard, triplets on a triplet grid, a held chord selected, a razor area, the keyboard with a line at every C.",
        view: View::Piano,
        size: DESKTOP,
        frame: Frame {
            first: Some("Melody"),
            ..Frame::OPENING
        },
        tokens: &[
            EDITOR,
            PITCHES,
            &[
                "editor.row_a",
                "editor.row_b",
                "editor.key_white",
                "editor.key_black",
                "editor.key_label",
                "editor.octave_line",
                "editor.razor",
                "editor.gold",
            ],
        ],
        parts: &[EDITOR_PAGES, &["editor.keys", "editor.key"]],
    },
    Shot {
        name: "editor.cc",
        title: "Controller lanes",
        about: "The melody's controller lanes opened out: the mod wheel, expression and the sustain pedal, and the strip on velocity.",
        view: View::Controllers,
        size: DESKTOP,
        frame: Frame {
            first: Some("Melody"),
            ..Frame::OPENING
        },
        tokens: &[EDITOR, CC_HUES, &["editor.row_a", "editor.row_b"]],
        parts: &[&[
            "editor.strip",
            "editor.lane",
            "editor.ruler",
            "editor.tick",
            "editor.bar",
            "editor.button",
        ]],
    },
    Shot {
        name: "editor.vocal",
        title: "Sung take",
        about: "The editor on a sung take: its waveform behind the notes, a note selected with its drag handles, a long note cut into zones.",
        view: View::Vocal,
        size: DESKTOP,
        frame: Frame::OPENING,
        tokens: &[EDITOR, &["editor.reference", "editor.handle", "editor.zone"]],
        parts: &[&["editor.bar", "editor.ruler", "editor.strip"]],
    },
    Shot {
        name: "editor.stack",
        title: "Stacked lanes",
        about: "A tracked kit in the editor's stacked lanes, mic by mic, each lane's waveform under its hits.",
        view: View::Stack,
        size: DESKTOP,
        frame: Frame::OPENING,
        tokens: &[EDITOR, BAND_HUES, &["editor.peaks"]],
        parts: &[&["editor.lane", "editor.bar"]],
    },
    Shot {
        name: "editor.menu",
        title: "Editor menu",
        about: "The editor's context menu, open over the groove, the pointer on an item.",
        view: View::Drums,
        size: CLOSEUP,
        frame: Frame {
            first: Some("Drum MIDI"),
            overlay: Overlay::Menu,
            ..Frame::OPENING
        },
        tokens: &[&["editor.panel", "editor.text", "editor.text_dim", "editor.control_hover"]],
        parts: &[&["editor.menu", "editor.menuitem"]],
    },
    Shot {
        name: "mixer.live",
        title: "Live strips",
        about: "The mixer's live (performance) strips, the short band a pack draws when it sets `strip.live`.",
        view: View::Mixer,
        size: DESKTOP,
        frame: Frame {
            strips: Strips::Live,
            ..Frame::OPENING
        },
        tokens: &[INK, &["strip.live", "mute", "solo", "meter.safe", "meter.warn"]],
        parts: &[&["mcp.strip"]],
    },
    Shot {
        name: "arrangement.overview.phone",
        title: "Arrangement, phone",
        about: "The arrangement at a phone's width.",
        view: View::Arrangement,
        size: PHONE,
        frame: Frame {
            time: Some(Span { from: 0.0, to: 16.0 }),
            ..Frame::OPENING
        },
        tokens: &[INK, LANES, PANEL],
        parts: &[&["tcp.row"]],
    },
    Shot {
        name: "mixer.overview.phone",
        title: "Mixer, phone",
        about: "The mixer at a phone's width.",
        view: View::Mixer,
        size: PHONE,
        frame: Frame::OPENING,
        tokens: &[INK, STRIP],
        parts: &[&["mcp.strip", "mcp.overview", "rails"]],
    },
    Shot {
        name: "editor.drums.phone",
        title: "Drum lanes, phone",
        about: "The drum lanes at a phone's width.",
        view: View::Drums,
        size: PHONE,
        frame: Frame {
            first: Some("Drum MIDI"),
            ..Frame::OPENING
        },
        tokens: &[EDITOR, KIT, FAMILY_HUES],
        parts: &[&["editor.keygroup", "editor.lane", "editor.strip"]],
    },
    Shot {
        name: "editor.piano.phone",
        title: "Piano roll, phone",
        about: "The piano roll at a phone's width.",
        view: View::Piano,
        size: PHONE,
        frame: Frame {
            first: Some("Melody"),
            ..Frame::OPENING
        },
        tokens: &[EDITOR, STRING_HUES, &["editor.key_white", "editor.key_black"]],
        parts: &[&["editor.keys", "editor.key", "editor.lane"]],
    },
    Shot {
        name: "editor.cc.phone",
        title: "Controller lanes, phone",
        about: "The controller lanes at a phone's width.",
        view: View::Controllers,
        size: PHONE,
        frame: Frame {
            first: Some("Melody"),
            ..Frame::OPENING
        },
        tokens: &[EDITOR],
        parts: &[&["editor.strip", "editor.lane"]],
    },
    Shot {
        name: "transport.bar",
        title: "Transport and progress",
        about: "The transport bar playing, with record armed, and under it the song's progress bar: its sections, what has played and the playhead.",
        view: View::Transport,
        size: Size { width: 1280, height: 160 },
        frame: Frame::OPENING,
        tokens: &[INK, TRANSPORT],
        parts: &[],
    },
    Shot {
        name: "arrangement.people",
        title: "Three people, their selections",
        about: "The golden session with others in it: Sam's time selection, razor area, selected track, edit cursor and pointer holding the razor; Ana copying the bass intro onto the keys, the copy on its way; Carter's selected take, and the bass he's dragging to under the keys, idle. Each in their colour, drawn by the pack's presence pages.",
        view: View::Arrangement,
        size: DESKTOP,
        frame: Frame {
            people: People::Three,
            ..Frame::OPENING
        },
        tokens: &[INK, LANES],
        parts: &[&[
            "selection.time",
            "razor",
            "cursor.edit",
            "cursor.other",
            "selection.item",
            "selection.track",
            "drag.ghost",
            "drag.tracks",
        ]],
    },
];

/// The spec's names no shot can show, each with the reason.
pub const UNSHOWN: &[(&str, &str)] = &[
    (
        "selection.along",
        "the items a group or a kit takes along with your selection: the golden session has no item group; Studio's own test draws it",
    ),
    ("arrange.kick", "a shut drum folder's item: no gallery fixture has a kit folder yet"),
    (
        "arrange.snare",
        "a shut drum folder's item: no gallery fixture has a kit folder yet",
    ),
    ("arrange.toms", "a shut drum folder's item: no gallery fixture has a kit folder yet"),
    (
        "editor.note.other",
        "another person's: the gallery's shots have one person in them; midi-editor-view's `anothers_selected_notes_wear_their_colour` draws it (#1137)",
    ),
    (
        "presence.tag",
        "another person's: the gallery's shots have one person in them; mixer-view and lighting-item-view draw it in their tests (#1137)",
    ),
    (
        "editor.pointer",
        "another person's: the gallery's shots have one person in them, until its people shot (#1137)",
    ),
    (
        "editor.dial",
        "a panel's, open under the tool bar: every gallery shot has none open; drawn in the showcase's clips of the panels (#840)",
    ),
    (
        "editor.cursor.edit",
        "there once a key has moved it: no gallery shot has; drawn in the showcase's clips of the keys (#848)",
    ),
    ("editor.swatch", NAMED),
    ("editor.row.named", NAMED),
    ("editor.row.group", NAMED),
    ("editor.note.hit", NAMED),
    (
        "editor.note.density",
        "far out in a long item: a gallery shot is of four bars; drawn in the showcase's clip of 100,000 notes (#899)",
    ),
    ("editor.itemlist", SEVERAL),
    ("editor.item.bounds", SEVERAL),
    ("editor.band.chords", SEVERAL),
    ("editor.band.markers", SEVERAL),
    ("editor.staff", STAFF),
    ("editor.staff.head", STAFF),
    (
        "editor.trail",
        "where a tool is being dragged: a gallery shot is still; drawn in the showcase's clips of the tools (#840)",
    ),
    (
        "editor.empty",
        "the editor with no MIDI item to edit: every gallery shot has one open; drawn and checked by midi-editor-view's `no_midi_item_is_a_page_too` (#834)",
    ),
    (
        "strip.touch",
        "a switch, not a look: it says the pack draws the touch strip, which only a touchscreen's mixer lays out (a touch-scaled window, which the gallery's still frames are not)",
    ),
    ("lane.name", PHONE_PAGE),
    ("cursor.play.knob", PHONE_PAGE),
    (
        "item.score",
        "a MIDI item engraved once zoomed in: the gallery's arrangement shots are zoomed out; the showcase's orchestra shot shows it (#1139)",
    ),
    ("notation.paper", ENGRAVED),
    ("notation.selection", ENGRAVED),
    ("notation.caret", ENGRAVED),
    ("notation.typing", ENGRAVED),
    ("notation.playing", ENGRAVED),
    ("notation.beat", ENGRAVED),
    ("notation.cursor", ENGRAVED),
    ("notation.status", ENGRAVED),
    ("setlist.bar", SETLIST),
    ("setlist.song", SETLIST),
    ("setlist.step", SETLIST),
    ("setlist.switcher", SETLIST),
    ("setlist.navigator", SETLIST),
    ("setlist.rule", SETLIST),
    ("setlist.nav.bar", SETLIST),
    ("setlist.nav.edge", SETLIST),
    ("setlist.menu.row", SETLIST),
    ("home.ground", HOME),
    ("home.title", HOME),
    ("home.button", HOME),
    ("home.heading", HOME),
    ("home.card", HOME),
    ("home.empty", HOME),
    ("home.row", HOME),
    ("place.rail", HOME),
    ("place.item", HOME),
    ("home.place", HOME),
    ("home.icon", HOME),
    ("home.round", HOME),
    ("home.hero", HOME),
    ("home.pill", HOME),
    ("home.tab", HOME),
    ("home.songhead", HOME),
    ("home.segment", HOME),
    ("home.sheet", HOME),
    ("home.scrim", HOME),
];

/// Why the staff over the roll isn't in a gallery shot.
const STAFF: &str =
    "off until it's asked for: the gallery's editor shots are of the roll; drawn and pressed by midi-editor-view's staff tests (#851)";
/// Why the MIDI editor's named rows aren't in a gallery shot.
const SEVERAL: &str = "with several items open, or a song with chords and markers: the gallery's editor shots have one item and neither; drawn in the showcase's clips (#842)";
const NAMED: &str = "a track whose notes have names: no gallery fixture has any; drawn in the showcase's clips of the rows (#843)";

/// Why Home's pages aren't in this gallery.
const HOME: &str = "Home is its own place, not a view of the golden session: `home-view`'s own tests draw every page, and the showcase's Home shots show it";

/// Why the setlist bar's pages aren't in a gallery shot.
const SETLIST: &str = "the setlist shows only with a setlist open (in the window's title bar, and its navigator): the gallery's shots are of the golden session alone; `setlist-bar`'s own tests draw it";

/// Why what only a phone's arrangement draws is not in this gallery.
const PHONE_PAGE: &str = "drawn where an arrangement has no track panel, a phone's page: the gallery's shots all have one; `arrangement-canvas`'s own tests draw it";

/// Why the engraved page's parts are not in this gallery.
const ENGRAVED: &str = "drawn by the engraved page (notation-view), which this gallery's views don't host: the showcase's chart shots show them (`just shot Chart`)";

/// Every spec name (token or part) that no shot shows and [`UNSHOWN`] does
/// not explain.
#[must_use]
pub fn uncovered() -> Vec<&'static str> {
    spec::TOKENS
        .iter()
        .map(|t| t.name)
        .chain(spec::PARTS.iter().map(|p| p.name))
        .filter(|name| !SHOTS.iter().any(|s| s.shows(name)))
        .filter(|name| !UNSHOWN.iter().any(|(n, _)| n == name))
        .collect()
}

/// A picture's path in a gallery: `<theme>/<shot>.png`.
#[must_use]
pub fn image_path(theme: &str, shot: &str) -> String {
    format!("{theme}/{shot}.png")
}

/// One theme of a pack, as a gallery page lists it.
#[derive(Clone, Copy, Debug)]
pub struct Pictured<'a> {
    pub name: &'a str,
    pub title: &'a str,
}

/// The gallery's page (`gallery/README.md`): for each theme, a table of the
/// shots with their pictures, linked relative to the page. The same pack
/// and shots always write the same page.
#[must_use]
pub fn readme(pack_title: &str, themes: &[Pictured<'_>], shots: &[&Shot]) -> String {
    use std::fmt::Write as _;

    let mut out = String::new();
    let _ = writeln!(out, "# {pack_title}: gallery\n");
    let _ = writeln!(
        out,
        "Every shot of the daw-theme gallery (spec {}, golden session {SESSION}), \
         rendered by `daw-view-tools gallery`. Generated: render it again rather \
         than editing it.\n",
        spec::VERSION
    );
    for theme in themes {
        let _ = writeln!(out, "## {} (`{}`)\n", theme.title, theme.name);
        let _ = writeln!(out, "| Shot | What it shows | Picture |");
        let _ = writeln!(out, "| --- | --- | --- |");
        for shot in shots {
            let path = image_path(theme.name, shot.name);
            let _ = writeln!(
                out,
                "| **{}**<br>`{}`<br>{}×{} | {} | [![{}]({path})]({path}) |",
                shot.title, shot.name, shot.size.width, shot.size.height, shot.about, shot.title,
            );
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_spec_token_and_part_is_shown_or_explained() {
        assert_eq!(
            uncovered(),
            Vec::<&str>::new(),
            "these spec names appear in no shot and are not in UNSHOWN"
        );
    }

    /// The editor is a full part of the gallery: every `editor.*` token and
    /// every editor page is in a shot, none of them explained away.
    #[test]
    fn the_editor_is_covered_in_full() {
        let tokens = spec::TOKENS.iter().map(|t| t.name).filter(|n| n.starts_with("editor."));
        // Presence pages (they bind the person) are shown by the people
        // shot, not the editor's (#1137).
        // The editor with nothing open, a panel's dials and a dragged
        // tool's trail are no shot's: UNSHOWN says why.
        let all: Vec<&str> = spec::PARTS
            .iter()
            .filter(|p| p.name.starts_with("editor.") && !p.fields.contains(&"person.name"))
            .map(|p| p.name)
            .collect();
        assert_eq!(all.len(), 33, "the spec's editor pages");
        let unshown = |name: &&str| UNSHOWN.iter().any(|(page, _)| page == name);
        let pages: Vec<&str> = all.into_iter().filter(|name| !unshown(name)).collect();
        for name in tokens.chain(pages) {
            assert!(SHOTS.iter().any(|s| s.shows(name)), "`{name}` is in no shot");
        }
    }

    #[test]
    fn every_name_a_shot_lists_is_in_the_spec() {
        for shot in SHOTS {
            for t in shot.tokens() {
                assert!(spec::token(t).is_some(), "{}: token `{t}`", shot.name);
            }
            for p in shot.parts() {
                assert!(spec::part(p).is_some(), "{}: part `{p}`", shot.name);
            }
        }
    }

    #[test]
    fn an_unshown_name_is_in_the_spec_and_in_no_shot() {
        for (name, why) in UNSHOWN {
            assert!(
                spec::token(name).is_some() || spec::part(name).is_some(),
                "`{name}` is not in the spec"
            );
            assert!(!why.is_empty(), "`{name}` has no reason");
            assert!(
                !SHOTS.iter().any(|s| s.shows(name)),
                "`{name}` is shown by a shot and also listed unshown"
            );
        }
    }

    #[test]
    fn shot_names_are_unique_and_say_their_view() {
        let mut seen = std::collections::BTreeSet::new();
        for shot in SHOTS {
            assert!(seen.insert(shot.name), "{} twice", shot.name);
            assert!(shot.name.split('.').count() >= 2, "{}: `<view>.<subject>`", shot.name);
            if shot.name.rsplit('.').next() == Some("phone") {
                assert_eq!(shot.size, PHONE, "{}", shot.name);
            }
        }
    }

    #[test]
    fn the_main_shots_have_a_phone_version() {
        for main in [
            "arrangement.overview",
            "mixer.overview",
            "editor.drums",
            "editor.piano",
            "editor.cc",
        ] {
            assert!(Shot::named(main).is_some(), "{main}");
            assert!(Shot::named(&format!("{main}.phone")).is_some(), "{main}.phone");
        }
    }

    #[test]
    fn a_frame_fits_its_span() {
        for shot in SHOTS {
            if let Some(span) = shot.frame.time {
                assert!(span.to > span.from, "{}", shot.name);
            }
            assert!(shot.frame.zoom_y > 0.0, "{}", shot.name);
        }
    }

    #[test]
    fn the_page_lists_every_shot_for_every_theme() {
        let shots: Vec<&Shot> = SHOTS.iter().collect();
        let themes = [
            Pictured {
                name: "dark",
                title: "Dark",
            },
            Pictured {
                name: "light",
                title: "Light",
            },
        ];
        let page = readme("Test", &themes, &shots);
        for t in &themes {
            for s in &shots {
                assert!(page.contains(&image_path(t.name, s.name)), "{} {}", t.name, s.name);
            }
        }
        assert_eq!(page, readme("Test", &themes, &shots), "the page is the same twice");
    }
}
