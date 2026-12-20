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

/// Where a block's files are: its asset's path and its state, as a host
/// has them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Files {
    pub asset: Option<String>,
    pub state: Option<String>,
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
            return files.asset.clone().filter(|p| !p.is_empty());
        }
        let field = spec.state.as_ref()?;
        let state: serde_json::Value = serde_json::from_str(files.state.as_deref()?).ok()?;
        state.get(field)?.as_str().map(str::to_string).filter(|p| !p.is_empty())
    }

    /// The block's change for `path` chosen in picker `key`, on a block
    /// holding `files`: its asset, or its state with that one field set (the
    /// rest of the state kept).
    #[must_use]
    pub fn choose(&self, key: &str, path: &str, files: &Files) -> Option<FileEdit> {
        let spec = self.manifest.files.get(key)?;
        if spec.asset {
            return Some(FileEdit::Asset(Some(path.to_string())));
        }
        let field = spec.state.as_ref()?;
        let mut state: serde_json::Value = files.state.as_deref().and_then(|s| serde_json::from_str(s).ok()).filter(serde_json::Value::is_object).unwrap_or_else(|| serde_json::json!({}));
        state[field.as_str()] = serde_json::Value::String(path.to_string());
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
        let views = self.views.iter().map(|v| {
            let (lo, hi) = (v.range.0.min(v.range.1), v.range.0.max(v.range.1));
            (v.address.clone(), v.law.to_face(self.schema.value(held, &v.param)).clamp(lo, hi))
        });
        self.controls.iter().map(|c| (c.address.clone(), self.shown(c, held))).chain(views).collect()
    }

    /// What control `c` shows: its first write's parameter read back
    /// through its law; an unbound control sits at its default.
    fn shown(&self, c: &Control, held: &Held) -> f64 {
        if c.role == Role::Bypass {
            return c.clamp(held.get(BYPASS).copied().unwrap_or(1.0));
        }
        c.writes.first().map_or(c.default, |(param, law)| {
            c.clamp(law.to_face(self.schema.value(held, param)))
        })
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
        match &self.selects {
            Some((param, value)) if (self.schema.value(held, param) - value).abs() >= 0.5 => vec![(param.clone(), *value)],
            _ => Vec::new(),
        }
    }

    /// Whether this face shows the algorithm `held` runs (a Pro shows any).
    #[must_use]
    pub fn shows(&self, held: &Held) -> bool {
        self.selects
            .as_ref()
            .is_none_or(|(param, value)| (self.schema.value(held, param) - value).abs() < 0.5)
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

    /// Control `address`'s readout for `held`: its parameter's own text
    /// when it shows the parameter as it is, else its value in its units
    /// (its label, for a switch or a choice).
    #[must_use]
    pub fn text(&self, address: &str, held: &Held) -> Option<String> {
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
    /// its labels.
    ///
    /// # Errors
    /// No such control, an unbound one, or text that isn't a value of it.
    pub fn typed(&self, address: &str, text: &str) -> Result<Vec<Edit>, Refused> {
        let c = self
            .control(address)
            .ok_or_else(|| Refused::NoControl { address: address.into() })?;
        let unreadable = || Refused::Unreadable {
            label: c.label.clone(),
            text: text.into(),
        };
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
}
