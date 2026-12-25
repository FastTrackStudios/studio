//! Ignition's Console, the owner's main phone page (the "Console"
//! direction, 2026-12-09): what it shows and what each press on it asks of
//! the busk, as plain functions so every gesture is tested without a
//! screen. The page itself is `launcher-view`'s `pages::console`.
//!
//! - **Live · Queued · Blind**, one badge held to change: Live lands every
//!   state press now; Queued and Blind keep them for GO (Blind also stops
//!   the stage view following the room).
//! - **Six executors** (Hit, Fill, Build, Stop Groove, Stop, Ending): a
//!   press fires the FX shown on it, letting go ends it unless it's
//!   latched; a press on a latched, running one ends it. The sliders key
//!   opens its controls in the panel without firing; firing never changes
//!   which panel is open.
//! - **The energy fader** drags relatively (it never jumps to the finger),
//!   below the look's first step it fades the look from dark.

use crate::busk::{Busk, BuskPress, Change, Crossfade, GoMode, Hold, View};
use crate::live_fx::{FxItem, FxKind, Tagged};

/// The badge's words for `view`.
#[must_use]
pub fn badge(view: View) -> &'static str {
    match view {
        View::Live => "LIVE",
        View::Queued => "QUEUED",
        View::Blind => "BLIND",
    }
}

/// What a hold on the badge does: Live → Queued → Blind → Live, each with
/// when its state presses land. Back to Live, what waits is forgotten.
#[must_use]
pub fn badge_held(view: View) -> Vec<BuskPress> {
    let next = match view {
        View::Live => View::Queued,
        View::Queued => View::Blind,
        View::Blind => View::Live,
    };
    let mut out = vec![BuskPress::View(next), BuskPress::SetGoMode(go_mode_of(next))];
    if next == View::Live {
        out.insert(0, BuskPress::ClearPending);
    }
    out
}

/// When state presses land in `view`: at once Live, on GO otherwise.
#[must_use]
pub fn go_mode_of(view: View) -> GoMode {
    if view == View::Live { GoMode::Immediate } else { GoMode::Queued }
}

/// What the stage flash says the badge now does.
#[must_use]
pub fn badge_words(view: View) -> &'static str {
    match view {
        View::Live => "Live: changes go out now",
        View::Queued => "Queued: changes wait for GO",
        View::Blind => "Blind: preview only, rig untouched",
    }
}

/// The six executors, in the grid's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Action {
    Hit,
    Fill,
    Build,
    Groove,
    Stop,
    Ending,
}

impl Action {
    pub const ALL: [Action; 6] = [
        Action::Hit,
        Action::Fill,
        Action::Build,
        Action::Groove,
        Action::Stop,
        Action::Ending,
    ];

    /// Its name on the executor (`\n` where it breaks).
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Action::Hit => "Hit",
            Action::Fill => "Fill",
            Action::Build => "Build",
            Action::Groove => "Stop\nGroove",
            Action::Stop => "Stop",
            Action::Ending => "Ending",
        }
    }

    /// Its name in the panel's head and the flash.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Action::Hit => "HIT",
            Action::Fill => "FILL",
            Action::Build => "BUILD",
            Action::Groove => "STOP GROOVE",
            Action::Stop => "STOP",
            Action::Ending => "ENDING",
        }
    }

    /// Its class: its colour.
    #[must_use]
    pub fn class(self) -> &'static str {
        match self {
            Action::Hit => "hit",
            Action::Fill => "fill",
            Action::Build => "build",
            Action::Groove => "groove",
            Action::Stop => "stopa",
            Action::Ending => "ending",
        }
    }

    /// The FX it picks from (the ending: its swell); none: Stop Groove
    /// plays no effect, it freezes the stage.
    #[must_use]
    pub fn kind(self) -> Option<FxKind> {
        match self {
            Action::Hit => Some(FxKind::Hit),
            Action::Fill => Some(FxKind::Fill),
            Action::Build => Some(FxKind::Build),
            Action::Groove => None,
            Action::Stop => Some(FxKind::Stop),
            Action::Ending => Some(FxKind::Swell),
        }
    }

    /// Whether it runs on `busk` now.
    #[must_use]
    pub fn running(self, busk: &Busk) -> bool {
        match self {
            Action::Hit => busk.hit.is_some(),
            Action::Fill => busk.fill.is_some(),
            Action::Build => busk.build.is_some(),
            Action::Groove => busk.groove.is_some(),
            Action::Stop => busk.stop.is_some(),
            Action::Ending => busk.ending.is_some(),
        }
    }

    /// What it plays now: the running one's.
    #[must_use]
    pub fn playing(self, busk: &Busk) -> Option<String> {
        let item = match self {
            Action::Hit => busk.hit.as_ref(),
            Action::Fill => busk.fill.as_ref(),
            Action::Build => busk.build.as_ref().map(|b| &b.item),
            Action::Groove => None,
            Action::Stop => busk.stop.as_ref(),
            Action::Ending => busk.ending.as_ref().and_then(|e| e.swell.as_ref()),
        };
        item.map(|item| item.name().to_owned())
    }
}

/// The settings of each action's controls the busk doesn't keep itself.
#[derive(Debug, Clone, PartialEq)]
pub struct Controls {
    /// FILL: the energy the look lands at when the fill is let go.
    pub fill_after: f32,
    /// BUILD: its strength before it fires (the fader once it does).
    pub build: f32,
    /// STOP: the level the stage settles at; the drop.
    pub settle: f32,
    pub drop: &'static str,
    /// STOP GROOVE: what it settles to.
    pub groove_settle: &'static str,
    /// ENDING: the swell's size before it fires; the crash on letting go.
    pub swell: f32,
    pub crash: bool,
}

impl Default for Controls {
    fn default() -> Self {
        Controls {
            fill_after: 0.85,
            build: 0.8,
            settle: 0.15,
            drop: "Snap",
            groove_settle: "Low",
            swell: 0.7,
            crash: true,
        }
    }
}

/// BUILD's lengths: by hand (Ride), or bars.
pub const BARS: [(&str, Option<f32>); 6] = [
    ("Ride", None),
    ("1", Some(1.0)),
    ("2", Some(2.0)),
    ("4", Some(4.0)),
    ("8", Some(8.0)),
    ("16", Some(16.0)),
];
/// STOP GROOVE's settles.
pub const SETTLES: [&str; 3] = ["Dark", "Low", "Hold"];
/// STOP's drops.
pub const DROPS: [&str; 2] = ["Snap", "Fade"];
/// ENDING's crash.
pub const CRASH: [&str; 2] = ["Off", "On"];

/// STOP GROOVE's ring (0 to 1 on its bar) as the beats it falls by two
/// thirds in: ½ to 8, 2 in the middle.
#[must_use]
pub fn ring_beats(ring: f32) -> f64 {
    2.0 * 4f64.powf(f64::from(ring.clamp(0.0, 1.0)) * 2.0 - 1.0)
}

/// The ring a number of beats shows.
#[must_use]
pub fn ring_of(beats: f64) -> f32 {
    (((beats / 2.0).log(4.0) + 1.0) / 2.0).clamp(0.0, 1.0) as f32
}

/// The FX `action` fires next: the one picked by hand, else the next of
/// `palette` (`live_fx::next_fx`).
#[must_use]
pub fn next_of(busk: &Busk, palette: &[Tagged], picked: Option<&FxItem>, kind: FxKind, now: f64) -> Option<Tagged> {
    if let Some(item) = picked {
        return palette.iter().find(|each| each.item == *item).cloned().or_else(|| {
            Some(Tagged {
                item: item.clone(),
                tags: Vec::new(),
            })
        });
    }
    crate::live_fx::next_fx(busk, kind, palette, now)
}

/// The picker's step: the item `by` places on from `shown` in `palette`.
#[must_use]
pub fn stepped(palette: &[Tagged], shown: Option<&FxItem>, by: isize) -> Option<FxItem> {
    if palette.is_empty() {
        return None;
    }
    let len = palette.len() as isize;
    let at = shown
        .and_then(|item| palette.iter().position(|each| each.item == *item))
        .map_or(if by > 0 { -1 } else { 0 }, |at| at as isize);
    Some(palette[((at + by) % len + len) as usize % palette.len()].item.clone())
}

/// What the picker's tag says: running, chosen by hand, or random.
#[must_use]
pub fn tag_of(running: bool, picked: bool) -> (&'static str, &'static str) {
    if running {
        ("running", "RUNNING")
    } else if picked {
        ("chosen", "CHOSEN")
    } else {
        ("", "RANDOM")
    }
}

/// What an executor's key says it fires next: `next`, marked with where it
/// comes from (`source`, the resolution's word: empty for the look's own,
/// `Generic` or `Mine` for a generic action) unless it's running; with
/// nothing next, the source alone.
#[must_use]
pub fn sourced(source: &str, next: Option<String>, running: bool) -> Option<String> {
    match (next, source.is_empty() || running) {
        (Some(next), true) => Some(next),
        (Some(next), false) => Some(format!("{source} · {next}")),
        (None, _) => (!source.is_empty()).then(|| source.to_owned()),
    }
}

/// What a press on an executor does, as presses on the busk: `down` its
/// finger down (or a press on it latched and running, which ends it).
/// `next` is the FX shown on it; `crash` the ending's final hit.
#[must_use]
pub fn fire(
    action: Action,
    busk: &Busk,
    next: Option<Tagged>,
    controls: &Controls,
    crash: Option<Tagged>,
    audition: &[Tagged],
    at: f64,
) -> Vec<BuskPress> {
    match action {
        Action::Hit if busk.view == View::Blind => vec![BuskPress::Audition {
            palette: audition.to_vec(),
        }],
        Action::Hit => next.map(|item| vec![BuskPress::Hit { item: Some(item), at }]).unwrap_or_default(),
        Action::Fill => next.map(|item| vec![BuskPress::Fill(Some(item.item))]).unwrap_or_default(),
        Action::Build => next
            .map(|item| {
                let mut out = vec![BuskPress::Build { item: item.item, at }];
                if busk.build_length.is_none() {
                    out.push(BuskPress::BuildFader(controls.build));
                }
                out
            })
            .unwrap_or_default(),
        Action::Groove => vec![BuskPress::Groove { down: true, at }],
        Action::Stop => next.map(|item| vec![BuskPress::Stop { item: Some(item), at }]).unwrap_or_default(),
        Action::Ending => {
            let mut out = vec![BuskPress::EndingDown {
                swell: next.map(|t| t.item),
                final_hit: crash.filter(|_| controls.crash),
                at,
            }];
            out.push(BuskPress::Swell(controls.swell));
            out
        }
    }
}

/// What letting go of an executor (or a press ending a latched one) does.
#[must_use]
pub fn release(action: Action, busk: &Busk, controls: &Controls, crash: Option<Tagged>, at: f64) -> Vec<BuskPress> {
    match action {
        // One that went down before the desk went blind is let go all the same.
        Action::Hit if busk.view == View::Blind && busk.hit.is_none() => Vec::new(),
        Action::Hit => vec![BuskPress::Hit { item: None, at }],
        // The look lands at the energy set for after the fill.
        Action::Fill => vec![BuskPress::Fill(None), BuskPress::Land(vec![Change::Energy(controls.fill_after)])],
        Action::Build => vec![BuskPress::BuildEnd],
        Action::Groove => vec![BuskPress::Groove { down: false, at }],
        Action::Stop => vec![BuskPress::Stop { item: None, at }],
        Action::Ending => vec![BuskPress::EndingUp {
            final_hit: crash.filter(|_| controls.crash),
            at,
        }],
    }
}

/// The energy fader: the look's steps (name, place 0 to 1); with none, the
/// desk's levels evenly.
#[derive(Debug, Clone, PartialEq)]
pub struct Steps(pub Vec<(String, f32)>);

impl Steps {
    /// Where the fade from dark ends: the first step.
    #[must_use]
    pub fn fade(&self) -> f32 {
        self.0.iter().map(|(_, at)| *at).fold(f32::INFINITY, f32::min).clamp(0.0, 1.0)
    }

    /// The step at `energy`: none in the fade.
    #[must_use]
    pub fn current(&self, energy: f32) -> Option<usize> {
        if energy < self.fade() - 0.005 {
            return None;
        }
        self.0
            .iter()
            .enumerate()
            .min_by(|a, b| (a.1.1 - energy).abs().total_cmp(&(b.1.1 - energy).abs()))
            .map(|(n, _)| n)
    }

    /// What the fader reads: the step, or in the fade the first step and how
    /// much of it (`Glow 45%`).
    #[must_use]
    pub fn label(&self, energy: f32) -> String {
        let fade = self.fade();
        match self.current(energy) {
            Some(n) => self.0[n].0.clone(),
            None => {
                let first = self
                    .0
                    .iter()
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .map_or("", |(name, _)| name.as_str());
                format!("{first} {}%", if fade > 0.0 { (energy / fade * 100.0).round() } else { 100.0 })
            }
        }
    }
}

/// A relative drag on a fader `height` px tall: the value the drag from
/// `from` (at `y0`) to `y` makes.
#[must_use]
pub fn dragged(from: f32, y0: f64, y: f64, height: f64) -> f32 {
    (f64::from(from) - (y - y0) / height.max(1.0)).clamp(0.0, 1.0) as f32
}

/// The shortest track a measure is believed: shorter, it was taken before
/// the page was laid out (a size of 0).
pub const TRACK_MIN: f64 = 8.0;

/// A fader's track length for [`dragged`]: what was `measured`, unless it
/// was measured before layout (none, or under [`TRACK_MIN`]), then the
/// design's `fallback`. A track read as 0 made every pixel of a drag the
/// whole fader: it jumped between 0 and 100.
#[must_use]
pub fn track_length(measured: Option<f64>, fallback: f64) -> f64 {
    measured.filter(|length| *length >= TRACK_MIN).unwrap_or(fallback)
}

/// The holds' words, as the Console names them.
#[must_use]
pub fn hold_word(hold: Hold) -> &'static str {
    match hold {
        Hold::WalkIn => "Walk-in",
        Hold::BlueOut => "Blue Out",
        Hold::BlackOut => "Black Out",
    }
}

/// Each hold's colour (its LED and edge).
#[must_use]
pub fn hold_colour(hold: Hold) -> &'static str {
    match hold {
        Hold::WalkIn => "#ffcf8a",
        Hold::BlueOut => "#5b9dff",
        Hold::BlackOut => "#ffffff",
    }
}

/// How long a guarded press is held before it fires, ms: the badge, the
/// holds, Reset.
pub const BADGE_HOLD_MS: f64 = 500.0;
pub const HOLD_MS: f64 = 450.0;
pub const RESET_MS: f64 = 600.0;

/// The meters, and how each bar's beats group.
pub const METERS: [(&str, &[u8]); 4] = [("4/4", &[4]), ("3/4", &[3]), ("6/8", &[3, 3]), ("7/8", &[2, 2, 3])];

/// The meter `beats_a_bar` is (its place among [`METERS`]).
#[must_use]
pub fn meter_of(beats_a_bar: f64) -> usize {
    METERS
        .iter()
        .position(|(_, groups)| f64::from(groups.iter().sum::<u8>()) == beats_a_bar)
        .unwrap_or(0)
}

/// The beat of the bar at `now` (0 first), on `busk`'s tempo and meter.
#[must_use]
pub fn beat_in_bar(busk: &Busk, now: f64) -> usize {
    let origin = busk.beat.unwrap_or(0.0);
    let beats = (now - origin) / busk.beat_ms() * f64::from(busk.time.factor());
    let per = busk.beats_a_bar.max(1.0);
    (beats.floor().rem_euclid(per)) as usize
}

/// The masters page's faders: their names, ranges and where their centre
/// line is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MasterFader {
    Intensity,
    Size,
    Speed,
    Fade,
}

/// The fade times the Fade fader steps through, seconds.
pub const FADES: [f32; 5] = [0.0, 0.5, 1.0, 2.0, 4.0];

impl MasterFader {
    pub const ALL: [MasterFader; 4] = [MasterFader::Intensity, MasterFader::Size, MasterFader::Speed, MasterFader::Fade];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            MasterFader::Intensity => "Intensity offset",
            MasterFader::Size => "FX size",
            MasterFader::Speed => "FX speed",
            MasterFader::Fade => "Fade time",
        }
    }

    /// Its range on the fader, and its default (the centre line).
    #[must_use]
    pub fn range(self) -> (f32, f32, f32) {
        match self {
            MasterFader::Intensity => (-0.5, 0.5, 0.0),
            MasterFader::Size | MasterFader::Speed => (0.0, 2.0, 1.0),
            MasterFader::Fade => (0.0, 4.0, 2.0),
        }
    }

    /// Its value on `busk`, in its range.
    #[must_use]
    pub fn value(self, busk: &Busk) -> f32 {
        match self {
            MasterFader::Intensity => busk.masters.intensity - 1.0,
            MasterFader::Size => busk.masters.fx_size,
            MasterFader::Speed => busk.masters.fx_speed,
            MasterFader::Fade => {
                let seconds = busk.fade_seconds();
                FADES
                    .iter()
                    .enumerate()
                    .min_by(|a, b| (a.1 - seconds).abs().total_cmp(&(b.1 - seconds).abs()))
                    .map_or(0.0, |(n, _)| n as f32)
            }
        }
    }

    /// What it reads.
    #[must_use]
    pub fn reads(self, value: f32) -> String {
        match self {
            MasterFader::Intensity => format!("{}{}%", if value > 0.0 { "+" } else { "" }, (value * 100.0).round()),
            MasterFader::Size | MasterFader::Speed => format!("{}%", (value * 100.0).round()),
            MasterFader::Fade => format!("{}s", FADES[(value.round() as usize).min(FADES.len() - 1)]),
        }
    }

    /// The press `value` makes, and whether the engine took all of it (its
    /// grand master and FX size stop at 100%: above is "not yet").
    #[must_use]
    pub fn press(self, value: f32) -> (BuskPress, bool) {
        match self {
            MasterFader::Intensity => (
                BuskPress::Master(crate::busk::Master::Intensity, (1.0 + value).min(1.0)),
                value <= 0.0,
            ),
            MasterFader::Size => (BuskPress::Master(crate::busk::Master::FxSize, value.min(1.0)), value <= 1.0),
            MasterFader::Speed => (BuskPress::Master(crate::busk::Master::FxSpeed, value.max(0.25)), true),
            MasterFader::Fade => {
                let seconds = FADES[(value.round().max(0.0) as usize).min(FADES.len() - 1)];
                (
                    BuskPress::Crossfade(if seconds == 0.0 {
                        Crossfade::Snap
                    } else {
                        Crossfade::Seconds(seconds)
                    }),
                    true,
                )
            }
        }
    }
}

/// What the masters key says is off its default (the first two, then how
/// many more).
#[must_use]
pub fn masters_warning(busk: &Busk, cues: &str) -> String {
    let mut off = Vec::new();
    let m = busk.masters;
    if (m.intensity - 1.0).abs() > 0.005 {
        off.push(format!(
            "INT {}",
            MasterFader::Intensity.reads(m.intensity - 1.0).trim_end_matches('%')
        ));
    }
    if (m.fx_size - 1.0).abs() > 0.005 {
        off.push(format!("SIZE {}", (m.fx_size * 100.0).round()));
    }
    if (m.fx_speed - 1.0).abs() > 0.005 {
        off.push(format!("SPD {}", (m.fx_speed * 100.0).round()));
    }
    if busk.crossfade != Crossfade::Snap {
        off.push(format!("FADE {}", busk.crossfade.name()));
    }
    if cues != "all" {
        off.push(format!("CUES {}", cues.to_uppercase()));
    }
    let more = off.len().saturating_sub(2);
    let mut words = off.into_iter().take(2).collect::<Vec<_>>().join(" ");
    if more > 0 {
        words.push_str(&format!(" +{more}"));
    }
    words
}

/// What GO says: what waits for it, AUTO's next, or nothing.
#[must_use]
pub fn go_words(busk: &Busk, step_label: impl Fn(f32) -> String) -> (bool, String, String) {
    let n = busk.pending.count();
    if n > 0 {
        let p = &busk.pending;
        let mut parts = Vec::new();
        if let Some(Some(look)) = &p.look {
            parts.push(look.clone());
        }
        if let Some(energy) = p.energy {
            parts.push(step_label(energy));
        }
        if let Some(focus) = p.focus {
            parts.push(crate::busk::Focus::nearest(focus).name().to_owned());
        }
        if p.preset.is_some() || p.next_colours > 0 {
            parts.push("Colour".to_owned());
        }
        if p.leads.is_some() {
            parts.push("Lead".to_owned());
        }
        if p.back {
            parts.push("Back".to_owned());
        }
        if !p.desk.is_empty() {
            parts.push("Macros".to_owned());
        }
        return (
            true,
            format!("{n} change{} waiting", if n > 1 { "s" } else { "" }),
            parts.join(" · "),
        );
    }
    if busk.auto && busk.plan_mode {
        return (true, "Plan next".to_owned(), "Follows the song".to_owned());
    }
    if busk.auto {
        let next = busk
            .planner
            .next
            .as_ref()
            .map_or_else(|| "Picking…".to_owned(), |(look, _)| look.clone());
        return (true, "Improvise next".to_owned(), next);
    }
    (false, String::new(), "Nothing queued".to_owned())
}
