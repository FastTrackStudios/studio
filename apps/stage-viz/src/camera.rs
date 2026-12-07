//! Cameras: named presets, the ten favourite slots, setups, and cuts.
//!
//! A *preset* is a named eye/look-at/field-of-view for one venue, kept
//! in `data/venues/<venue>/cameras.json` beside the room it frames —
//! "Drum cam" is a place in *this* room, so it lives with the room and
//! not with a song. A venue with no file gets the three auto-framed
//! `ViewPreset`s as presets, so nothing here is required.
//!
//! Ten of them sit on the number keys, `1`–`9` then `0` for the tenth
//! (`r[viz.camera-favourites]`); a *setup* names N of them as the
//! cameras a cut list addresses (`r[viz.camera-setups]`); and a cue's
//! `commands` carry `camera <slot|preset> [in <beats>] [after <beats>]
//! [for <beats>]`, so the transport-synced cut is part of the song file
//! and there is no second timeline to keep in step
//! (`r[viz.camera-cuts]`).
//!
//! The Bevy half is one resource, [`ActiveCamera`], and one system that
//! writes the main camera's `Transform` and `Projection` from it every
//! frame. A dissolve is a linear tween on the song clock: it lands on
//! the beat the cue said, whatever the frame rate, and an export
//! (`r[viz.export]`) renders exactly the cut the studio showed.

use crate::num;
use crate::view::ViewPreset;
use bevy::camera::{OrthographicProjection, RenderTarget, ScalingMode};
use bevy::post_process::dof::DepthOfField;
use bevy::prelude::*;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The file a venue keeps its cameras in.
pub const FILE: &str = "cameras.json";

/// The names the shipped show vocabulary cuts between.
///
/// A song cuts to `Drums`, and a venue's file says where the drums are — the
/// same split the profile makes for roles (`r[song.no-room]`). A venue may
/// name as many others as it likes.
pub const STANDARD: [&str; 10] = [
    "Wide",
    "Singer",
    "Drums",
    "Guitar",
    "Bass",
    "Keys",
    "Side stage",
    "Super wide",
    "Flat front",
    "Bird's eye",
];

/// One named camera position in a venue.
// r[impl viz.camera-presets] - eye, look-at, fov, optional focus, per venue
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CameraPreset {
    pub name: String,
    /// Where the camera is, in venue metres (Z up).
    pub eye: [f32; 3],
    /// What it looks at.
    pub look: [f32; 3],
    /// Vertical field of view in degrees. For an orthographic preset
    /// this is the *equivalent* view: the vertical extent is what a
    /// perspective camera of this angle would see at the look-at
    /// distance, which keeps one number meaning one framing.
    #[serde(default = "default_fov")]
    pub fov_deg: f32,
    /// Where depth of field focuses, in metres from the eye. Absent
    /// means on the look-at point.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus: Option<f32>,
    /// A true plan: orthographic, and the ceiling hidden while it is up
    /// so the XY plot of everything reads (`r[viz.camera-birdseye]`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ortho: bool,
    /// What this camera is for, for the pane.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub about: String,
}

const fn default_fov() -> f32 {
    50.0
}

impl CameraPreset {
    #[must_use]
    pub fn new(name: &str, eye: [f32; 3], look: [f32; 3], fov_deg: f32) -> Self {
        Self {
            name: name.to_string(),
            eye,
            look,
            fov_deg,
            focus: None,
            ortho: false,
            about: String::new(),
        }
    }

    /// The state this preset puts the camera in.
    #[must_use]
    pub fn state(&self) -> CameraState {
        CameraState {
            eye: Vec3::from(self.eye),
            look: Vec3::from(self.look),
            fov_deg: self.fov_deg,
            ortho: self.ortho,
            focus: self.focus,
        }
    }

    /// A preset from an auto-framed `ViewPreset` on a venue's bounds.
    #[must_use]
    pub fn from_view(view: ViewPreset, min: Vec3, max: Vec3) -> Self {
        let (eye, look) = view.eye_target(min, max);
        let name = match view {
            ViewPreset::House => "House",
            ViewPreset::Stage => "Stage",
            ViewPreset::Top => "Top",
        };
        Self {
            ortho: matches!(view, ViewPreset::Top),
            ..Self::new(name, eye.to_array(), look.to_array(), view.fov_y_deg())
        }
    }
}

/// N presets, in slot order, that a cut list addresses by number.
// r[impl viz.camera-setups] - a named list of presets, one per slot
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CameraSetup {
    pub name: String,
    pub slots: Vec<String>,
}

/// A venue's cameras: every preset, the venue's default favourites and
/// its setups.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Cameras {
    #[serde(default)]
    pub presets: Vec<CameraPreset>,
    /// The ten on the keys, in key order (`1`..`9`, `0`). The venue's
    /// defaults; an operator file's `cameras.favourites` replaces them.
    // r[impl viz.camera-favourites] - the venue's default ten
    #[serde(default)]
    pub favourites: Vec<String>,
    #[serde(default)]
    pub setups: Vec<CameraSetup>,
}

/// How many keys there are.
pub const SLOTS: usize = 10;

impl Cameras {
    #[must_use]
    pub fn path(dir: &Path) -> PathBuf {
        dir.join(FILE)
    }

    /// The venue's file, if it has one. A file that will not parse is an
    /// error; a missing file is `None`.
    ///
    /// # Errors
    ///
    /// If the file exists but is not valid JSON for this shape, or reading
    /// it fails for a reason other than "not found".
    // r[impl viz.camera-presets] - stored per venue, unlimited
    pub fn load(dir: &Path) -> anyhow::Result<Option<Self>> {
        let path = Self::path(dir);
        match std::fs::read_to_string(&path) {
            Ok(raw) => {
                let cameras: Self = serde_json::from_str(&raw)
                    .map_err(|e| anyhow::anyhow!("parsing {}: {e}", path.display()))?;
                Ok(Some(cameras))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(anyhow::anyhow!("reading {}: {e}", path.display())),
        }
    }

    /// The file, or the three auto-framed views when there is none.
    pub fn load_or_builtin(dir: &Path, min: Vec3, max: Vec3) -> Self {
        match Self::load(dir) {
            Ok(Some(cameras)) => cameras,
            Ok(None) => Self::builtin(min, max),
            Err(error) => {
                tracing::warn!(%error, "viz: cameras.json ignored");
                Self::builtin(min, max)
            }
        }
    }

    /// # Errors
    ///
    /// If the presets don't serialize (they always do) or the file can't
    /// be written (a read-only or missing venue directory).
    pub fn save(&self, dir: &Path) -> anyhow::Result<()> {
        let path = Self::path(dir);
        let json = serde_json::to_string_pretty(self)?;
        std::fs::write(&path, json + "\n")
            .map_err(|e| anyhow::anyhow!("writing {}: {e}", path.display()))
    }

    /// House, Stage and Top from the venue's bounds — what a venue with
    /// no file gets, and the same three `--view` always offered.
    #[must_use]
    pub fn builtin(min: Vec3, max: Vec3) -> Self {
        let presets: Vec<CameraPreset> = [ViewPreset::House, ViewPreset::Stage, ViewPreset::Top]
            .into_iter()
            .map(|v| CameraPreset::from_view(v, min, max))
            .collect();
        let favourites = presets.iter().map(|p| p.name.clone()).collect();
        Self {
            presets,
            favourites,
            setups: vec![CameraSetup {
                name: "two".into(),
                slots: vec!["House".into(), "Stage".into()],
            }],
        }
    }

    /// A preset by name, case-insensitively.
    #[must_use]
    pub fn preset(&self, name: &str) -> Option<&CameraPreset> {
        let name = name.trim();
        self.presets
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(name))
    }

    #[must_use]
    pub fn setup(&self, name: &str) -> Option<&CameraSetup> {
        self.setups
            .iter()
            .find(|s| s.name.eq_ignore_ascii_case(name))
    }

    /// The preset on key `slot` (`1`..`9`, `0` is the tenth) — from the
    /// setup when one is named, else from the favourites.
    ///
    /// An empty entry is a key with nothing on it, and reads as `None`:
    /// a preset moved to another key leaves an empty behind it, and a
    /// caller handed `Some("")` would have to know that to avoid
    /// drawing a badge for a camera that is not there.
    // r[impl viz.camera-favourites] - ten slots, 1..9 then 0
    pub fn slot(&self, slot: u8, setup: Option<&str>) -> Option<&str> {
        let index = slot_index(slot)?;
        let list = setup
            .and_then(|s| self.setup(s))
            .map_or(&self.favourites, |setup| &setup.slots);
        list.get(index)
            .map(String::as_str)
            .filter(|name| !name.is_empty())
    }

    /// Which key a preset is on, if any: `1`..`9`, `0` for the tenth.
    pub fn slot_of(&self, name: &str) -> Option<u8> {
        self.favourites
            .iter()
            .position(|n| n.eq_ignore_ascii_case(name))
            .and_then(slot_key)
    }

    /// Put `name` on key `slot`, growing the list as needed.
    pub fn set_slot(&mut self, slot: u8, name: &str) -> bool {
        let Some(index) = slot_index(slot) else {
            return false;
        };
        // One preset per key: a preset moved to a new key leaves its old one.
        for entry in &mut self.favourites {
            if entry.eq_ignore_ascii_case(name) {
                entry.clear();
            }
        }
        while self.favourites.len() <= index {
            self.favourites.push(String::new());
        }
        // The loop above just grew the vec past `index`, so this slot
        // always exists; `get_mut` only to satisfy `indexing_slicing`
        // without asserting anything the growth didn't already promise.
        if let Some(slot) = self.favourites.get_mut(index) {
            *slot = name.to_string();
        }
        while self.favourites.last().is_some_and(String::is_empty) {
            self.favourites.pop();
        }
        true
    }

    /// Add or replace a preset by name.
    pub fn store(&mut self, preset: CameraPreset) {
        match self
            .presets
            .iter_mut()
            .find(|p| p.name.eq_ignore_ascii_case(&preset.name))
        {
            Some(existing) => *existing = preset,
            None => self.presets.push(preset),
        }
    }

    /// Remove a preset, and every slot and setup entry naming it.
    pub fn remove(&mut self, name: &str) -> bool {
        let before = self.presets.len();
        self.presets.retain(|p| !p.name.eq_ignore_ascii_case(name));
        for entry in &mut self.favourites {
            if entry.eq_ignore_ascii_case(name) {
                entry.clear();
            }
        }
        while self.favourites.last().is_some_and(String::is_empty) {
            self.favourites.pop();
        }
        for setup in &mut self.setups {
            for entry in &mut setup.slots {
                if entry.eq_ignore_ascii_case(name) {
                    entry.clear();
                }
            }
        }
        self.presets.len() != before
    }

    /// The preset a target names.
    #[must_use]
    pub fn resolve(&self, target: &CameraTarget, setup: Option<&str>) -> Option<&CameraPreset> {
        match target {
            CameraTarget::Preset(name) => self.preset(name),
            CameraTarget::Slot(slot) => self.slot(*slot, setup).and_then(|n| self.preset(n)),
        }
    }

    /// Every favourite that names a preset the file does not have.
    #[must_use]
    pub fn dangling(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .favourites
            .iter()
            .filter(|n| !n.is_empty() && self.preset(n).is_none())
            .cloned()
            .collect();
        for setup in &self.setups {
            for n in &setup.slots {
                if !n.is_empty() && self.preset(n).is_none() && !out.contains(n) {
                    out.push(n.clone());
                }
            }
        }
        out
    }
}

/// `1`..`9` -> 0..8, `0` -> 9.
#[must_use]
pub fn slot_index(slot: u8) -> Option<usize> {
    match slot {
        // The match arm already guarantees `slot >= 1`, so this can
        // never actually saturate; `saturating_sub` over a bare `-`
        // just says so to the lint rather than to a reader doing the
        // arithmetic themselves.
        1..=9 => Some(usize::from(slot).saturating_sub(1)),
        0 => Some(9),
        _ => None,
    }
}

/// 0..8 -> `1`..`9`, 9 -> `0`.
#[must_use]
pub fn slot_key(index: usize) -> Option<u8> {
    match index {
        // Bounded 0..=8 by the match arm; `num::u8_of_usize` saturates
        // instead of wrapping in the case that can't happen here.
        0..=8 => Some(num::u8_of_usize(index).saturating_add(1)),
        9 => Some(0),
        _ => None,
    }
}

/// What a cut names: a key, or a preset by name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CameraTarget {
    Slot(u8),
    Preset(String),
}

impl CameraTarget {
    /// A single digit is a key; anything else is a name.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        match text.parse::<u8>() {
            Ok(n) if n <= 9 => Some(Self::Slot(n)),
            _ => Some(Self::Preset(text.to_string())),
        }
    }
}

impl std::fmt::Display for CameraTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Slot(n) => write!(f, "{n}"),
            Self::Preset(name) => f.write_str(name),
        }
    }
}

/// A cue's `camera …` command, parsed.
///
/// `camera <slot|preset> [in <beats>] [after <beats>] [for <beats>]`:
/// `in` dissolves over that many beats (a cut when absent), `after`
/// delays the cut from the cue's own moment, and `for` is a punch-in
/// that returns to the camera it left after that many beats — a drum
/// fill seen and then the wide shot back.
// r[impl viz.camera-cuts] - the command grammar
#[derive(Debug, Clone, PartialEq)]
pub struct CameraCommand {
    pub target: CameraTarget,
    pub dissolve_beats: f32,
    pub after_beats: f32,
    pub hold_beats: Option<f32>,
}

impl CameraCommand {
    /// `None` for a line that is not a camera command.
    pub fn parse(line: &str) -> Option<Self> {
        let rest = line.trim().strip_prefix("camera")?;
        if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
            return None;
        }
        let words: Vec<&str> = rest.split_whitespace().collect();
        // The target runs up to the first keyword that is followed by a
        // number, so a preset called "Side stage" survives.
        let is_kw = |i: usize| {
            words
                .get(i)
                .is_some_and(|w| matches!(*w, "in" | "after" | "for"))
        };
        let end = (0..words.len()).find(|&i| is_kw(i)).unwrap_or(words.len());
        let target = CameraTarget::parse(&words.get(..end).unwrap_or(&[]).join(" "))?;
        let mut out = Self {
            target,
            dissolve_beats: 0.0,
            after_beats: 0.0,
            hold_beats: None,
        };
        // Walks `words` two at a time from `end`: a keyword and the
        // number after it. `checked_add` rather than a bare `i += 2`
        // only to keep `arithmetic_side_effects` from firing on a
        // counter that is bounded by `words.len()` on every iteration
        // anyway — it can never actually overflow.
        let mut i = end;
        while let Some(after) = i.checked_add(1) {
            if after >= words.len() {
                break;
            }
            let Some(value_str) = words.get(after) else {
                break;
            };
            let value: f32 = value_str.parse().ok()?;
            let Some(&key) = words.get(i) else {
                break;
            };
            match key {
                "in" => out.dissolve_beats = value.max(0.0),
                "after" => out.after_beats = value.max(0.0),
                "for" => out.hold_beats = Some(value.max(0.0)),
                _ => return None,
            }
            // `unwrap_or(words.len())` rather than another `checked_add`
            // break: `after < words.len()` here, so this can never
            // actually saturate — it just ends the loop by construction
            // instead of adding a fourth break arm for a case that
            // cannot happen.
            i = after.checked_add(1).unwrap_or(words.len());
        }
        if i != words.len() {
            return None;
        }
        Some(out)
    }
}

/// Where the camera is at one moment. What a preset resolves to, what
/// a dissolve interpolates, and what the studio reports back so the
/// pane can save the view an operator has dragged to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraState {
    pub eye: Vec3,
    pub look: Vec3,
    pub fov_deg: f32,
    pub ortho: bool,
    pub focus: Option<f32>,
}

impl CameraState {
    #[must_use]
    pub const fn new(eye: Vec3, look: Vec3, fov_deg: f32) -> Self {
        Self {
            eye,
            look,
            fov_deg,
            ortho: false,
            focus: None,
        }
    }

    /// Linear between two states. The projection kind cannot blend, so
    /// it switches at the midpoint.
    // r[impl viz.camera-cuts] - a dissolve is linear on the song clock
    #[must_use]
    pub fn lerp(from: &Self, to: &Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        Self {
            eye: from.eye.lerp(to.eye, t),
            look: from.look.lerp(to.look, t),
            fov_deg: (to.fov_deg - from.fov_deg).mul_add(t, from.fov_deg),
            ortho: if t < 0.5 { from.ortho } else { to.ortho },
            focus: match (from.focus, to.focus) {
                (Some(start), Some(end)) => Some((end - start).mul_add(t, start)),
                _ => {
                    if t < 0.5 {
                        from.focus
                    } else {
                        to.focus
                    }
                }
            },
        }
    }

    /// The transform: Z up, unless the camera looks straight along Z,
    /// where Y is up so the look-at is not degenerate (a plan reads
    /// with the stage at the top).
    #[must_use]
    #[expect(
        clippy::arithmetic_side_effects,
        reason = "Vec3 subtraction is float, component-wise, and cannot panic or overflow \
                  (see docs/ops/clippy.md and the same pattern in view.rs)"
    )]
    pub fn transform(&self) -> Transform {
        let dir = (self.look - self.eye).normalize_or_zero();
        let up = if dir.z.abs() > 0.995 {
            Vec3::Y
        } else {
            Vec3::Z
        };
        Transform::from_translation(self.eye).looking_at(self.look, up)
    }

    /// The projection: perspective at the field of view, or an
    /// orthographic one whose vertical extent matches that field of
    /// view at the look-at distance.
    // r[impl viz.camera-birdseye] - a true orthographic plan
    #[must_use]
    pub fn projection(&self, far: f32) -> Projection {
        if self.ortho {
            let distance = self.eye.distance(self.look).max(0.5);
            let height = 2.0 * distance * (self.fov_deg.to_radians() * 0.5).tan();
            Projection::Orthographic(OrthographicProjection {
                near: 0.05,
                far,
                scaling_mode: ScalingMode::FixedVertical {
                    viewport_height: height.max(0.5),
                },
                ..OrthographicProjection::default_3d()
            })
        } else {
            Projection::Perspective(PerspectiveProjection {
                fov: self.fov_deg.clamp(1.0, 170.0).to_radians(),
                near: 0.05,
                far,
                ..default()
            })
        }
    }

    /// Where depth of field focuses.
    #[must_use]
    pub fn focus_distance(&self) -> f32 {
        self.focus
            .unwrap_or_else(|| self.eye.distance(self.look))
            .max(0.5)
    }
}

/// The main camera — the one presets move. The haze camera and the
/// overlay camera are not it.
#[derive(Component)]
pub struct MainCamera;

/// A cut waiting for its moment.
#[derive(Debug, Clone, PartialEq)]
struct Pending {
    at: f32,
    target: CameraTarget,
    dissolve_beats: f32,
    hold_beats: Option<f32>,
}

/// The programme camera: which preset it is on, where it is between
/// two, and what is queued.
// r[impl viz.camera-cuts] - one programme camera, cut by cue or key
#[derive(Resource, Debug, Clone)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is independent and set from a different place — `keys` by \
              which surface owns the keyboard, `host_drains_cues` by whether a host \
              app or this crate's own systems drain cue commands, `dirty`/\
              `ceiling_hidden` as this frame's internal render bookkeeping — folding \
              them into an enum would force those independent sources to agree on \
              a shared shape they don't share"
)]
pub struct ActiveCamera {
    pub cameras: Cameras,
    /// The setup slots resolve through, if one is chosen; else the
    /// favourites.
    pub setup: Option<String>,
    /// The preset the camera is on or dissolving to.
    pub preset: Option<String>,
    from: CameraState,
    to: CameraState,
    /// Clock seconds the current dissolve started, and how long it is.
    start: f32,
    duration: f32,
    pending: Vec<Pending>,
    /// Where a punch-in goes back to, and when.
    punch_return: Option<(CameraTarget, f32)>,
    /// Whether the number keys cut — on in a window, off when a host
    /// owns the keyboard.
    pub keys: bool,
    /// Whether the host drains the cue commands itself (the studio
    /// does, beside its macro handling); when it does, the engine's own
    /// drain stays out of the way so nothing is taken twice.
    pub host_drains_cues: bool,
    far: f32,
    /// The camera needs writing this frame.
    dirty: bool,
    ceiling_hidden: bool,
    /// The preset the main camera holds while a separate programme
    /// camera takes the cuts — the wide view. `None` means the first
    /// favourite.
    pub wide: Option<String>,
    /// The main view put somewhere by hand (a drag in a host's pane, which
    /// shows the main view): held instead of the wide preset until a
    /// preset is picked for it again ([`Self::set_wide`]).
    wide_free: Option<CameraState>,
    /// The camera was put somewhere by hand (a drag, the wheel, a
    /// double-click): a show's cut leaves it there unless
    /// [`Self::follow_cuts`] is on, until a preset key or Esc.
    held: bool,
    /// The preset it was on when the hand took it: where Esc goes back to.
    before_hold: Option<String>,
    /// Whether a show's cut moves a camera held by hand (off: the hand
    /// wins until a preset is picked).
    pub follow_cuts: bool,
}

impl ActiveCamera {
    /// Starting on `initial` (a preset name, else the given state).
    #[must_use]
    pub fn new(cameras: Cameras, initial: Option<&str>, fallback: CameraState, far: f32) -> Self {
        let (preset, state) = initial.and_then(|n| cameras.preset(n)).map_or_else(
            || {
                if let Some(name) = initial {
                    tracing::warn!(name, "viz: no such camera preset; using the view");
                }
                (None, fallback)
            },
            |p| (Some(p.name.clone()), p.state()),
        );
        Self {
            cameras,
            setup: None,
            preset,
            from: state,
            to: state,
            start: 0.0,
            duration: 0.0,
            pending: Vec::new(),
            punch_return: None,
            keys: true,
            host_drains_cues: false,
            far,
            dirty: true,
            ceiling_hidden: false,
            wide: None,
            wide_free: None,
            held: false,
            before_hold: None,
            follow_cuts: false,
        }
    }

    /// Whether the camera is held where a hand put it.
    #[must_use]
    pub fn held(&self) -> bool {
        self.held
    }

    /// What the screen shows at `now`: the wide view while a separate
    /// programme camera takes the cuts, else the programme itself.
    #[must_use]
    pub fn shown(&self, now: f32, separate: bool) -> CameraState {
        if separate {
            self.wide_state().unwrap_or_else(|| self.state_at(now))
        } else {
            self.state_at(now)
        }
    }

    /// The view on screen put at `state` by hand, and held there.
    pub fn put_by_hand(&mut self, state: CameraState, separate: bool) {
        if !self.held {
            self.before_hold = self.preset.clone().or_else(|| self.wide_name());
        }
        self.held = true;
        if separate {
            self.set_wide_free(state);
        } else {
            self.set_free(state);
        }
    }

    /// A preset picked by hand (a number key): the hand lets go.
    pub fn pick(&mut self, target: &CameraTarget, beats: f32, now: f32, bpm: f32) -> bool {
        self.held = false;
        self.before_hold = None;
        self.cut_to(target, beats, now, bpm)
    }

    /// Esc: back, exactly, to the preset the camera was on before the hand
    /// took it (else the wide preset).
    pub fn back_to_preset(&mut self, now: f32, separate: bool) -> bool {
        let Some(name) = self.before_hold.clone().or_else(|| self.wide_name()) else { return false };
        self.held = false;
        self.before_hold = None;
        if separate {
            self.wide_free = None;
            self.wide = Some(name);
            self.dirty = true;
            true
        } else {
            self.cut_to(&CameraTarget::Preset(name), 0.0, now, 120.0)
        }
    }

    /// Put the main camera on `target` while a programme camera takes
    /// the cuts. `false` when the target names nothing.
    // r[impl viz.programme-view] - the wide view is its own, selectable preset
    pub fn set_wide(&mut self, target: &CameraTarget) -> bool {
        let Some(preset) = self.cameras.resolve(target, self.setup.as_deref()) else {
            return false;
        };
        self.wide = Some(preset.name.clone());
        self.wide_free = None;
        self.dirty = true;
        true
    }

    /// Put the main view somewhere by hand: a host pane's drag, which
    /// moves the view the pane shows, not the programme camera's.
    pub fn set_wide_free(&mut self, state: CameraState) {
        self.wide_free = Some(state);
        self.dirty = true;
    }

    /// Where the main view is: put by hand, else on its wide preset.
    #[must_use]
    pub fn wide_state(&self) -> Option<CameraState> {
        self.wide_free.or_else(|| {
            self.wide_name()
                .and_then(|n| self.cameras.preset(&n))
                .map(CameraPreset::state)
        })
    }

    /// The wide preset's name: what was chosen, else the first favourite,
    /// else the first preset.
    #[must_use]
    pub fn wide_name(&self) -> Option<String> {
        self.wide
            .clone()
            .or_else(|| {
                self.cameras
                    .favourites
                    .iter()
                    .find(|n| !n.is_empty())
                    .cloned()
            })
            .or_else(|| self.cameras.presets.first().map(|p| p.name.clone()))
    }

    /// Where the camera is at `now`.
    #[must_use]
    pub fn state_at(&self, now: f32) -> CameraState {
        if self.duration <= 0.0 {
            return self.to;
        }
        let t = (now - self.start) / self.duration;
        if t >= 1.0 {
            self.to
        } else {
            CameraState::lerp(&self.from, &self.to, t.max(0.0))
        }
    }

    #[must_use]
    pub fn is_dissolving(&self, now: f32) -> bool {
        self.duration > 0.0 && now < self.start + self.duration
    }

    /// Cut (or dissolve over `beats`) to `target` now. `false` when the
    /// target names nothing.
    // r[impl viz.camera-cuts] - instant at zero beats
    pub fn cut_to(&mut self, target: &CameraTarget, beats: f32, now: f32, bpm: f32) -> bool {
        let Some(preset) = self.cameras.resolve(target, self.setup.as_deref()) else {
            tracing::warn!(%target, "viz: camera cut names no preset");
            return false;
        };
        let name = preset.name.clone();
        let state = preset.state();
        self.from = self.state_at(now);
        self.to = state;
        self.preset = Some(name);
        self.start = now;
        self.duration = if beats > 0.0 {
            beats * 60.0 / bpm.max(1.0)
        } else {
            0.0
        };
        self.dirty = true;
        true
    }

    /// Put the camera somewhere by hand — a drag in a window, a host
    /// nudge. Drops the preset: it is no longer on one.
    pub fn set_free(&mut self, state: CameraState) {
        self.from = state;
        self.to = state;
        self.duration = 0.0;
        self.preset = None;
        self.dirty = true;
    }

    /// A cue's command, from its own moment `now`: queued for `after`,
    /// and the return queued for `for`.
    pub fn schedule(&mut self, command: CameraCommand, now: f32, bpm: f32) {
        let secs = |beats: f32| beats * 60.0 / bpm.max(1.0);
        let pending = Pending {
            at: now + secs(command.after_beats),
            target: command.target,
            dissolve_beats: command.dissolve_beats,
            hold_beats: command.hold_beats,
        };
        if pending.at <= now {
            self.fire(&pending, now, bpm);
        } else {
            self.pending.push(pending);
        }
    }

    fn fire(&mut self, pending: &Pending, now: f32, bpm: f32) {
        // A hand holds the camera: the show's cut waits for a preset key,
        // unless the operator asked to follow the cuts.
        if self.held && !self.follow_cuts {
            return;
        }
        if self.held {
            self.held = false;
            self.before_hold = None;
        }
        // A punch-in remembers where it left from — the preset, so the
        // return lands on it even if the camera was mid-dissolve.
        let leaving = self.preset.clone().map(CameraTarget::Preset);
        if self.cut_to(&pending.target, pending.dissolve_beats, now, bpm) {
            match (pending.hold_beats, leaving) {
                (Some(beats), Some(back)) => {
                    self.punch_return = Some((back, now + beats * 60.0 / bpm.max(1.0)));
                }
                // A cut that is not a punch-in cancels any return still
                // pending: the show moved on.
                _ => self.punch_return = None,
            }
        }
    }

    /// Fire everything whose moment has come. Called once a frame.
    pub fn advance(&mut self, now: f32, bpm: f32) {
        // A clock that jumped backwards (a locate) drops what was queued
        // for a future that is no longer coming.
        if self.pending.iter().any(|p| p.at > now + 600.0) {
            self.pending.clear();
        }
        let mut due: Vec<Pending> = Vec::new();
        self.pending.retain(|p| {
            if p.at <= now {
                due.push(p.clone());
                false
            } else {
                true
            }
        });
        due.sort_by(|a, b| a.at.total_cmp(&b.at));
        for p in &due {
            self.fire(p, now, bpm);
        }
        if let Some((back, at)) = self.punch_return.clone()
            && now >= at
            && (!self.held || self.follow_cuts)
        {
            self.punch_return = None;
            self.cut_to(&back, 0.0, now, bpm);
        }
    }

    /// Everything queued, dropped — a locate backwards.
    pub fn clear_queue(&mut self) {
        self.pending.clear();
        self.punch_return = None;
    }

    /// The presets on the keys, for a surface: ten entries, `None`
    /// where a key is empty.
    #[must_use]
    pub fn slots(&self) -> Vec<Option<String>> {
        (0..SLOTS)
            .map(|i| {
                slot_key(i)
                    .and_then(|k| self.cameras.slot(k, self.setup.as_deref()))
                    .filter(|n| !n.is_empty())
                    .map(str::to_string)
            })
            .collect()
    }
}

/// The starting camera from the CLI's config: the named preset, else
/// `--eye/--look`, else the view's auto-framing.
pub(crate) fn active_from_config(config: &crate::app::VizConfig) -> ActiveCamera {
    let (min, max) = config.venue.bounds();
    let far = config.view.far(min, max);
    let fallback = if let Some((eye, look)) = config.camera {
        CameraState::new(eye, look, config.camera_fov.unwrap_or_else(|| config.view.fov_y_deg()))
    } else {
        let (eye, look) = config.view.eye_target(min, max);
        CameraState {
            ortho: matches!(config.view, ViewPreset::Top),
            ..CameraState::new(eye, look, config.view.fov_y_deg())
        }
    };
    let mut active = ActiveCamera::new(
        config.cameras.clone(),
        config.camera_preset.as_deref(),
        fallback,
        far,
    );
    // Nothing named and nothing free: the camera is not on a preset,
    // and the spawn already put it where the view says. Only a preset
    // start needs the first frame to move it.
    if config.camera_preset.is_none() {
        active.dirty = false;
    }
    // `--camera <preset>` names what the MAIN view starts on, which since
    // the cuts moved to the programme camera means it has to seed `wide`
    // and not only the cut. Without this the flag silently did nothing
    // for a still: the snapshot has no Programme pane, so the main view
    // is the whole picture, and it would have held the first favourite
    // whatever was asked for — taking `just look-previews` and
    // `just effect-previews`, which both pass `--camera`, with it.
    active.wide = config.camera_preset.clone().or_else(|| active.wide_name());
    active
}

/// The clock a dissolve runs on, and its tempo: the app's own. A viewer
/// plays no song, so a beat is a beat at 120 bpm.
fn clock(time: &Time) -> (f32, f32) {
    (time.elapsed_secs(), 120.0)
}

/// The number keys, in a window: `1`..`9` and `0` cut to the slots.
// r[impl viz.camera-favourites] - 1..0 on the keyboard
/// The number keys `1`..`9`, `0`, paired with the slot each cuts to.
pub const DIGIT_SLOTS: [(KeyCode, u8); 10] = [
    (KeyCode::Digit1, 1),
    (KeyCode::Digit2, 2),
    (KeyCode::Digit3, 3),
    (KeyCode::Digit4, 4),
    (KeyCode::Digit5, 5),
    (KeyCode::Digit6, 6),
    (KeyCode::Digit7, 7),
    (KeyCode::Digit8, 8),
    (KeyCode::Digit9, 9),
    (KeyCode::Digit0, 0),
];

#[expect(
    clippy::needless_pass_by_value,
    reason = "Res<T>/Option<Res<T>> are Bevy SystemParams and must be taken by value \
              for this to run as a system; the fn only borrows what they wrap"
)]
pub fn camera_keys(
    keys: Res<ButtonInput<KeyCode>>,
    time: Res<Time>,
    mut active: ResMut<ActiveCamera>,
) {
    if !active.keys {
        return;
    }
    // With Alt, Ctrl or Cmd a number saves the view there (`controls`).
    if keys.any_pressed([KeyCode::AltLeft, KeyCode::AltRight, KeyCode::ControlLeft, KeyCode::ControlRight, KeyCode::SuperLeft, KeyCode::SuperRight]) {
        return;
    }
    let Some((_, slot)) = DIGIT_SLOTS.iter().find(|(k, _)| keys.just_pressed(*k)) else {
        return;
    };
    let (now, bpm) = clock(&time);
    // Shift dissolves over a beat; plain is a cut.
    let beats = if keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight) {
        1.0
    } else {
        0.0
    };
    active.clear_queue();
    if active.pick(&CameraTarget::Slot(*slot), beats, now, bpm) {
        info!("camera -> {}", active.preset.as_deref().unwrap_or("?"));
    }
}

/// Apply one camera command line from a host, at the host's clock.
/// Returns whether it was a camera command.
pub fn apply_command_line(active: &mut ActiveCamera, line: &str, now: f32, bpm: f32) -> bool {
    CameraCommand::parse(line).is_some_and(|command| {
        active.schedule(command, now, bpm);
        true
    })
}

/// What a camera is written from: its pose, projection and focus.
type CameraParts = (
    &'static mut Transform,
    &'static mut Projection,
    Option<&'static mut DepthOfField>,
);
/// Room entities: neither the main nor the programme camera.
type NotACamera = (Without<MainCamera>, Without<ProgrammeCamera>);

/// Writes the programme camera into the main camera every frame it
/// moves, and hides the ceiling while a plan is up.
// r[impl viz.camera-birdseye] - ceiling entities hidden while the plan is active
#[expect(
    clippy::needless_pass_by_value,
    reason = "Res<T>/Option<Res<T>> are Bevy SystemParams and must be taken by value \
              for this to run as a system; the fn only borrows what they wrap"
)]
pub fn drive_camera(
    time: Res<Time>,
    programme: Option<Res<ProgrammeView>>,
    mut active: ResMut<ActiveCamera>,
    mut mains: Query<CameraParts, (With<MainCamera>, Without<ProgrammeCamera>)>,
    mut programmes: Query<CameraParts, (With<ProgrammeCamera>, Without<MainCamera>)>,
    mut room: Query<(&Name, &mut Visibility), NotACamera>,
) {
    let (now, bpm) = clock(&time);
    active.advance(now, bpm);
    let moving = active.is_dissolving(now);
    if !(active.dirty || moving) {
        return;
    }
    let state = active.state_at(now);
    let far = active.far;
    // The cut lands on the programme camera; the main view sits on the
    // wide preset and holds it, whether or not anything is showing the
    // programme. It used to take the cuts itself when nothing was —
    // which meant a show that cuts to a drum cam fourteen times took
    // the whole rig away from the operator without being asked, in the
    // one pane whose job is showing the whole rig.
    // r[impl viz.programme-view] - the keys and cues move the programme camera; the wide view stays put
    // `wide_name()`, not the `wide` field: the field's `None` *means*
    // the first favourite, and reading it raw made the main view fall
    // through to the cut whenever nobody had picked a wide preset by
    // hand — which is every fresh venue.
    //
    // The viewer has no programme pane of its own: with nothing showing
    // the programme, the main view is the programme, so the number keys
    // move what is on screen.
    let wide = if programme_is_separate(programme.as_deref()) { active.wide_state() } else { None };
    let write = |state: &CameraState,
                 transform: &mut Transform,
                 projection: &mut Projection,
                 dof: Option<Mut<DepthOfField>>,
                 snap: bool| {
        *transform = state.transform();
        let is_ortho = matches!(*projection, Projection::Orthographic(_));
        if is_ortho != state.ortho || snap {
            *projection = state.projection(far);
        } else if let Projection::Perspective(p) = &mut *projection {
            p.fov = state.fov_deg.clamp(1.0, 170.0).to_radians();
        }
        if let Some(mut dof) = dof {
            dof.focal_distance = state.focus_distance();
        }
    };
    let snap = !moving || active.dirty;
    for (mut transform, mut projection, dof) in &mut programmes {
        write(&state, &mut transform, &mut projection, dof, snap);
    }
    for (mut transform, mut projection, dof) in &mut mains {
        match &wide {
            Some(wide) => write(wide, &mut transform, &mut projection, dof, true),
            None => write(&state, &mut transform, &mut projection, dof, snap),
        }
    }
    // The plan hides the ceiling: for the whole world, since the plan is
    // the one reading it — the wide view loses its roof for the moment
    // the programme is on the bird's eye, which is the cheaper of the
    // two honest answers.
    if state.ortho != active.ceiling_hidden {
        for (name, mut visibility) in &mut room {
            if name.as_str().contains("Ceiling") {
                *visibility = if state.ortho {
                    Visibility::Hidden
                } else {
                    Visibility::Inherited
                };
            }
        }
        active.ceiling_hidden = state.ortho;
    }
    active.dirty = moving;
}


// ── The programme view, and cameras as canvas sources ─────────────────
//
// With one camera in the world it *is* the programme: the keys and the
// cues move it. The studio can also ask for a second, a *programme*
// camera rendering to its own texture (`r[viz.programme-view]`), so the
// operator docks the wide view and the cut side by side — and a canvas
// can take a camera as its source (`r[canvas.camera-source]`), which
// puts the cut onto the side screens the way a real show's IMAG does.
//
// When a programme camera exists the main camera stays on its *wide*
// preset and the cuts move the programme camera; when none exists the
// main camera takes the cuts as before. The programme camera is spawned
// only while something wants it — a Programme pane, or a canvas whose
// source is `camera:programme` — so a lone viewport pays nothing.

/// Content-string prefix for a camera as a canvas source:
/// `camera:programme`, or `camera:<preset>`.
pub const CAMERA_PREFIX: &str = "camera:";

/// What a `camera:` canvas source names.
// r[impl canvas.camera-source] - the programme, or a named preset's camera
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CameraSource {
    Programme,
    Preset(String),
}

impl CameraSource {
    /// `None` for content that is not a camera.
    #[must_use]
    pub fn parse(content: &str) -> Option<Self> {
        let rest = content.trim().strip_prefix(CAMERA_PREFIX)?.trim();
        if rest.is_empty() {
            return None;
        }
        if rest.eq_ignore_ascii_case("programme") || rest.eq_ignore_ascii_case("program") {
            Some(Self::Programme)
        } else {
            Some(Self::Preset(rest.to_string()))
        }
    }

    #[must_use]
    pub fn content(&self) -> String {
        match self {
            Self::Programme => format!("{CAMERA_PREFIX}programme"),
            Self::Preset(name) => format!("{CAMERA_PREFIX}{name}"),
        }
    }
}

/// The second camera: the cut, rendered to its own texture.
#[derive(Component)]
pub struct ProgrammeCamera;

/// A fixed camera on one preset, rendering to a texture a canvas
/// samples — `camera:<preset>`.
#[derive(Component)]
pub struct SourceCamera(pub String);

/// The size a camera texture is rendered at unless a host says otherwise.
pub const SOURCE_SIZE: (u32, u32) = (1280, 720);

/// The programme camera's target and who wants it.
// r[impl viz.programme-view] - one programme target, spawned on demand
#[derive(Resource, Debug, Clone)]
pub struct ProgrammeView {
    /// The texture the programme camera draws into. Allocated up front
    /// so a canvas can bind it before the camera exists; the camera
    /// only draws into it while something wants the view.
    pub target: Handle<Image>,
    pub size: (u32, u32),
    /// A host pane is showing it.
    pub host_wants: bool,
    /// A canvas is sampling it.
    pub canvas_wants: bool,
    /// The camera entity, while spawned.
    pub camera: Option<Entity>,
}

impl ProgrammeView {
    #[must_use]
    pub const fn wanted(&self) -> bool {
        self.host_wants || self.canvas_wants
    }
}

/// The preset cameras canvases asked for, by preset name.
#[derive(Resource, Debug, Clone, Default)]
pub struct CameraSources {
    pub targets: std::collections::HashMap<String, Handle<Image>>,
    spawned: std::collections::HashSet<String>,
}

impl CameraSources {
    /// The texture for `source`, allocating one the first time. The
    /// programme's comes from `ProgrammeView`.
    pub fn target_for(
        &mut self,
        source: &CameraSource,
        programme: &mut ProgrammeView,
        images: &mut Assets<Image>,
    ) -> Handle<Image> {
        match source {
            CameraSource::Programme => {
                programme.canvas_wants = true;
                programme.target.clone()
            }
            CameraSource::Preset(name) => self
                .targets
                .entry(name.clone())
                .or_insert_with(|| images.add(camera_target(SOURCE_SIZE)))
                .clone(),
        }
    }
}

/// An offscreen colour target a camera renders into and a material
/// samples.
#[must_use]
pub fn camera_target((width, height): (u32, u32)) -> Image {
    let mut target = Image::new_target_texture(
        width.max(1),
        height.max(1),
        bevy::render::render_resource::TextureFormat::Rgba8UnormSrgb,
        None,
    );
    target.texture_descriptor.usage |= bevy::render::render_resource::TextureUsages::COPY_SRC;
    target
}

/// A panel's home content, so a canvas can be switched to a camera and
/// back at runtime — the studio's TO SCREENS key.
// r[impl canvas.camera-source] - switchable live
#[derive(Component, Debug, Clone)]
pub struct CanvasPanel {
    pub canvas: String,
    /// The panel's own slice of its canvas, the panel's size and its
    /// bezel depth: what a camera quad in its place is built from.
    pub slice: crate::canvas::Slice,
    pub size: Vec3,
    pub depth: f32,
    /// The parent body the quad hangs under.
    pub body: Entity,
}

/// A quad showing a camera over a panel's home content.
#[derive(Component, Debug, Clone)]
pub struct CameraQuad {
    pub canvas: String,
    pub source: CameraSource,
}

/// Canvas sources the host has switched since spawn, by canvas name:
/// `Some(source)` for a camera, `None` for the panel's own content.
#[derive(Resource, Debug, Clone, Default)]
pub struct CanvasSwitches {
    pub current: std::collections::HashMap<String, Option<CameraSource>>,
    pending: Vec<(String, Option<CameraSource>)>,
}

impl CanvasSwitches {
    /// Ask for `canvas` to show `source` (or its own content).
    pub fn set(&mut self, canvas: &str, source: Option<CameraSource>) {
        self.current.insert(canvas.to_string(), source.clone());
        self.pending.push((canvas.to_string(), source));
    }

    /// What the host asked since the last frame.
    fn take(&mut self) -> Vec<(String, Option<CameraSource>)> {
        std::mem::take(&mut self.pending)
    }
}

/// Spawns the programme camera while something wants it, and despawns
/// it when nothing does; spawns a fixed camera for every preset a
/// canvas samples.
// r[impl viz.programme-view] - rendered only while a pane or a canvas shows it
pub fn manage_camera_views(
    mut commands: Commands,
    spec: Option<Res<crate::app::MainCameraSpec>>,
    mut curves: ResMut<Assets<bevy::post_process::auto_exposure::AutoExposureCompensationCurve>>,
    mut images: ResMut<Assets<Image>>,
    mut programme: ResMut<ProgrammeView>,
    mut sources: ResMut<CameraSources>,
    mut active: ResMut<ActiveCamera>,
) {
    let Some(spec) = spec else { return };
    // The programme camera.
    match (programme.wanted(), programme.camera) {
        (true, None) => {
            // Sized to what the host asked; a canvas-only programme is
            // the source size.
            if let Some(image) = images.get(&programme.target)
                && (image.width(), image.height()) != programme.size
            {
                let target = images.add(camera_target(programme.size));
                programme.target = target;
            }
            // A preview of the room the viewport is already showing —
            // see `RenderQuality::preview`.
            // r[impl viz.performance-budget] - a preview is not the viewport
            let mut spec = spec.0;
            spec.quality = spec.quality.preview();
            let camera = crate::app::spawn_camera(&mut commands, &mut curves, spec);
            commands.entity(camera).remove::<MainCamera>().insert((
                ProgrammeCamera,
                Name::new("Programme camera"),
                RenderTarget::Image(programme.target.clone().into()),
                // Before the main camera, so a canvas sampling the
                // programme shows this frame's cut, not last frame's.
                Camera {
                    order: -2,
                    ..default()
                },
            ));
            programme.camera = Some(camera);
            active.dirty = true;
            tracing::info!("viz: programme camera up");
        }
        (false, Some(camera)) => {
            commands.entity(camera).despawn();
            programme.camera = None;
            active.dirty = true;
            tracing::info!("viz: programme camera down");
        }
        _ => {}
    }
    // Preset cameras, once each.
    let wanted: Vec<(String, Handle<Image>)> = sources
        .targets
        .iter()
        .filter(|(name, _)| !sources.spawned.contains(*name))
        .map(|(n, h)| (n.clone(), h.clone()))
        .collect();
    for (name, target) in wanted {
        let Some(preset) = active.cameras.preset(&name) else {
            tracing::warn!(name, "viz: canvas names no such camera preset");
            sources.spawned.insert(name);
            continue;
        };
        let state = preset.state();
        // Likewise a canvas source: a screen in the room, not the
        // operator's view of it.
        // r[impl viz.performance-budget] - a preview is not the viewport
        let mut spec = spec.0;
        spec.quality = spec.quality.preview();
        let camera = crate::app::spawn_camera(&mut commands, &mut curves, spec);
        commands.entity(camera).remove::<MainCamera>().insert((
            SourceCamera(name.clone()),
            Name::new(format!("Camera: {name}")),
            RenderTarget::Image(target.into()),
            Camera {
                order: -3,
                ..default()
            },
            state.transform(),
            state.projection(active.far),
        ));
        sources.spawned.insert(name);
    }
}

/// Which camera the cuts move: the programme camera when there is one,
/// else the main.
/// Is a programme camera actually spawned — i.e. is something showing it?
///
/// No longer decides where the *cuts* land; the main view holds the wide
/// preset either way. It answers the remaining question, which is what
/// the desk should say the main view is looking at.
#[must_use]
pub fn programme_is_separate(programme: Option<&ProgrammeView>) -> bool {
    programme.is_some_and(|p| p.camera.is_some())
}

/// Applies the host's canvas switches: a camera quad over the panel's
/// own content, or the quad removed and the content shown again.
// r[impl canvas.camera-source] - the canvas quad samples the camera's target
#[allow(clippy::too_many_arguments)]
pub fn apply_canvas_switches(
    mut commands: Commands,
    mut switches: ResMut<CanvasSwitches>,
    mut programme: ResMut<ProgrammeView>,
    mut sources: ResMut<CameraSources>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut panels: Query<(Entity, &CanvasPanel, &mut Visibility)>,
    quads: Query<(Entity, &CameraQuad)>,
) {
    for (canvas, source) in switches.take() {
        for (entity, quad) in &quads {
            if quad.canvas == canvas {
                commands.entity(entity).despawn();
            }
        }
        let matching = panels
            .iter_mut()
            .filter(|(_, p, _)| p.canvas == canvas)
            .collect::<Vec<_>>();
        if matching.is_empty() {
            tracing::warn!(canvas, "viz: no such canvas to switch");
            continue;
        }
        for (_, panel, mut visibility) in matching {
            match &source {
                Some(source) => {
                    let target = sources.target_for(source, &mut programme, &mut images);
                    let aspect = num::f32_of_u32(SOURCE_SIZE.0) / num::f32_of_u32(SOURCE_SIZE.1);
                    let slice = panel
                        .slice
                        .cover(panel.size.x / panel.size.y.max(0.01), aspect);
                    let quad = camera_quad(
                        &mut commands,
                        &mut materials,
                        &mut meshes,
                        panel,
                        slice,
                        target,
                    );
                    commands.entity(quad).insert(CameraQuad {
                        canvas: canvas.clone(),
                        source: source.clone(),
                    });
                    *visibility = Visibility::Hidden;
                }
                None => {
                    *visibility = Visibility::Inherited;
                }
            }
        }
        if source.is_none()
            && !switches
                .current
                .values()
                .any(|s| matches!(s, Some(CameraSource::Programme)))
        {
            programme.canvas_wants = false;
        }
    }
}

/// A display quad in a panel's place, lit by `target`.
#[expect(
    clippy::arithmetic_side_effects,
    reason = "Vec3 * f32 is float, component-wise, and cannot panic or overflow \
              (see docs/ops/clippy.md and the same pattern in view.rs)"
)]
fn camera_quad(
    commands: &mut Commands,
    materials: &mut Assets<StandardMaterial>,
    meshes: &mut Assets<Mesh>,
    panel: &CanvasPanel,
    slice: crate::canvas::Slice,
    target: Handle<Image>,
) -> Entity {
    commands
        .spawn((
            crate::spawn::ScreenSurface,
            Mesh3d(meshes.add(crate::canvas::sliced_quad(slice))),
            MeshMaterial3d(crate::spawn::display_material(materials, target)),
            Transform {
                translation: Vec3::Z * panel.depth.mul_add(0.5, 0.006),
                scale: Vec3::new(panel.size.x * 0.94, panel.size.y * 0.94, 1.0),
                ..default()
            },
            ChildOf(panel.body),
        ))
        .id()
}

