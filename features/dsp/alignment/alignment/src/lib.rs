//! Aligning one performance to another: the one thing a person decides
//! ([`Material`], what the two takes are, moved here from `alignment-dsp`)
//! as a parameter `parameters` describes, so that a screen or an action
//! needs no DSP.
//!
//! Alignment is an analysis: `alignment-dsp` reads both takes once and
//! answers a map from the dub's time to the reference's (anchors a host
//! writes as timing edits). Nothing of it is heard in real time, so it has
//! no engine: what plays is the edited item, through the item player. (The
//! Signal `align` block, a delay, a polarity and all-passes, is another
//! thing: lining up two mics of one drum, `LISTEN_ALIGN`'s result, a block
//! of the signal chain.)
//!
//! Old Studio had no alignment action or parameter to keep the ids of: the
//! id here is new.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::vec::Vec;

use parameters::Parameter;

/// What the two takes are, which is the only thing a user should have to
/// decide.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Material {
    /// Two mics on one source, or a copy. Rigid shift only.
    SameSource,
    /// A deliberate double of a lead vocal. Tight.
    DoubleTrack,
    /// Several singers on a harmony part. Looser, so the parts keep some
    /// of their own phrasing and do not collapse into one voice.
    BackingVocal,
    /// Acoustic guitar, piano, strings. Pitch is reliable; voicing is not.
    HarmonicInstrument,
    /// Drums, percussion, plucked bass. Transients are everything and
    /// pitch means nothing.
    Percussive,
}

impl Material {
    /// Every one, in the order of the choice.
    pub const ALL: [Material; 5] = [
        Material::SameSource,
        Material::DoubleTrack,
        Material::BackingVocal,
        Material::HarmonicInstrument,
        Material::Percussive,
    ];

    /// The one at a choice's index (anything else is a double).
    #[must_use]
    pub fn from_index(index: usize) -> Material {
        Material::ALL.get(index).copied().unwrap_or(Material::DoubleTrack)
    }

    /// Its name on the choice.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Material::SameSource => "Same Source",
            Material::DoubleTrack => "Double Track",
            Material::BackingVocal => "Backing Vocal",
            Material::HarmonicInstrument => "Harmonic Instrument",
            Material::Percussive => "Percussive",
        }
    }
}

/// The parameters' ids.
pub mod id {
    pub const MATERIAL: &str = "material";
}

/// What an alignment starts from: a doubled vocal, the job every DAW calls
/// "vocal align".
pub const DEFAULT_MATERIAL: Material = Material::DoubleTrack;

/// How many parameters there are ([`parameters`]' length).
pub const PARAMETER_COUNT: usize = 1;

/// Where parameter `id` is in [`parameters`].
#[must_use]
pub fn position(id: &str) -> Option<usize> {
    parameters().iter().position(|p| p.id == parameters::ParameterId::name(id))
}

/// The parameters an alignment is asked with.
#[must_use]
pub fn parameters() -> Vec<Parameter> {
    let names: Vec<&str> = Material::ALL.iter().map(|m| m.name()).collect();
    let default = Material::ALL.iter().position(|m| *m == DEFAULT_MATERIAL).unwrap_or(0);
    alloc::vec![Parameter {
        default: default as f64,
        ..Parameter::choice(id::MATERIAL, "Material", &names)
    }]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn its_parameter_keeps_its_rule_and_opens_on_a_double() {
        let all = parameters();
        assert_eq!(all.len(), PARAMETER_COUNT);
        assert_eq!(all[0].check(), Ok(()));
        assert_eq!(all[0].text(all[0].default), "Double Track");
        assert_eq!(all[0].step_count(), Some(5));
        assert_eq!(position(id::MATERIAL), Some(0));
        assert_eq!(position("nope"), None);
    }

    #[test]
    fn a_material_is_read_from_its_index() {
        for (n, material) in Material::ALL.iter().enumerate() {
            assert_eq!(Material::from_index(n), *material);
        }
        assert_eq!(Material::from_index(9), Material::DoubleTrack);
    }
}
