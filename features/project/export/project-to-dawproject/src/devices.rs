//! A chain's plug-ins as devices: by format and id, a VST3 with its state as
//! a `.vstpreset` in the archive (the one preset file whose format is
//! published). Studio's own effects and scripts have no device.

use base64::Engine as _;
use effect_chains::{Owner, old::Slot};
use interchange::dawproject::{BuiltinDeviceContent, Device, DeviceFormat, DeviceRole, DeviceState};
use project::ProjectState;

use crate::{Notes, Place, What};

/// How many effects `chain` holds.
pub(crate) fn blocks(chain: &signal::Chain) -> usize {
    chain.lanes.iter().map(|lane| lane.blocks.len()).sum()
}

/// `owner`'s plug-ins, in order, their states put in `files`.
pub(crate) fn of(
    project: &ProjectState,
    owner: Owner,
    place: &Place,
    files: &mut Vec<(String, Vec<u8>)>,
    notes: &mut Notes,
) -> Vec<Device> {
    let Some(chain) = project.effects.chain(owner) else {
        return Vec::new();
    };
    // A chain switched off is one whose every plug-in is.
    let playing = signal::Chain {
        bypass: false,
        ..chain.clone()
    };
    let Ok(slots) = effect_chains::slots::slots_of(&playing.with_running_macros()) else {
        notes.count(place, blocks(chain), |count| What::Effects { count });
        return Vec::new();
    };
    let (mut unlike, mut unset) = (0, 0);
    let mut devices = Vec::new();
    for slot in &slots {
        let Some(mut device) = device(slot) else {
            unlike += 1;
            continue;
        };
        device.enabled &= !chain.bypass;
        match preset(slot) {
            Some(bytes) => {
                let path = format!("plugins/{}.vstpreset", slot.id.0);
                files.push((path.clone(), bytes));
                device.state = Some(DeviceState::File(path));
            }
            None => unset += usize::from(slot.state.is_some()),
        }
        // Values set beside its state, and how much of it is heard.
        if !slot.params.is_empty() || slot.wet != 1.0 {
            unset += 1;
        }
        devices.push(device);
    }
    notes.count(place, unlike, |count| What::Effects { count });
    notes.count(place, unset, |count| What::EffectStates { count });
    devices
}

fn device(slot: &Slot) -> Option<Device> {
    let (format, id) = slot.effect.0.split_once(':')?;
    let format = match format {
        "vst3" => DeviceFormat::Vst3,
        "vst" => DeviceFormat::Vst2,
        "clap" => DeviceFormat::Clap,
        "au" | "auv3" => DeviceFormat::Au,
        _ => return None,
    };
    // A name REAPER says with its format in front.
    let name = slot.name.split_once(": ").map_or(slot.name.as_str(), |(_, name)| name);
    Some(Device {
        name: name.to_owned(),
        format,
        device_role: Some(DeviceRole::AudioFx),
        plugin_id: None,
        vendor: None,
        plugin_version: None,
        device_id: Some(id.to_owned()),
        plugin_path: None,
        enabled: slot.enabled && !slot.offline,
        loaded: true,
        parameters: Vec::new(),
        builtin_content: BuiltinDeviceContent::None,
        state: None,
    })
}

/// A VST3 slot's state as a `.vstpreset`: its header (magic, version, class
/// id, where the list is), its component's and its controller's state, and
/// the list of the two.
fn preset(slot: &Slot) -> Option<Vec<u8>> {
    let class = slot.effect.0.strip_prefix("vst3:")?;
    if class.len() != 32 || !class.is_ascii() {
        return None;
    }
    let state = base64::engine::general_purpose::STANDARD.decode(slot.state.as_deref()?).ok()?;
    let state = plugin_host::State(state);
    let (component, controller) = state.vst3_parts()?;
    const HEADER: usize = 48;
    let list = HEADER + component.len() + controller.len();
    let mut bytes = b"VST3".to_vec();
    bytes.extend_from_slice(&1i32.to_le_bytes());
    bytes.extend_from_slice(class.to_ascii_uppercase().as_bytes());
    bytes.extend_from_slice(&(list as i64).to_le_bytes());
    bytes.extend_from_slice(component);
    bytes.extend_from_slice(controller);
    bytes.extend_from_slice(b"List");
    bytes.extend_from_slice(&2i32.to_le_bytes());
    let mut at = HEADER;
    for (name, part) in [(b"Comp", component), (b"Cont", controller)] {
        bytes.extend_from_slice(name);
        bytes.extend_from_slice(&(at as i64).to_le_bytes());
        bytes.extend_from_slice(&(part.len() as i64).to_le_bytes());
        at += part.len();
    }
    Some(bytes)
}
