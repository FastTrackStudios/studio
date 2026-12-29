//! A checked face: what each control shows of the engine's state, and the
//! engine's edits for a hand on it. Pure: the state comes in as the block's
//! values, the edits go out as parameter writes for the caller to send.

use std::collections::BTreeMap;

use crate::law::Checked;
use crate::manifest::{Manifest, PackageKind};
use crate::schema::Schema;

/// The engine's values by parameter id (a block's `params`); a missing one
/// is its default.
pub type Held = BTreeMap<String, f64>;

/// One parameter write: its id and its plain value.
pub type Edit = (String, f64);

/// The key a block's on/off travels under in [`Held`] and in edits: 1 on,
/// 0 bypassed. Not a parameter: the caller sends it as the block's bypass.
pub const BYPASS: &str = "@on";

/// The key the host's tempo travels under in [`Held`], quarter notes a
/// minute: what a view of `"@bpm"`, a synced view and a note value typed on
/// a time read. Not a parameter: a host puts it there (Session's song,
/// Signal's rig), and [`DEFAULT_TEMPO`] stands in when it doesn't.
pub const TEMPO: &str = "@bpm";

/// The tempo a panel reads when its host gives none.
pub const DEFAULT_TEMPO: f64 = 120.0;

/// The note values a note-value parameter picks from, by index (each value
/// straight, dotted and triplet, from the whole note): the order of the
/// engines' `MusicalTime::ALL`.
pub const NOTES: [&str; 21] = [
    "1/1", "1/1.", "1/1T", "1/2", "1/2.", "1/2T", "1/4", "1/4.", "1/4T", "1/8", "1/8.", "1/8T", "1/16", "1/16.", "1/16T", "1/32", "1/32.",
    "1/32T", "1/64", "1/64.", "1/64T",
];

/// The tempo `held` carries, else [`DEFAULT_TEMPO`].
#[must_use]
pub fn tempo(held: &Held) -> f64 {
    held.get(TEMPO)
        .copied()
        .filter(|bpm| bpm.is_finite() && *bpm > 0.0)
        .unwrap_or(DEFAULT_TEMPO)
}

/// Note value `index` (into [`NOTES`]) in quarter notes.
#[must_use]
pub fn note_beats(index: f64) -> f64 {
    let index = index.round().clamp(0.0, (NOTES.len() - 1) as f64) as usize;
    let straight = 4.0 / f64::from(1_u32 << (index / 3));
    straight * [1.0, 1.5, 2.0 / 3.0][index % 3]
}

/// The note value nearest to `beats` quarter notes by ear (in proportion):
/// its index into [`NOTES`].
#[must_use]
pub fn nearest_note(beats: f64) -> f64 {
    let away = |note: &f64| (note_beats(*note) / beats.max(1e-6)).ln().abs();
    (0..NOTES.len())
        .map(|i| i as f64)
        .min_by(|a, b| away(a).total_cmp(&away(b)))
        .unwrap_or_default()
}

/// A note value as typed (`1/8`, `1/8.` or `1/8d` dotted, `1/8t`
/// triplet, `1/4 dotted`), in quarter notes.
#[must_use]
pub fn typed_beats(text: &str) -> Option<f64> {
    let t = text.trim().to_ascii_lowercase();
    let (body, flavour) = if let Some(body) = t
        .strip_suffix("dotted")
        .or_else(|| t.strip_suffix('.'))
        .or_else(|| t.strip_suffix('d'))
    {
        (body, 1.5)
    } else if let Some(body) = t.strip_suffix("triplet").or_else(|| t.strip_suffix('t')) {
        (body, 2.0 / 3.0)
    } else {
        (t.as_str(), 1.0)
    };
    let (one, of) = body.trim().split_once('/')?;
    let (one, of): (f64, f64) = (one.trim().parse().ok()?, of.trim().parse().ok()?);
    (one > 0.0 && of > 0.0 && one.is_finite() && of.is_finite()).then(|| 4.0 * one / of * flavour)
}

/// Where a block's files are: its asset's path and its state, as a host
/// has them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Files {
    pub asset: Option<String>,
    pub state: Option<String>,
}

impl Files {
    /// The path a block's whole state is (a capture player's capture), when
    /// it is one and not values as JSON.
    fn path_in_state(&self) -> Option<&str> {
        let state = self.state.as_deref()?;
        let path = !state.trim().is_empty() && serde_json::from_str::<serde_json::Value>(state).is_err();
        path.then_some(state)
    }
}

/// A file chosen, as the block's change: its new asset, or its new state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileEdit {
    Asset(Option<String>),
    State(Option<String>),
}

/// How close a parameter must sit to its default to count as not set.
const AT_DEFAULT: f64 = 1e-6;

/// A package's face, checked against its effect ([`crate::check`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Face {
    manifest: Manifest,
    schema: Schema,
    size: (f64, f64),
    controls: Vec<Control>,
    selects: Option<(String, f64)>,
    extras: Vec<String>,
    views: Vec<View>,
}

/// One view, checked: what it shows of which parameter.
#[derive(Debug, Clone, PartialEq)]
pub struct View {
    pub address: String,
    pub param: String,
    pub law: Checked,
    pub range: (f64, f64),
    /// While the effect plays a note value instead, that note's length.
    pub synced: Option<Synced>,
    /// The time in quarter notes at the host's tempo, which can be moved
    /// ([`Face::move_view`]).
    pub beats: bool,
}

impl View {
    /// The parameter's `value` as this shows it.
    fn text(&self, value: f64) -> String {
        let shown = self.clamp(self.law.to_face(value));
        let decimals = match shown.abs() {
            v if v >= 100.0 => 0,
            v if v >= 10.0 => 1,
            _ => 2,
        };
        let text = format!("{shown:.decimals$}");
        if decimals == 0 {
            text
        } else {
            text.trim_end_matches('0').trim_end_matches('.').to_string()
        }
    }

    /// `text` as a number in what this shows, its unit left out: `800`,
    /// `800 Hz`, `1.2k`, `−20 %`.
    fn typed(&self, text: &str) -> Option<f64> {
        let text = text.trim().replace('−', "-");
        let end = text
            .find(|c: char| !(c.is_ascii_digit() || "+-.".contains(c)))
            .unwrap_or(text.len());
        let (number, unit) = text.split_at(end);
        let thousands = if unit.trim_start().starts_with(['k', 'K']) { 1000.0 } else { 1.0 };
        let number: f64 = number.parse().ok()?;
        Some(self.clamp(number * thousands))
    }

    fn clamp(&self, shown: f64) -> f64 {
        shown.clamp(self.range.0.min(self.range.1), self.range.0.max(self.range.1))
    }
}

/// A view's time as a note value: while parameter `when` is at `is`, the
/// length of note-value parameter `note` at the host's tempo, in seconds
/// or (`seconds` false) milliseconds.
#[derive(Debug, Clone, PartialEq)]
pub struct Synced {
    pub when: String,
    pub is: f64,
    pub note: String,
    pub seconds: bool,
}

impl Synced {
    /// A quarter note's length at the host's tempo, in the time's own unit.
    fn beat(&self, held: &Held) -> f64 {
        60.0 / tempo(held) * if self.seconds { 1.0 } else { 1000.0 }
    }
}

/// One control, checked.
#[derive(Debug, Clone, PartialEq)]
pub struct Control {
    pub address: String,
    pub label: String,
    pub range: (f64, f64),
    pub default: f64,
    pub labels: Vec<String>,
    pub log: bool,
    /// Its arc is drawn from the middle: it has two sides.
    pub bipolar: bool,
    pub unit: String,
    pub writes: Vec<(String, Checked)>,
    pub unbound: Option<String>,
    pub role: Role,
}

impl Control {
    /// Its range's lowest and highest values (a reversed dial runs high to low).
    #[must_use]
    pub fn bounds(&self) -> (f64, f64) {
        (self.range.0.min(self.range.1), self.range.0.max(self.range.1))
    }

    /// Whether it only picks what the face shows (a drawer, a page).
    #[must_use]
    pub fn is_a_page(&self) -> bool {
        self.role == Role::Local && !self.labels.is_empty()
    }

    fn clamp(&self, value: f64) -> f64 {
        let (lo, hi) = self.bounds();
        value.clamp(lo, hi)
    }
}

/// What a control does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// Writes engine parameters.
    Engine,
    /// Changes only the face (its host keeps the position).
    Local,
    /// The block's on/off ([`BYPASS`]).
    Bypass,
    /// Drawn, connected to nothing, and said why.
    Unbound,
}

/// A control's edit that wasn't made.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum Refused {
    #[error("the face has no control {address}")]
    NoControl { address: String },
    #[error("{label} isn't connected: {why}")]
    Unbound { label: String, why: String },
    #[error("\"{text}\" isn't a value of {label}")]
    Unreadable { label: String, text: String },
}

impl Face {
    pub(crate) fn new(
        manifest: Manifest,
        schema: Schema,
        size: (f64, f64),
        controls: Vec<Control>,
        selects: Option<(String, f64)>,
        extras: Vec<String>,
    ) -> Face {
        Face {
            manifest,
            schema,
            size,
            controls,
            selects,
            extras,
            views: Vec::new(),
        }
    }

    pub(crate) fn with_views(mut self, views: Vec<View>) -> Face {
        self.views = views;
        self
    }

    /// Its views: what it shows but nobody turns.
    #[must_use]
    pub fn views(&self) -> &[View] {
        &self.views
    }

    #[must_use]
    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    #[must_use]
    pub fn id(&self) -> &str {
        &self.manifest.id
    }

    #[must_use]
    pub fn kind(&self) -> PackageKind {
        self.manifest.kind
    }

    #[must_use]
    pub fn schema(&self) -> &Schema {
        &self.schema
    }

    /// The same face as its drawing for another place has it, `size` large.
    #[must_use]
    pub fn sized(&self, size: (f64, f64)) -> Face {
        Face { size, ..self.clone() }
    }

    /// Its document's size as designed.
    #[must_use]
    pub fn size(&self) -> (f64, f64) {
        self.size
    }

    #[must_use]
    pub fn controls(&self) -> &[Control] {
        &self.controls
    }

    #[must_use]
    pub fn control(&self, address: &str) -> Option<&Control> {
        self.controls.iter().find(|c| c.address == address)
    }

    /// Its meters: each Frame address and the analysis feed it shows.
    pub fn meters(&self) -> impl Iterator<Item = (&str, &str)> {
        self.manifest.meters.iter().map(|(address, feed)| (address.as_str(), feed.as_str()))
    }

    /// Its file pickers, by their action's id.
    pub fn files(&self) -> impl Iterator<Item = (&str, &crate::manifest::FileSpec)> {
        self.manifest.files.iter().map(|(key, spec)| (key.as_str(), spec))
    }

    /// The path picker `key` shows on a block holding `files`, if it has one.
    #[must_use]
    pub fn file(&self, key: &str, files: &Files) -> Option<String> {
        let spec = self.manifest.files.get(key)?;
        if spec.asset {
            let own = files.asset.clone().filter(|p| !p.is_empty());
            return own.or_else(|| files.path_in_state().map(str::to_string));
        }
        let field = spec.state.as_ref()?;
        let state: serde_json::Value = serde_json::from_str(files.state.as_deref()?).ok()?;
        state.get(field)?.as_str().map(str::to_string).filter(|p| !p.is_empty())
    }

    /// The block's change for `path` chosen in picker `key` (`None`: no file),
    /// on a block holding `files`: its asset, or its state with that one field
    /// set (the rest of the state kept).
    #[must_use]
    pub fn choose(&self, key: &str, path: Option<&str>, files: &Files) -> Option<FileEdit> {
        let spec = self.manifest.files.get(key)?;
        if spec.asset {
            // Where the block keeps it, so it never holds two.
            let in_state = files.asset.as_deref().is_none_or(str::is_empty) && files.path_in_state().is_some();
            let path = path.map(str::to_string);
            return Some(if in_state { FileEdit::State(path) } else { FileEdit::Asset(path) });
        }
        let field = spec.state.as_ref()?;
        let mut state: serde_json::Value = files
            .state
            .as_deref()
            .and_then(|s| serde_json::from_str(s).ok())
            .filter(serde_json::Value::is_object)
            .unwrap_or_else(|| serde_json::json!({}));
        match path {
            Some(path) => state[field.as_str()] = serde_json::Value::String(path.to_string()),
            None => {
                state.as_object_mut()?.remove(field);
            }
        }
        Some(FileEdit::State(Some(state.to_string())))
    }

    /// The algorithm it shows: the parameter that picks it and its value.
    #[must_use]
    pub fn selects(&self) -> Option<(&str, f64)> {
        self.selects.as_ref().map(|(param, value)| (param.as_str(), *value))
    }

    /// What every control shows of `held`, in its own units.
    #[must_use]
    pub fn values(&self, held: &Held) -> Vec<(String, f64)> {
        let views = (self.views.iter()).map(|v| (v.address.clone(), v.clamp(v.law.to_face(self.viewed(v, held)))));
        self.controls
            .iter()
            .map(|c| (c.address.clone(), self.shown(c, held)))
            .chain(views)
            .collect()
    }

    /// What view `v` reads of `held`, in its parameter's units: the tempo,
    /// a synced note's length, or the parameter.
    fn viewed(&self, v: &View, held: &Held) -> f64 {
        if v.param == TEMPO {
            return tempo(held);
        }
        match &v.synced {
            Some(s) if self.plays_notes(s, held) => {
                let beats = note_beats(self.schema.value(held, &s.note));
                if v.beats { beats } else { beats * s.beat(held) }
            }
            Some(s) if v.beats => self.schema.value(held, &v.param) / s.beat(held),
            _ => self.schema.value(held, &v.param),
        }
    }

    /// The effect's own parameter that `address` moves, by its id: a control's
    /// first write, a view's time or (while the effect plays notes) its
    /// note. A face names its controls as it likes, so this is what an
    /// envelope of one is made for. `None`: a page, or one that moves
    /// nothing.
    #[must_use]
    pub fn drives(&self, address: &str, held: &Held) -> Option<&str> {
        let view = self.views.iter().find(|v| v.beats && v.address == address);
        if let Some((v, s)) = view.and_then(|v| Some((v, v.synced.as_ref()?))) {
            return Some(if self.plays_notes(s, held) { &s.note } else { &v.param });
        }
        self.control(address)?.writes.first().map(|(param, _)| param.as_str())
    }

    fn plays_notes(&self, s: &Synced, held: &Held) -> bool {
        (self.schema.value(held, &s.when) - s.is).abs() < 0.5
    }

    /// What view `v` shows of an effect nobody has touched.
    #[must_use]
    pub fn view_default(&self, v: &View) -> f64 {
        v.law.to_face(self.viewed(v, &Held::new()))
    }

    /// The edits for the view in beats at `address` moved to `value`: the
    /// time or, while the effect plays a note value, the note nearest to it
    /// by ear (in proportion). `None`: no view that moves.
    #[must_use]
    pub fn move_view(&self, address: &str, value: f64, held: &Held) -> Option<Vec<Edit>> {
        let v = self.views.iter().find(|v| v.beats && v.address == address)?;
        let s = v.synced.as_ref()?;
        let beats = v.law.to_engine(value).max(1e-6);
        // Back to where it starts: a reset, whatever the tempo.
        if (value - self.view_default(v)).abs() < 1e-6 {
            let id = if self.plays_notes(s, held) { &s.note } else { &v.param };
            return self.schema.parameter(id).map(|p| vec![(id.clone(), p.default)]);
        }
        if self.plays_notes(s, held) {
            return Some(vec![(s.note.clone(), nearest_note(beats))]);
        }
        let p = self.schema.parameter(&v.param)?;
        Some(vec![(v.param.clone(), p.clamp(beats * s.beat(held)))])
    }

    /// What control `address` shows of `held`, in its own units.
    #[must_use]
    pub fn value(&self, address: &str, held: &Held) -> Option<f64> {
        self.control(address).map(|c| self.shown(c, held))
    }

    /// How far along its travel control `address` is at `value`, 0 to 1: as
    /// its parameter travels, or evenly over a control of the face's own.
    #[must_use]
    pub fn along(&self, address: &str, value: f64) -> Option<f64> {
        let c = self.control(address)?;
        Some(match self.travels(c) {
            Some((p, law)) => p.normalize(law.to_engine(value)).get(),
            None => (value - c.range.0) / (c.range.1 - c.range.0),
        })
    }

    /// Control `address`'s value `along` its travel, 0 to 1.
    #[must_use]
    pub fn at_travel(&self, address: &str, along: f64) -> Option<f64> {
        let c = self.control(address)?;
        let along = along.clamp(0.0, 1.0);
        Some(match self.travels(c) {
            Some((p, law)) => c.clamp(law.to_face(p.plain(parameters::Normalized::new(along)))),
            None => c.range.0 + along * (c.range.1 - c.range.0),
        })
    }

    /// The parameter whose travel a control that shows a number has.
    fn travels<'a>(&'a self, c: &'a Control) -> Option<(&'a parameters::Parameter, &'a Checked)> {
        let (param, law) = c.writes.first().filter(|_| c.labels.is_empty())?;
        Some((self.schema.parameter(param)?, law))
    }

    /// What control `c` shows: its first write's parameter read back
    /// through its law; an unbound control sits at its default.
    fn shown(&self, c: &Control, held: &Held) -> f64 {
        if c.role == Role::Bypass {
            return c.clamp(held.get(BYPASS).copied().unwrap_or(1.0));
        }
        c.writes
            .first()
            .map_or(c.default, |(param, law)| c.clamp(law.to_face(self.schema.value(held, param))))
    }

    /// The engine's edits for control `address` moved to `value` (its own
    /// units): each parameter it writes, through its law, held to the
    /// parameter's range.
    ///
    /// # Errors
    /// No such control, or one with nothing to write.
    pub fn edit(&self, address: &str, value: f64) -> Result<Vec<Edit>, Refused> {
        let c = self
            .control(address)
            .ok_or_else(|| Refused::NoControl { address: address.into() })?;
        if let Some(why) = &c.unbound {
            return Err(Refused::Unbound {
                label: c.label.clone(),
                why: why.clone(),
            });
        }
        let value = c.clamp(value);
        match c.role {
            Role::Local => return Ok(Vec::new()),
            Role::Bypass => return Ok(vec![(BYPASS.to_string(), if value >= 0.5 { 1.0 } else { 0.0 })]),
            Role::Engine | Role::Unbound => {}
        }
        Ok(c.writes
            .iter()
            .filter_map(|(param, law)| self.schema.parameter(param).map(|p| (param.clone(), p.clamp(law.to_engine(value)))))
            .collect())
    }

    /// Control `address` reset (a double-click): to the face's default.
    ///
    /// # Errors
    /// As [`Face::edit`].
    pub fn reset(&self, address: &str) -> Result<Vec<Edit>, Refused> {
        let c = self
            .control(address)
            .ok_or_else(|| Refused::NoControl { address: address.into() })?;
        self.edit(address, c.default)
    }

    /// The edits that open this face on `held`: the algorithm it shows, if
    /// another is selected. Nothing else changes: what was dialled anywhere
    /// is kept.
    #[must_use]
    pub fn enter(&self, held: &Held) -> Vec<Edit> {
        let Some((param, value)) = &self.selects else {
            return Vec::new();
        };
        let mut edits = Vec::new();
        if (self.schema.value(held, param) - value).abs() >= 0.5 {
            edits.push((param.clone(), *value));
        }
        if let Some(added) = self.under_an_added(held) {
            edits.push((added.to_owned(), 0.0));
        }
        edits
    }

    /// The parameter that has another algorithm play than this face's,
    /// whatever its own says.
    fn under_an_added(&self, held: &Held) -> Option<&str> {
        let own = self.selects.as_ref().map(|(param, _)| param.as_str())?;
        let added = self.schema.added_param().filter(|added| *added != own)?;
        self.schema.added_algorithm(held).map(|_| added)
    }

    /// Whether this face shows the algorithm `held` runs (a Pro shows any).
    #[must_use]
    pub fn shows(&self, held: &Held) -> bool {
        self.selects
            .as_ref()
            .is_none_or(|(param, value)| (self.schema.value(held, param) - value).abs() < 0.5 && self.under_an_added(held).is_none())
    }

    /// The parameters this face has no control for and doesn't ignore: none,
    /// on a Pro made for the effect as it is now.
    #[must_use]
    pub fn uncovered(&self) -> &[String] {
        &self.extras
    }

    /// The parameters set in Pro that this face has no control for: away
    /// from their defaults and not ones it ignores. They are kept and still
    /// heard; the face marks that they're there.
    #[must_use]
    pub fn pro_settings(&self, held: &Held) -> Vec<String> {
        self.extras
            .iter()
            .filter(|id| {
                let default = self.schema.parameter(id).map_or(0.0, |p| p.default);
                (self.schema.value(held, id) - default).abs() > AT_DEFAULT * default.abs().max(1.0)
            })
            .cloned()
            .collect()
    }

    /// The edits that clear [`Face::pro_settings`]: each back to its default.
    #[must_use]
    pub fn clear_pro_settings(&self, held: &Held) -> Vec<Edit> {
        self.pro_settings(held)
            .into_iter()
            .filter_map(|id| self.schema.parameter(&id).map(|p| (id, p.default)))
            .collect()
    }

    /// The view at `address`.
    #[must_use]
    pub fn view(&self, address: &str) -> Option<&View> {
        self.views.iter().find(|view| view.address == address)
    }

    /// Control or view `address`'s readout for `held`: its parameter's own text
    /// when it shows the parameter as it is, else its value in its units
    /// (its label, for a switch or a choice).
    #[must_use]
    pub fn text(&self, address: &str, held: &Held) -> Option<String> {
        if let Some(view) = self.view(address) {
            return Some(view.text(self.viewed(view, held)));
        }
        let c = self.control(address)?;
        if let Some((param, Checked::Same)) = c.writes.first()
            && c.labels.is_empty()
            && let Some(p) = self.schema.parameter(param)
        {
            return Some(p.text(self.schema.value(held, param)));
        }
        let value = self.shown(c, held);
        if let Some(label) = c.labels.get(value.round().max(0.0) as usize).filter(|_| !c.labels.is_empty()) {
            return Some(label.clone());
        }
        let decimals = if (c.range.1 - c.range.0).abs() >= 100.0 {
            0
        } else if (c.range.1 - c.range.0).abs() >= 10.0 {
            1
        } else {
            2
        };
        Some(if c.unit.is_empty() {
            format!("{value:.decimals$}")
        } else {
            format!("{value:.decimals$} {}", c.unit)
        })
    }

    /// The edits for `text` typed into control `address` (Alt+double-click,
    /// its readout, or Enter): read as its parameter would read it when it
    /// shows the parameter as it is, else as a number in its units or one of
    /// its labels. On a time (ms or s) a note value (`1/8.`) reads as its
    /// length at `tempo` (quarter notes a minute, [`tempo`]). Typed into a
    /// view, it is a number in what the view shows (`800 Hz`, `1.2k`).
    ///
    /// # Errors
    /// No such control, an unbound one, or text that isn't a value of it.
    pub fn typed(&self, address: &str, text: &str, tempo: f64) -> Result<Vec<Edit>, Refused> {
        if let Some(view) = self.view(address) {
            let parameter = self.schema.parameter(&view.param);
            let parameter = parameter.ok_or_else(|| Refused::NoControl { address: address.into() })?;
            let value = view.typed(text).ok_or_else(|| Refused::Unreadable {
                label: parameter.name.clone(),
                text: text.into(),
            })?;
            return Ok(vec![(view.param.clone(), parameter.clamp(view.law.to_engine(value)))]);
        }
        let c = self
            .control(address)
            .ok_or_else(|| Refused::NoControl { address: address.into() })?;
        let unreadable = || Refused::Unreadable {
            label: c.label.clone(),
            text: text.into(),
        };
        if let Some(beats) = typed_beats(text)
            && let Some(per_second) = self.time_scale(c)
        {
            return self.edit(address, beats * 60.0 / tempo * per_second);
        }
        if let Some((param, Checked::Same)) = c.writes.first()
            && c.labels.is_empty()
            && let Some(p) = self.schema.parameter(param)
        {
            let plain = p.parse(text).map_err(|_| unreadable())?;
            return self.edit(address, plain);
        }
        let t = text.trim();
        if let Some(at) = c.labels.iter().position(|l| l.eq_ignore_ascii_case(t)) {
            return self.edit(address, at as f64);
        }
        let number = t.strip_suffix(c.unit.as_str()).filter(|_| !c.unit.is_empty()).unwrap_or(t).trim();
        let value: f64 = number.parse().ok().filter(|v: &f64| v.is_finite()).ok_or_else(unreadable)?;
        self.edit(address, value)
    }

    /// A time control's units a second (1000 for ms, 1 for s): its
    /// parameter's, when it shows the parameter as it is, else its own.
    fn time_scale(&self, c: &Control) -> Option<f64> {
        if let Some((param, Checked::Same)) = c.writes.first()
            && let Some(p) = self.schema.parameter(param)
        {
            return match p.unit {
                parameters::Unit::Milliseconds => Some(1000.0),
                parameters::Unit::Seconds => Some(1.0),
                _ => None,
            };
        }
        match c.unit.trim() {
            "ms" => Some(1000.0),
            "s" => Some(1.0),
            _ => None,
        }
    }
}
