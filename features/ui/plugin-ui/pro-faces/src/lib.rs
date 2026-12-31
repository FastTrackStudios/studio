//! Each effect's Pro interface, generated once into a face package
//! (`cargo run -p pro-faces -- <library folder>`): its Frame document drawn
//! with frame's kit, and its manifest with a control for every one of the
//! effect contract's parameters, each writing its parameter as it is.
//!
//! The package is data afterwards: the factory copy in `face-library`
//! is what Studio reads, and a person's edited copy in their library
//! replaces it. Regenerate after a contract adds a parameter (the
//! library refuses a Pro that leaves one out).

mod eclipse;
mod eclipse_amp;
mod eclipse_bass;
mod eclipse_cab;
mod eclipse_comp;
mod eclipse_deck;
mod eclipse_deesser;
mod eclipse_delay;
mod eclipse_eq;
mod eclipse_gate;
mod eclipse_heat;
mod eclipse_levels;
mod eclipse_limiter;
mod eclipse_menu;
mod eclipse_mic;
mod eclipse_modulation;
mod eclipse_notes;
mod eclipse_phone;
mod eclipse_pitch;
mod eclipse_reverb;
mod eclipse_saturation;
mod eclipse_sound;
mod eclipse_strip;
mod eclipse_transient;
mod eclipse_trigger;
mod eclipse_tuning;
mod eclipse_unison;
pub mod hardware;
mod kit;

use std::fmt::Write as _;
use std::path::Path;

use effect_face::phone::Phone;
use frame::document::proto::Scene;
use parameters::{Parameter, ParameterId, Taper, Unit};

pub use self::eclipse_amp::{amp_sim, nam};
pub use self::eclipse_bass::enhancer;
pub use self::eclipse_cab::cab;
pub use self::eclipse_comp::comp;
pub use self::eclipse_deesser::deesser;
pub use self::eclipse_delay::delay;
pub use self::eclipse_eq::eq;
pub use self::eclipse_gate::gate;
pub use self::eclipse_limiter::{limiter, master_limiter};
pub use self::eclipse_mic::mic_modeling;
pub use self::eclipse_modulation::modulation;
pub use self::eclipse_notes::notes;
pub use self::eclipse_pitch::pitch;
pub use self::eclipse_reverb::reverb;
pub use self::eclipse_saturation::saturation;
pub use self::eclipse_transient::transient;
pub use self::eclipse_trigger::drum_trigger;
pub use self::eclipse_tuning::pitch_correction;
pub use self::eclipse_unison::unison;

/// Every effect's Pro.
#[must_use]
pub fn all() -> Vec<Pro> {
    let sounds = vec![
        comp(),
        gate(),
        deesser(),
        enhancer(),
        eq(),
        limiter(),
        master_limiter(),
        transient(),
        saturation(),
        delay(),
        reverb(),
        modulation(),
        pitch(),
        pitch_correction(),
        unison(),
        amp_sim(),
        nam(),
        cab(),
        mic_modeling(),
        drum_trigger(),
    ];
    sounds.into_iter().chain(notes()).collect()
}

/// One effect's Pro, ready to write.
pub struct Pro {
    /// The effect, as its schema names it (`comp`).
    pub effect: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub schema: u32,
    pub scene: Scene,
    pub size: (f64, f64),
    /// The same controls laid out for other places.
    pub sizes: Vec<Drawn>,
    /// Its picture on a phone, and the controls under it.
    pub phone: Option<(Drawn, Phone)>,
    pub controls: Vec<ProControl>,
    /// Each meter's Frame stream id and the effect's feed it shows.
    pub meters: Vec<(String, String)>,
    /// Its file pickers: a file the block holds (an amp's capture).
    pub files: Vec<ProFile>,
    /// What its pictures read but nobody turns (an echo picture's feedback
    /// in 0…1 while the knob shows %, the machine's family).
    pub views: Vec<ProView>,
    /// The power switch's address, the block's on/off.
    pub power: Option<String>,
}

/// The parameters of `effect` nothing in its engine hears yet: a knob for
/// one would do nothing, so its window leaves it out.
#[must_use]
pub fn unheard(effect: &str) -> &'static [&'static str] {
    match effect {
        "delay" => &[::delay::id::CHARACTER_A, ::delay::id::CHARACTER_B],
        _ => &[],
    }
}

impl Pro {
    /// Its drawings for other places than a window on a desk.
    pub fn others(&self) -> impl Iterator<Item = &Drawn> {
        self.sizes.iter().chain(self.phone.iter().map(|(picture, _)| picture))
    }
}

/// A [`Pro`] drawn again for another place, the mapping being the same.
pub struct Drawn {
    /// Where it is for, as the manifest says it (`tablet`, `strip`, `phone`).
    pub place: &'static str,
    pub scene: Scene,
    pub size: (f64, f64),
}

impl Drawn {
    pub(crate) const fn tablet(scene: Scene) -> Self {
        let on = eclipse::Screen::TABLET;
        Self {
            place: "tablet",
            scene,
            size: (on.w, on.h),
        }
    }
}

/// One view: its address, the parameter it shows, its law (as the
/// manifest writes it, `@same`, `@lookup{values (…)}`) and its range.
pub struct ProView {
    pub address: String,
    pub param: String,
    pub law: String,
    pub range: (f64, f64),
    /// While the effect plays a note value instead: the parameter that
    /// says so, its value then, and the note-value parameter.
    pub synced: Option<(String, f64, String)>,
    /// In quarter notes at the host's tempo, and a handle can move it.
    pub beats: bool,
}

/// One file picker: the action its button invokes, its label, the
/// extensions it offers, and where the file goes (`None` the block's
/// asset, else that field of its state).
pub struct ProFile {
    pub key: String,
    pub label: &'static str,
    pub accepts: &'static [&'static str],
    pub state: Option<&'static str>,
}

/// One control: its Frame address and the parameter it writes, as it is
/// or (`shown`) in a component's own units through a law.
pub struct ProControl {
    pub address: String,
    pub parameter: Parameter,
    /// A control of the face itself (which band the band controls show),
    /// not an engine parameter.
    pub local: bool,
    /// How a component that has its own units shows the parameter (its
    /// range, default and choices), and the law from them to the
    /// parameter's: the EQ graph's Q, shape and slope.
    pub shown: Option<(Parameter, String)>,
}

impl ProControl {
    #[must_use]
    pub fn id(&self) -> &str {
        match &self.parameter.id {
            ParameterId::Name(name) => name,
            ParameterId::Number(_) => "",
        }
    }

    /// A choice's or a toggle's position names.
    #[must_use]
    pub fn labels(&self) -> Vec<String> {
        match &self.parameter.unit {
            Unit::Choice(names) => names.clone(),
            Unit::Toggle => vec!["Off".into(), "On".into()],
            _ => Vec::new(),
        }
    }

    /// Whether its travel is even in ratio: a skewed time or frequency
    /// that starts above zero.
    #[must_use]
    pub fn log(&self) -> bool {
        self.parameter.min > 0.0
            && matches!(self.parameter.taper, Taper::Skewed { .. } | Taper::Logarithmic)
            && !matches!(self.parameter.unit, Unit::Ratio)
    }

    /// A 0–1 share shown as 0–100 % (or a −1…1 one as ±100 %).
    #[must_use]
    pub fn percent(&self) -> bool {
        matches!(self.parameter.unit, Unit::Percent) && self.parameter.max <= 1.0 && self.parameter.min >= -1.0
    }

    fn unit(&self) -> &str {
        if self.percent() {
            return "%";
        }
        match self.parameter.unit {
            Unit::Decibels => "dB",
            Unit::Hertz => "Hz",
            Unit::Milliseconds => "ms",
            Unit::Seconds => "s",
            Unit::Ratio => ":1",
            Unit::Semitones => "st",
            Unit::Other(ref text) if matches!(text.as_str(), "%" | "ct") => text,
            _ => "",
        }
    }
}

/// `pro`'s package in `folder`: `face.frame` (with its assets) and
/// `face.styx`.
///
/// # Errors
/// A file that can't be written.
pub fn write(pro: &Pro, folder: &Path) -> Result<(), String> {
    std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    frame::document::io::save_surface(folder.join("face.frame"), &pro.scene).map_err(|e| format!("face.frame: {e}"))?;
    for drawn in pro.others() {
        let file = format!("{}.frame", drawn.place);
        frame::document::io::save_surface(folder.join(&file), &drawn.scene).map_err(|e| format!("{file}: {e}"))?;
    }
    std::fs::write(folder.join("face.styx"), manifest(pro)).map_err(|e| format!("face.styx: {e}"))
}

/// Whether a control's arc is drawn from its middle, where its default
/// alone would tell it wrong. One that starts halfway is taken for
/// two-sided, and may be an amount all the same (a mix at 50 %, a threshold
/// at -30 dB); a gain about 0 isn't, nor a scale about 100 % (0 to 200). One
/// about 0 that starts elsewhere (an interval, an octave up) is two-sided.
fn two_sided((min, max): (f64, f64), default: f64) -> Option<bool> {
    let halfway = (default - f64::midpoint(min, max)).abs() <= (max - min) * 1e-6;
    let about_zero = min < 0.0 && max > 0.0;
    let about_whole = min == 0.0 && (max == 200.0 || max == 2.0);
    match halfway {
        true => (!about_zero && !about_whole).then_some(false),
        false => (about_zero && min == -max).then_some(true),
    }
}

/// `pro`'s manifest text.
#[must_use]
pub fn manifest(pro: &Pro) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "// Generated by `cargo run -p pro-faces`: the {} Pro, every parameter as it is.",
        pro.effect
    );
    let _ = writeln!(out, "// Edit freely; regenerating rewrites it.");
    let _ = writeln!(out, "format 1");
    let _ = writeln!(out, "id fts.{}.pro", pro.effect);
    let _ = writeln!(out, "name {}", quoted(pro.name));
    let _ = writeln!(out, "version 1.0.0");
    let _ = writeln!(out, "author FastTrackStudios");
    let _ = writeln!(out, "license CC-BY-4.0");
    let _ = writeln!(out, "description {}", quoted(pro.description));
    let _ = writeln!(out, "kind pro");
    let _ = writeln!(out, "effect {}", pro.effect);
    let _ = writeln!(out, "schema {}", pro.schema);
    let _ = writeln!(out, "document face.frame");
    let _ = writeln!(out, "size ({} {})", pro.size.0, pro.size.1);
    if let left_out @ [_, ..] = unheard(pro.effect) {
        let _ = writeln!(out, "// The engine doesn't hear these yet, so no knob says it does.");
        let _ = writeln!(out, "unheard ({})", left_out.join(" "));
    }
    if pro.others().next().is_some() {
        let _ = writeln!(out, "\nsizes (");
        for drawn in pro.others() {
            let _ = writeln!(
                out,
                "    {{place {0}, document {0}.frame, size ({1} {2})}}",
                drawn.place, drawn.size.0, drawn.size.1
            );
        }
        let _ = writeln!(out, ")");
    }
    if let Some((_, phone)) = &pro.phone {
        out.push_str(&eclipse_phone::written(phone));
    }
    let _ = writeln!(out, "\ncontrols {{");
    if let Some(power) = &pro.power {
        let _ = writeln!(
            out,
            "    {} {{\n        label Power\n        range (0 1)\n        default 1\n        bypass true\n    }}",
            quoted(power)
        );
    }
    for c in &pro.controls {
        if let Some((shown, law)) = &c.shown {
            mapped(&mut out, c, shown, law);
            continue;
        }
        let p = &c.parameter;
        let labels = c.labels();
        let (min, max) = if !labels.is_empty() {
            (0.0, (labels.len() - 1) as f64)
        } else if c.percent() {
            (p.min * 100.0, p.max * 100.0)
        } else {
            (p.min, p.max)
        };
        let default = if c.percent() { p.default * 100.0 } else { p.default };
        let _ = writeln!(out, "    {} {{", quoted(&c.address));
        let _ = writeln!(out, "        label {}", quoted(&p.name));
        let _ = writeln!(out, "        range ({} {})", number(min), number(max));
        let _ = writeln!(out, "        default {}", number(default));
        if !labels.is_empty() {
            let names: Vec<String> = labels.iter().map(|l| quoted(l)).collect();
            let _ = writeln!(out, "        labels ({})", names.join(" "));
        }
        if c.log() {
            let _ = writeln!(out, "        log true");
        } else if labels.is_empty()
            && let Some(two_sided) = two_sided((min, max), default)
        {
            let _ = writeln!(out, "        bipolar {two_sided}");
        }
        if !c.unit().is_empty() {
            let _ = writeln!(out, "        unit {}", quoted(c.unit()));
        }
        if c.local {
            let _ = writeln!(out, "        local true");
        } else if c.percent() {
            let _ = writeln!(out, "        writes ({{param {}, law @linear{{slope 0.01, at 0}}}})", c.id());
        } else {
            let _ = writeln!(out, "        writes ({{param {}}})", c.id());
        }
        let _ = writeln!(out, "    }}");
    }
    if !pro.views.is_empty() {
        let _ = writeln!(out, "}}\n\nviews {{");
        for view in &pro.views {
            let param = if view.param.starts_with('@') {
                quoted(&view.param)
            } else {
                view.param.clone()
            };
            let synced = view.synced.as_ref().map_or_else(String::new, |(when, is, note)| {
                let is = if (*is - 1.0).abs() < f64::EPSILON {
                    String::new()
                } else {
                    format!(", is {}", number(*is))
                };
                format!(", synced {{when {when}{is}, note {note}}}")
            });
            let _ = writeln!(
                out,
                "    {} {{ param {param}, law {}, range ({} {}){synced}{} }}",
                quoted(&view.address),
                view.law,
                number(view.range.0),
                number(view.range.1),
                if view.beats { ", beats true" } else { "" }
            );
        }
    }
    if !pro.files.is_empty() {
        let _ = writeln!(out, "}}\n\nfiles {{");
        for file in &pro.files {
            let accepts: Vec<&str> = file.accepts.to_vec();
            let into = file
                .state
                .map_or_else(|| "asset true".to_string(), |field| format!("state {field}"));
            let _ = writeln!(
                out,
                "    {} {{ label {}, accepts ({}), {into} }}",
                quoted(&file.key),
                quoted(file.label),
                accepts.join(" ")
            );
        }
    }
    let _ = writeln!(out, "}}\n\nmeters {{");
    for (address, feed) in &pro.meters {
        let _ = writeln!(out, "    {} {feed}", quoted(address));
    }
    let _ = writeln!(out, "}}");
    out
}

/// A control in a component's own units (`shown`), writing its parameter
/// through `law`.
fn mapped(out: &mut String, c: &ProControl, shown: &Parameter, law: &str) {
    let as_shown = ProControl {
        address: c.address.clone(),
        parameter: shown.clone(),
        local: false,
        shown: None,
    };
    let labels = as_shown.labels();
    let (min, max) = if labels.is_empty() {
        (shown.min, shown.max)
    } else {
        (0.0, (labels.len() - 1) as f64)
    };
    let _ = writeln!(out, "    {} {{", quoted(&c.address));
    let _ = writeln!(out, "        label {}", quoted(&c.parameter.name));
    let _ = writeln!(out, "        range ({} {})", number(min), number(max));
    let _ = writeln!(out, "        default {}", number(shown.default));
    if !labels.is_empty() {
        let names: Vec<String> = labels.iter().map(|l| quoted(l)).collect();
        let _ = writeln!(out, "        labels ({})", names.join(" "));
    }
    if as_shown.log() {
        let _ = writeln!(out, "        log true");
    } else if labels.is_empty()
        && let Some(two_sided) = two_sided((min, max), shown.default)
    {
        let _ = writeln!(out, "        bipolar {two_sided}");
    }
    if !as_shown.unit().is_empty() {
        let _ = writeln!(out, "        unit {}", quoted(as_shown.unit()));
    }
    if law.is_empty() {
        let _ = writeln!(out, "        writes ({{param {}}})", c.id());
    } else {
        let _ = writeln!(out, "        writes ({{param {}, law {law}}})", c.id());
    }
    let _ = writeln!(out, "    }}");
}

fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

fn number(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e15 {
        format!("{value:.0}")
    } else {
        format!("{value}")
    }
}

#[cfg(test)]
mod tests;
