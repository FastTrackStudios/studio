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
}

/// One parameter, as listed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ParameterListing {
    /// Its place in the plug-in's own order, from 0.
    pub index: u32,
    pub id: ParameterId,
    pub name: String,
    /// As the plug-in writes it (`-18.0 dB`, `Plate`).
    pub value: String,
    pub normalized: Normalized,
    /// A choice's names; empty otherwise, or when not asked for.
    #[serde(default)]
    pub choices: Vec<String>,
}

impl ParameterListing {
    /// `parameter`, at `index`, holding `value` that the plug-in writes as `text`.
    pub fn of(index: u32, parameter: &Parameter, value: Normalized, text: String, with_choices: bool) -> ParameterListing {
        let choices = match (&parameter.unit, with_choices) {
            (Unit::Choice(names), true) => names.clone(),
            _ => Vec::new(),
        };
        ParameterListing {
            index,
            id: parameter.id.clone(),
            name: parameter.name.clone(),
            value: text,
            normalized: value,
            choices,
        }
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
    /// FX_PARAMS: every parameter of the effect in `slot`, those whose
    /// names contain `filter`, a choice's names when `choices`.
    ListEffectParameters {
        slot: u64,
        #[serde(default)]
        filter: Option<String>,
        #[serde(default)]
        choices: bool,
    },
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
                choices: false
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
