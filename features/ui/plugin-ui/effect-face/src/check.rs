//! A manifest checked against an effect's schema: a [`Face`] that can't
//! write a parameter the engine lacks, or a [`Refusal`] that says every
//! reason at once.

use std::collections::BTreeSet;
use std::fmt;

use parameters::Unit;

use crate::face::{Control, Face, Role};
use crate::law::{Checked, pair};
use crate::manifest::{ControlSpec, FORMAT, Manifest, PackageKind, Place};
use crate::schema::Schema;

/// Why a package was refused: every reason found, in the manifest's order.
#[derive(Debug, Clone, PartialEq)]
pub struct Refusal {
    /// The package's id, or its folder when the manifest has none.
    pub package: String,
    pub reasons: Vec<String>,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} refused: {}", self.package, self.reasons.join("; "))
    }
}

impl std::error::Error for Refusal {}

/// How far past a parameter's range a law may reach before the whole of it
/// counts as outside, as a share of the range (a printed scale's rounding).
/// A law reaching partly past the range is fine (a dial printed beyond what
/// the engine does is held at the engine's end); one wholly outside it is a
/// mistake.
const SLACK: f64 = 0.01;

/// How near the middle of its range a control's default counts as in it, as
/// a share of the range (a printed scale's rounding).
const EVEN: f64 = 1e-6;

/// `manifest` as a face of `schema`'s effect.
///
/// # Errors
/// Every way it can't be: a newer format or schema, another effect, an
/// unknown algorithm, parameter or feed, a law that can't run or misses
/// its parameter's range, a parameter two controls write, a Pro that
/// leaves a parameter out.
pub fn check(manifest: &Manifest, schema: &Schema) -> Result<Face, Refusal> {
    let mut reasons = Vec::new();
    let mut refuse = |reason: String| reasons.push(reason);

    if manifest.format > FORMAT {
        refuse(format!(
            "written for package format {}, and this Studio reads format {FORMAT}",
            manifest.format
        ));
    }
    if manifest.id.is_empty()
        || !manifest
            .id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '-' | '_'))
    {
        refuse(format!("its id \"{}\" is lowercase letters, digits, dots and dashes", manifest.id));
    }
    if manifest.name.trim().is_empty() {
        refuse("it has no name".into());
    }
    if !is_version(&manifest.version) {
        refuse(format!("its version \"{}\" isn't major.minor.patch", manifest.version));
    }
    if manifest.effect != schema.effect {
        refuse(format!("it is for the effect \"{}\", not \"{}\"", manifest.effect, schema.effect));
    }
    for (n, also) in manifest.also.iter().enumerate() {
        if also.effect == manifest.effect || manifest.also[..n].iter().any(|a| a.effect == also.effect) {
            refuse(format!("it names the effect \"{}\" twice", also.effect));
        }
        if also.id == manifest.id || manifest.also[..n].iter().any(|a| a.id == also.id) {
            refuse(format!("it uses the id \"{}\" twice", also.id));
        }
    }
    if manifest.schema > schema.version {
        refuse(format!(
            "it maps {}'s parameter schema {}, newer than this Studio's {}",
            schema.effect, manifest.schema, schema.version
        ));
    }
    if !is_document(&manifest.document) {
        refuse(format!("its document \"{}\" is a .frame file in the package", manifest.document));
    }
    for (n, sized) in manifest.sizes.iter().enumerate() {
        if !is_document(&sized.document) {
            refuse(format!("its document \"{}\" is a .frame file in the package", sized.document));
        }
        if dimensions(&sized.size).is_none() {
            refuse(format!("the size of {} is two numbers above zero, (width height)", sized.document));
        }
        if manifest.sizes[..n].iter().any(|s| s.place == sized.place) {
            refuse(format!("{} is a second drawing for the same place", sized.document));
        }
    }
    let size = dimensions(&manifest.size);
    if size.is_none() {
        refuse("its size is two numbers above zero, (width height)".into());
    }

    let selects = match (manifest.kind, &manifest.algorithm) {
        (PackageKind::Pro, Some(algorithm)) => {
            refuse(format!(
                "a Pro shows whichever algorithm is selected, so it names none (it names \"{algorithm}\")"
            ));
            None
        }
        (PackageKind::Pro, None) => None,
        (PackageKind::Face, None) if schema.algorithm.is_some() => {
            refuse(format!("a face names the algorithm it shows, one of {}", algorithm_names(schema)));
            None
        }
        (PackageKind::Face, None) => None,
        (PackageKind::Face, Some(algorithm)) => match schema.algorithm_value(algorithm) {
            Some((param, value)) => Some((param.to_string(), value)),
            None => {
                refuse(format!(
                    "{} has no algorithm \"{algorithm}\" (it has {})",
                    schema.effect,
                    algorithm_names(schema)
                ));
                None
            }
        },
    };

    let mut written: BTreeSet<String> = BTreeSet::new();
    let mut controls = Vec::new();
    for (address, spec) in &manifest.controls {
        let at = |what: String| format!("control {address}: {what}");
        let Some(range) = pair(&spec.range).filter(|(lo, hi)| lo.is_finite() && hi.is_finite() && lo != hi) else {
            refuse(at(
                "its range is two different finite numbers (a reversed dial runs high to low)".into()
            ));
            continue;
        };
        if spec.log && range.0.min(range.1) <= 0.0 {
            refuse(at(format!(
                "a log control's range is above zero, and it reaches {}",
                range.0.min(range.1)
            )));
        }
        if !(range.0.min(range.1)..=range.0.max(range.1)).contains(&spec.default) {
            refuse(at(format!(
                "its default {} is outside its range ({} {})",
                spec.default, range.0, range.1
            )));
        }
        if !spec.labels.is_empty() && (range.0 != 0.0 || range.1 != (spec.labels.len() - 1) as f64) {
            refuse(at(format!(
                "{} labels make its range (0 {})",
                spec.labels.len(),
                spec.labels.len() - 1
            )));
        }
        let roles =
            usize::from(!spec.writes.is_empty()) + usize::from(spec.unbound.is_some()) + usize::from(spec.local) + usize::from(spec.bypass);
        if roles != 1 {
            refuse(at(
                "it does one thing: writes parameters, or is local, or is the bypass, or is unbound with a reason".into(),
            ));
        }
        let mut writes = Vec::new();
        for write in &spec.writes {
            let Some(parameter) = schema.parameter(&write.param) else {
                refuse(at(format!("{} has no parameter \"{}\"", schema.effect, write.param)));
                continue;
            };
            if !written.insert(write.param.clone()) {
                refuse(at(format!("\"{}\" is written by another control too", write.param)));
            }
            if selects.as_ref().is_some_and(|(param, _)| *param == write.param) {
                refuse(at(format!(
                    "\"{}\" picks the algorithm, which the face selects itself",
                    write.param
                )));
            }
            let law = match Checked::new(&write.law) {
                Ok(law) => law,
                Err(why) => {
                    refuse(at(format!("writing \"{}\": {why}", write.param)));
                    continue;
                }
            };
            let (lo, hi) = (law.to_engine(range.0), law.to_engine(range.1));
            let (lo, hi) = (lo.min(hi), lo.max(hi));
            let slack = (parameter.max - parameter.min).abs() * SLACK;
            if hi < parameter.min - slack || lo > parameter.max + slack {
                refuse(at(format!(
                    "over its range it writes \"{}\" {lo:.4}…{hi:.4}, wholly outside the parameter's {}…{}",
                    write.param, parameter.min, parameter.max
                )));
            }
            if let (Unit::Choice(names), Checked::Table { values }) = (&parameter.unit, &law)
                && let Some(bad) = values.iter().find(|v| v.fract() != 0.0 || **v < 0.0 || **v >= names.len() as f64)
            {
                refuse(at(format!("{bad} isn't one of \"{}\"'s {} choices", write.param, names.len())));
            }
            writes.push((write.param.clone(), law));
        }
        controls.push(Control {
            address: address.clone(),
            label: spec.label.clone(),
            range,
            default: spec.default,
            labels: spec.labels.clone(),
            log: spec.log,
            bipolar: spec.bipolar.unwrap_or_else(|| is_even_about_default(spec, range)),
            unit: spec.unit.clone(),
            writes,
            unbound: spec.unbound.clone(),
            role: if spec.local {
                Role::Local
            } else if spec.bypass {
                Role::Bypass
            } else if spec.unbound.is_some() {
                Role::Unbound
            } else {
                Role::Engine
            },
        });
    }

    let mut views = Vec::new();
    for (address, spec) in &manifest.views {
        let at = |what: String| format!("view {address}: {what}");
        let Some(range) = pair(&spec.range).filter(|(lo, hi)| lo.is_finite() && hi.is_finite() && lo != hi) else {
            refuse(at("its range is two different finite numbers".into()));
            continue;
        };
        if spec.param != crate::face::TEMPO && schema.parameter(&spec.param).is_none() {
            refuse(at(format!("{} has no parameter \"{}\"", schema.effect, spec.param)));
            continue;
        }
        if manifest.controls.contains_key(address) || manifest.meters.contains_key(address) {
            refuse(at("a control or a meter has its address too".into()));
        }
        let synced = spec.synced.as_ref().and_then(|synced| {
            let unit = schema.parameter(&spec.param).map(|p| p.unit.clone());
            let mut fine = true;
            if !matches!(unit, Some(Unit::Milliseconds | Unit::Seconds)) {
                refuse(at(format!("only a time in ms or s can be synced, and {} isn't one", spec.param)));
                fine = false;
            }
            for param in [&synced.when, &synced.note] {
                if schema.parameter(param).is_none() {
                    refuse(at(format!("{} has no parameter \"{param}\"", schema.effect)));
                    fine = false;
                }
            }
            fine.then(|| crate::face::Synced {
                when: synced.when.clone(),
                is: synced.is.unwrap_or(1.0),
                note: synced.note.clone(),
                seconds: unit == Some(Unit::Seconds),
            })
        });
        if spec.beats && spec.synced.is_none() {
            refuse(at("only a synced time is in beats".into()));
        }
        match Checked::new(&spec.law) {
            Ok(law) => views.push(crate::face::View {
                address: address.clone(),
                param: spec.param.clone(),
                law,
                range,
                synced,
                beats: spec.beats,
            }),
            Err(why) => refuse(at(why)),
        }
    }
    for (key, spec) in &manifest.files {
        let at = |what: String| format!("file {key}: {what}");
        if spec.asset == spec.state.is_some() {
            refuse(at("it goes into the block's asset or one field of its state: one of the two".into()));
        }
        if spec.accepts.is_empty()
            || !spec
                .accepts
                .iter()
                .all(|e| !e.is_empty() && e.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()))
        {
            refuse(at("it accepts one or more lowercase extensions, without the dot (nam, wav)".into()));
        }
        if manifest.controls.contains_key(key) {
            refuse(at("a control has its address too".into()));
        }
    }
    for (address, feed) in &manifest.meters {
        if !schema.feeds.iter().any(|known| known == feed) {
            refuse(format!(
                "meter {address}: {} has no feed \"{feed}\" (it has {})",
                schema.effect,
                schema.feeds.join(", ")
            ));
        }
    }
    let has_a_picture = manifest.sizes.iter().any(|s| s.place == Place::Phone);
    if has_a_picture != manifest.phone.is_some() {
        refuse("a phone has both, a drawing and the controls under it".into());
    }
    if let Some(phone) = &manifest.phone {
        let choices = |address: &str| {
            let control = manifest.controls.get(address).map(|control| control.labels.len());
            control.or_else(|| manifest.files.contains_key(address).then_some(0))
        };
        for fault in phone.faults(&choices) {
            refuse(format!("on a phone: {fault}"));
        }
    }
    for id in &manifest.ignores {
        if schema.parameter(id).is_none() {
            refuse(format!("it ignores \"{id}\", which {} hasn't got", schema.effect));
        }
    }
    for id in &manifest.unheard {
        if schema.parameter(id).is_none() {
            refuse(format!("it leaves out \"{id}\", which {} hasn't got", schema.effect));
        } else if written.contains(id.as_str()) {
            refuse(format!("it leaves out \"{id}\", and a control writes it"));
        }
    }
    // A parameter without a control isn't refused: the effect got it after the
    // Pro was made. It's marked as a face's are ([`Face::pro_settings`]).
    if manifest.kind == PackageKind::Pro && !manifest.ignores.is_empty() {
        refuse("a Pro shows every parameter, so it ignores none".into());
    }

    if !reasons.is_empty() {
        return Err(Refusal {
            package: if manifest.id.is_empty() {
                manifest.name.clone()
            } else {
                manifest.id.clone()
            },
            reasons,
        });
    }
    let left_out = |id: &str| manifest.ignores.iter().chain(&manifest.unheard).any(|i| i == id);
    let extras = schema
        .ids()
        .filter(|id| !written.contains(*id) && !left_out(id))
        // What picks the algorithm is no setting beside the face's.
        .filter(|id| selects.as_ref().is_none_or(|(p, _)| p != id && schema.added_param() != Some(id)))
        .map(str::to_string)
        .collect();
    Ok(Face::new(
        manifest.clone(),
        schema.clone(),
        size.unwrap_or((1.0, 1.0)),
        controls,
        selects,
        extras,
    )
    .with_views(views))
}

/// Whether `spec`'s default sits in the middle of its travel: a knob with
/// two sides. A switch or a choice has none, nor has a time or a frequency
/// (a log).
fn is_even_about_default(spec: &ControlSpec, (lo, hi): (f64, f64)) -> bool {
    let middle = f64::midpoint(lo, hi);
    spec.labels.is_empty() && !spec.log && !spec.bypass && (spec.default - middle).abs() <= (hi - lo).abs() * EVEN
}

fn algorithm_names(schema: &Schema) -> String {
    schema.algorithm.as_ref().map_or_else(
        || "none".into(),
        |a| a.values.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>().join(", "),
    )
}

fn is_version(text: &str) -> bool {
    let parts: Vec<&str> = text.split('.').collect();
    parts.len() == 3 && parts.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
}

/// A size as a manifest writes it, `(width height)`.
pub fn dimensions(size: &[f64]) -> Option<(f64, f64)> {
    pair(size).filter(|(w, h)| w.is_finite() && h.is_finite() && *w > 0.0 && *h > 0.0)
}

fn is_document(path: &str) -> bool {
    std::path::Path::new(path).extension().is_some_and(|e| e == "frame")
        && !path.starts_with('/')
        && !path.split(['/', '\\']).any(|part| part == "..")
}
