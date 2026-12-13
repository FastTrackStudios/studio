use ableton::devices::BuiltinParams;
use ableton::{Device, DeviceFormat};
use rpp::builder::TrackBuilder;

pub(crate) fn add_device_to_track(mut t: TrackBuilder, device: &Device) -> TrackBuilder {
    if !device.is_on {
        return t; // Skip disabled devices
    }

    match device.format {
        DeviceFormat::Vst2 => {
            t = t.vst(&device.name, "");
        }
        DeviceFormat::Vst3 => {
            t = t.vst3(&device.name, "");
        }
        DeviceFormat::AudioUnit => {
            // REAPER on Linux doesn't support AU, skip
        }
        DeviceFormat::Builtin => {
            if let Some(ref params) = device.builtin_params {
                t = map_builtin_fx(t, params);
            }
        }
        _ => {} // MaxForLive, NoteAlgorithm, Unknown — skip
    }

    t
}

fn map_builtin_fx(mut t: TrackBuilder, params: &BuiltinParams) -> TrackBuilder {
    match params {
        BuiltinParams::Eq8(_) => {
            t = t.js("ReaEQ");
        }
        BuiltinParams::Compressor(_) | BuiltinParams::GlueCompressor(_) => {
            t = t.js("ReaComp");
        }
        BuiltinParams::Gate(_) => {
            t = t.js("ReaGate");
        }
        BuiltinParams::Limiter(_) => {
            t = t.js("ReaLimit");
        }
        BuiltinParams::Reverb(_) => {
            t = t.js("ReaVerbate");
        }
        BuiltinParams::Delay(_) | BuiltinParams::Echo(_) => {
            t = t.js("ReaDelay");
        }
        BuiltinParams::Utility(_) => {
            // Utility is just gain/phase/width — often not needed as separate FX
        }
        _ => {
            tracing::debug!("Unmapped Ableton built-in device, skipping");
        }
    }
    t
}
