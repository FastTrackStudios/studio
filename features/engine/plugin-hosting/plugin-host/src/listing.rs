//! What a track's effects and an effect's parameters look like listed, and
//! reloading a rebuilt plug-in under its instances: the old engine's
//! `FX_LIST`, `FX_PARAMS` and `FX_RELOAD` (`engine-mix/src/fx_actions.rs`
//! at `6985ad98f`), and the plug-in half of `AUTOMATION_MENU`.
//!
//! A listing is made from what the host already answers
//! ([`PluginHost::parameters`], [`PluginHost::value`],
//! [`PluginHost::value_text`]) and the track's chain (`fx_chain`): no new
//! host method. Reloading is the [`Reloading`] service, beside the host.
//!
//! [`PluginHost::parameters`]: crate::PluginHost::parameters
//! [`PluginHost::value`]: crate::PluginHost::value
//! [`PluginHost::value_text`]: crate::PluginHost::value_text
use alloc::{string::String, vec::Vec};

use parameters::{Normalized, Parameter, ParameterId, Unit};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::InstanceId;

/// One effect in a track's chain, as listed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct EffectListing {
    /// Its slot (`fx_chain::SlotId`): what names this effect and no other.
    pub slot: u64,
    /// Its place in the chain, from 1.
    pub place: u32,
    pub name: String,
    pub on: bool,
    /// How many parameters it has.
    pub parameters: u32,
    /// The running instance of a hosted plug-in, which the lifecycle
    /// actions (`plugin_host.activate`…) name; none for a built-in effect
    /// or one that couldn't be made.
    #[serde(default)]
    pub instance: Option<InstanceId>,
    /// Why its key does nothing, when it doesn't: it listens to one and
    /// nothing is sent there, or is sent one and doesn't listen. Keyed right
    /// or not keyed, this isn't here. A hosted plug-in's own sidechain switch
    /// can't be read, so nothing is said of one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_problem: Option<String>,
}

/// One parameter, as listed: what it's at, and what it can be. Every number
/// is the one its window shows, in `unit` (35 for 35 %, an EQ's real Q):
/// what `effect_settings.set_effect_settings` takes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ParameterListing {
    /// Its place in the plug-in's own order, from 0.
    pub index: u32,
    pub id: ParameterId,
    pub name: String,
    /// As the plug-in writes it (`-18.0 dB`, `Plate`).
    pub value: String,
    pub normalized: Normalized,
    /// `value` as a number in `unit`: of a choice, its place from 0.
    #[serde(default)]
    pub shown: f64,
    /// What the effect holds for it, where that isn't `shown`: the plain value
    /// `effects.set_block_parameter` takes (0.35 for 35 %, 1.414 times an
    /// EQ's Q).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<f64>,
    /// The lowest it goes, in `unit`.
    #[serde(default)]
    pub lowest: f64,
    /// The highest it goes, in `unit`.
    #[serde(default)]
    pub highest: f64,
    /// What it is when it's never been set, in `unit`.
    #[serde(default)]
    pub default: f64,
    /// `dB`, `Hz`, `%`, `ms`; `choice` or `switch`; nothing for a bare number.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub unit: String,
    /// What it does, in a line. Nothing for a hosted plug-in's, which don't say.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub about: String,
    /// A choice's names; empty otherwise, or when not asked for.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<String>,
}

impl ParameterListing {
    /// `parameter`, at `index`, holding `value` that the plug-in writes as `text`.
    pub fn of(index: u32, parameter: &Parameter, value: Normalized, text: String, with_choices: bool) -> ParameterListing {
        let choices = match (&parameter.unit, with_choices) {
            (Unit::Choice(names), true) => names.clone(),
            _ => Vec::new(),
        };
        let plain = parameter.plain(value);
        let shown = tidy(parameter.shown(plain));
        ParameterListing {
            index,
            id: parameter.id.clone(),
            name: parameter.name.clone(),
            value: text,
            normalized: value,
            shown,
            held: (!near(shown, plain)).then_some(plain),
            lowest: tidy(parameter.shown(parameter.min)),
            highest: tidy(parameter.shown(parameter.max)),
            default: tidy(parameter.shown(parameter.default)),
            unit: parameter.unit_text().into(),
            about: parameter.about.as_ref().into(),
            choices,
        }
    }

    /// Whether it's at something other than its default.
    #[must_use]
    pub fn changed(&self) -> bool {
        !near(self.shown, self.default)
    }
}

/// The same to a part in a million: what a knob's taper loses on the way.
fn near(a: f64, b: f64) -> bool {
    let apart = if a > b { a - b } else { b - a };
    let size = if b < 0.0 { -b } else { b };
    apart <= 1e-6 * if size > 1.0 { size } else { 1.0 }
}

/// `value` without what arithmetic left at its end (0.7071067811865475 as
/// 0.707107): six decimals.
fn tidy(value: f64) -> f64 {
    alloc::format!("{value:.6}").parse().unwrap_or(value)
}

/// What an effect of ours can be set to, in the song or not.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EffectDescription {
    /// Its kind: what `effects.add_block` calls it (`fts:eq`).
    pub effect: String,
    pub settings: Vec<SettingDescription>,
}

/// One setting of an effect, or several numbered alike (an EQ's bands).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SettingDescription {
    /// Its id: what it's set by. `gain_#` stands for `gain_1`, `gain_2`…
    pub id: String,
    /// The first and the last number `#` stands for.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub numbered: Vec<String>,
    pub name: String,
    pub about: String,
    /// `dB`, `Hz`, `%`, `ms`; `choice` or `switch`; nothing for a bare number.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub unit: String,
    /// The lowest it goes, in `unit`.
    pub lowest: f64,
    /// The highest it goes, in `unit`.
    pub highest: f64,
    /// What it is until it's set, in `unit`; of several that differ, the
    /// first's.
    pub default: f64,
    /// Those several don't all start there.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub defaults_differ: bool,
    /// A choice's names, in order: a choice is set by name or by its place
    /// here, from 0.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<String>,
}

impl EffectDescription {
    /// The effect called `effect` whose parameters are `all`: those kept by
    /// `filter`, the ones numbered alike once.
    #[must_use]
    pub fn of(effect: String, all: &[Parameter], filter: Option<&str>) -> EffectDescription {
        let mut settings: Vec<SettingDescription> = Vec::new();
        for parameter in all {
            let id = match &parameter.id {
                ParameterId::Name(id) => id.clone(),
                ParameterId::Number(number) => alloc::format!("{number}"),
            };
            if !keeps(filter, &parameter.name) && !keeps(filter, &id) {
                continue;
            }
            let one = SettingDescription::of(&id, parameter);
            match settings.iter_mut().find(|other| other.stands_for(&one)) {
                Some(other) => {
                    other.defaults_differ |= !near(other.default, one.default);
                    other.numbered.truncate(1);
                    other.numbered.extend(one.numbered);
                }
                None => settings.push(one),
            }
        }
        for one in &mut settings {
            // One of its kind: by its own name.
            if let [number] = one.numbered.as_slice() {
                one.id = alloc::format!("{}_{number}", one.id.trim_end_matches("_#"));
                one.numbered.clear();
            }
        }
        EffectDescription { effect, settings }
    }
}

impl SettingDescription {
    fn of(id: &str, parameter: &Parameter) -> SettingDescription {
        let pattern = parameters::unnumbered(id);
        let stem = pattern.trim_end_matches("_#");
        let number = id.strip_prefix(stem).and_then(|rest| rest.strip_prefix('_'));
        SettingDescription {
            numbered: number.map(Into::into).into_iter().collect(),
            id: pattern,
            name: parameter.name.clone(),
            about: parameter.about.as_ref().into(),
            unit: parameter.unit_text().into(),
            lowest: tidy(parameter.shown(parameter.min)),
            highest: tidy(parameter.shown(parameter.max)),
            default: tidy(parameter.shown(parameter.default)),
            defaults_differ: false,
            choices: match &parameter.unit {
                Unit::Choice(names) => names.clone(),
                _ => Vec::new(),
            },
        }
    }

    /// Whether `other` is another numbered like this one, going as far.
    fn stands_for(&self, other: &SettingDescription) -> bool {
        !other.numbered.is_empty()
            && (&self.id, &self.about, &self.unit, &self.choices) == (&other.id, &other.about, &other.unit, &other.choices)
            && near(self.lowest, other.lowest)
            && near(self.highest, other.highest)
    }
}

/// Whether `name` is kept by `filter`: it contains it, in any case (`fx_actions.rs:1175`).
pub fn keeps(filter: Option<&str>, name: &str) -> bool {
    filter.is_none_or(|filter| name.to_lowercase().contains(&filter.to_lowercase()))
}

/// What a reload did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ReloadReport {
    /// The bundle, as asked.
    pub path: String,
    /// Where the new build was loaded from: a library once loaded is never
    /// unloaded, so a copy of the bundle; the chain still names the bundle.
    pub copy: String,
    /// Instances of it on the song.
    pub instances: u32,
    pub reloaded: u32,
    /// Each instance that failed, with why. It keeps the old build.
    #[serde(default)]
    pub failed: Vec<(InstanceId, String)>,
    /// The states carried across, bytes.
    pub state_bytes: u64,
}

/// Why a reload was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum ReloadError {
    #[error("{path} isn't a plug-in bundle the host has")]
    NotABundle { path: String },
    #[error("no instance of {path} is on the song")]
    NoInstances { path: String },
}

/// Everything anyone can ask of listing and reloading. As JSON
/// `{"action": "list_effect_parameters", "slot": 4, "filter": "thresh"}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum PluginQuery {
    /// FX_LIST: the effects on a track, in chain order.
    ListEffects { track: u64 },
    /// FX_PARAMS: the parameters of the effect in `slot`: what each is at,
    /// how far it goes, its unit, its default and (one of ours) what it does.
    /// Every number is in the unit its window shows.
    ListEffectParameters {
        slot: u64,
        /// Only those whose name or id contains this.
        #[serde(default)]
        filter: Option<String>,
        /// A choice's names too.
        #[serde(default)]
        choices: bool,
        /// Only those not at their default: of a 24-band EQ, what was set.
        #[serde(default, skip_serializing_if = "core::ops::Not::not")]
        changed: bool,
    },
    /// What an effect of ours can be set to, in the song or not: each
    /// setting's id, what it does, its lowest, highest, unit, default and the
    /// names of its choices. Settings numbered alike (an EQ's bands) are one
    /// entry.
    DescribeEffect {
        /// Its kind: `eq`, `fts:comp`; `list_effect_kinds` has them all.
        effect: String,
        /// Only settings whose name or id contains this.
        #[serde(default)]
        filter: Option<String>,
    },
    /// The kinds of effect of our own, as `describe_effect` and
    /// `effects.add_block` call them.
    ListEffectKinds,
    /// FX_RELOAD: swap every instance of a rebuilt bundle, in place, for
    /// one of the new build, each keeping its state, place, switches and
    /// values, while the transport runs.
    ReloadPlugin { path: String },
    /// Open the editor window of the plug-in in `slot` (a sandboxed one's
    /// in its own process). Open already: nothing more.
    OpenEditor { slot: u64 },
    /// Close the editor window of the plug-in in `slot`.
    CloseEditor { slot: u64 },
}

/// Reloading rebuilt plug-ins. Beside [`PluginHost`](crate::PluginHost),
/// so a host that can't reload need not say so.
#[architect::service(fake)]
pub trait Reloading {
    /// Every instance whose plug-in came from the bundle at `path`, made
    /// again from the new build with its state, lifecycle and values.
    fn reload(&self, path: String) -> Result<ReloadReport, ReloadError>;
}

/// The JSON Schema of [`PluginQuery`], for the command line's and MCP's lists.
pub fn query_schema() -> schemars::Schema {
    schemars::schema_for!(PluginQuery)
}

#[cfg(test)]
mod tests {
    extern crate std;
    use alloc::vec;
    use std::string::ToString;

    use super::*;

    #[test]
    fn a_choice_lists_its_names_when_asked() {
        let wave = Parameter::choice("wave", "Wave", &["Sine", "Square"]);
        let listed = ParameterListing::of(1, &wave, Normalized::new(1.0), "Square".to_string(), true);
        assert_eq!((listed.index, listed.value.as_str(), listed.choices.len()), (1, "Square", 2));
        assert!(
            ParameterListing::of(1, &wave, Normalized::new(1.0), "Square".to_string(), false)
                .choices
                .is_empty()
        );
        let gain = Parameter::new(0, "Gain", Unit::Decibels, -60.0, 12.0, 0.0);
        assert!(
            ParameterListing::of(0, &gain, Normalized::new(0.5), "-24.0 dB".to_string(), true)
                .choices
                .is_empty()
        );
    }

    #[test]
    fn a_parameter_is_listed_in_the_numbers_its_window_shows() {
        let mix = Parameter::new("mix", "Mix", Unit::Percent, 0.0, 1.0, 1.0).with_about("How much.");
        let listed = ParameterListing::of(3, &mix, Normalized::new(0.35), "35.0 %".to_string(), false);
        assert_eq!((listed.shown, listed.held), (35.0, Some(0.35)));
        assert_eq!((listed.lowest, listed.highest, listed.default), (0.0, 100.0, 100.0));
        assert_eq!((listed.unit.as_str(), listed.about.as_str()), ("%", "How much."));
        assert!(listed.changed());
        let whole = ParameterListing::of(3, &mix, Normalized::new(1.0), "100.0 %".to_string(), false);
        assert!(!whole.changed());
        let gain = Parameter::new(0, "Gain", Unit::Decibels, -60.0, 12.0, 0.0);
        assert_eq!(
            ParameterListing::of(0, &gain, Normalized::new(0.5), String::new(), false).held,
            None,
            "held as it's shown"
        );
    }

    #[test]
    fn settings_numbered_alike_are_described_once() {
        let hertz = |id: &str, default: f64| Parameter::new(id, "Freq", Unit::Hertz, 20.0, 20_000.0, default).with_about("Where.");
        let all = vec![
            hertz("freq_1", 100.0),
            hertz("freq_2", 200.0),
            hertz("freq_3", 300.0),
            Parameter::choice("type_1", "Type", &["Bell", "Shelf"]),
            Parameter::toggle("on", "On", true),
        ];
        let described = EffectDescription::of("fts:eq".to_string(), &all, None);
        let ids: Vec<&str> = described.settings.iter().map(|one| one.id.as_str()).collect();
        assert_eq!(ids, ["freq_#", "type_1", "on"]);
        assert_eq!(described.settings[0].numbered, ["1", "3"]);
        assert!(described.settings[0].defaults_differ);
        assert_eq!(described.settings[1].choices, ["Bell", "Shelf"]);
        let only = EffectDescription::of("fts:eq".to_string(), &all, Some("TYPE"));
        assert_eq!(only.settings.len(), 1);
    }

    #[test]
    fn a_filter_keeps_names_containing_it_in_any_case() {
        assert!(keeps(None, "Threshold"));
        assert!(keeps(Some("THRESH"), "Threshold"));
        assert!(!keeps(Some("ratio"), "Threshold"));
    }

    #[test]
    fn queries_read_as_json() {
        let query: PluginQuery = serde_json::from_str(r#"{"action": "list_effect_parameters", "slot": 4}"#).unwrap();
        assert_eq!(
            query,
            PluginQuery::ListEffectParameters {
                slot: 4,
                filter: None,
                choices: false,
                changed: false
            }
        );
        assert!(query_schema().as_value().to_string().contains("reload_plugin"));
        let open: PluginQuery = serde_json::from_str(r#"{"action": "open_editor", "slot": 7}"#).unwrap();
        assert_eq!(open, PluginQuery::OpenEditor { slot: 7 });
        let _ = vec![EffectListing {
            slot: 1,
            place: 1,
            name: "Gain".to_string(),
            on: true,
            parameters: 2,
            instance: None,
            key_problem: None,
        }];
        assert!(
            ReloadError::NoInstances {
                path: "a.clap".to_string()
            }
            .to_string()
            .contains("a.clap")
        );
    }
}
