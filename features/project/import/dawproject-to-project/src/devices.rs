//! A channel's devices as an effect list: a plug-in by its format and id, a
//! VST3 with the state in its `.vstpreset`. Another program's own effects
//! have no plug-in to open, and are listed.

use base64::Engine as _;
use effect_chains::BlockId;
use effect_chains::old::{EffectId, Slot};
use interchange::dawproject::{Device, DeviceFormat, DeviceState};

use crate::{Files, Notes, Place, What};

/// The ids the slots are given, from 1 over the whole project.
#[derive(Default)]
pub(crate) struct Numbers(u64);

/// `devices` in order, those the project can open.
pub(crate) fn slots(devices: &[Device], files: Files<'_>, numbers: &mut Numbers, place: &Place, notes: &mut Notes) -> Vec<Slot> {
    let mut slots = Vec::new();
    for device in devices {
        let Some(effect) = effect(device) else {
            notes.add(place, What::Device { name: device.name.clone() });
            continue;
        };
        let bytes = match &device.state {
            Some(DeviceState::File(path)) => (files.state)(path),
            Some(DeviceState::Base64(text)) => base64::engine::general_purpose::STANDARD.decode(text.trim()).ok(),
            None => None,
        };
        let state = bytes.filter(|_| device.format == DeviceFormat::Vst3).as_deref().and_then(state);
        if device.state.is_some() && state.is_none() {
            notes.add(place, What::DeviceState { name: device.name.clone() });
        }
        numbers.0 += 1;
        slots.push(Slot {
            enabled: device.enabled,
            state,
            ..Slot::new(BlockId(numbers.0), effect, device.name.clone())
        });
    }
    slots
}

/// The effect `device` is, by the id its format goes by.
fn effect(device: &Device) -> Option<EffectId> {
    let id = [&device.device_id, &device.plugin_id]
        .into_iter()
        .flatten()
        .find(|id| !id.is_empty())?;
    let format = match device.format {
        DeviceFormat::Vst3 => {
            // A class id, with or without its dashes and braces.
            let class: String = id.chars().filter(char::is_ascii_hexdigit).collect();
            return (class.len() == 32).then(|| EffectId::new(format!("vst3:{}", class.to_ascii_uppercase())));
        }
        DeviceFormat::Vst2 => "vst",
        DeviceFormat::Clap => "clap",
        DeviceFormat::Au => "au",
        _ => return None,
    };
    Some(EffectId::new(format!("{format}:{id}")))
}

/// A `.vstpreset`'s two states as a slot keeps them. After its header
/// (`VST3`, a version, the class id, where the list is) comes the list: each
/// part by its name, its place and its size.
fn state(preset: &[u8]) -> Option<String> {
    const LIST_AT: usize = 40;
    if preset.get(..4)? != b"VST3" {
        return None;
    }
    let number = |at: usize| Some(i64::from_le_bytes(preset.get(at..at.checked_add(8)?)?.try_into().ok()?));
    let place = |at: usize| usize::try_from(number(at)?).ok();
    let list = place(LIST_AT)?;
    if preset.get(list..list.checked_add(4)?)? != b"List" {
        return None;
    }
    let count = u32::from_le_bytes(preset.get(list + 4..list + 8)?.try_into().ok()?);
    let part = |name: &[u8; 4]| {
        (0..count.min(64) as usize).find_map(|n| {
            let entry = list + 8 + n * 20;
            if preset.get(entry..entry + 4)? != name {
                return None;
            }
            let at = place(entry + 4)?;
            preset.get(at..at.checked_add(place(entry + 12)?)?)
        })
    };
    let state = plugin_host::State::vst3(part(b"Comp")?, part(b"Cont").unwrap_or_default());
    Some(base64::engine::general_purpose::STANDARD.encode(&state.0))
}
