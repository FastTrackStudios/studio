//! The AU host against Audio Units every Mac has (Apple's AUDelay): the
//! plug-in host's promises, and its sound through the graph's processor,
//! with no allocation in a block.
#![cfg(target_os = "macos")]

architect::rt::count_allocations!();

use crate::{AuHost, Setup};
use audio::Audio;
use parameters::Normalized;
use plugin_host::{Format, InstanceAction, PluginHost, PluginId};
use processor::{Format as Buffers, Rig};
use time::{Block, SampleRate};

const RATE: u32 = 48_000;
const BLOCK: u32 = 256;

fn host() -> AuHost {
    AuHost::new(Setup {
        editors: true,
        shown: None,
    })
}

/// Apple's AUDelay: aufx, dely, appl.
fn delay() -> PluginId {
    PluginId::new(Format::Au, "aufx.dely.appl")
}

mod promises {
    use super::*;

    plugin_host_conformance::suite!(host, delay());
}

mod sound_of_a_hosted_au {
    use super::*;

    processor_conformance::suite!(|| {
        // The host outlives every test's processor.
        let host: &'static AuHost = Box::leak(Box::new(host()));
        let instance = host.instantiate(delay()).unwrap();
        host.execute(InstanceAction::Activate {
            instance,
            rate: RATE,
            max_frames: processor_conformance::FORMAT.max_frames,
        })
        .unwrap();
        host.execute(InstanceAction::StartProcessing { instance }).unwrap();
        host.processor(instance, RATE as f32).unwrap()
    });
}

#[test]
fn a_scan_finds_apples_delay() {
    let found = host().scan(vec![Format::Au]).found;
    let delay = found.iter().find(|plugin| plugin.id == delay()).expect("AUDelay is on every Mac");
    assert_eq!(delay.vendor, "Apple");
    assert!(!delay.instrument);
}

#[test]
fn its_sound_fully_dry_is_its_input_and_a_block_never_allocates() {
    let host = host();
    let instance = host.instantiate(delay()).unwrap();
    let parameters = host.parameters(instance).unwrap();
    let mix = parameters
        .iter()
        .find(|parameter| parameter.name.to_lowercase().contains("dry"))
        .expect("a dry/wet mix")
        .id
        .clone();
    host.set_value(instance, mix, Normalized::new(0.0)).unwrap();
    host.execute(InstanceAction::Activate {
        instance,
        rate: RATE,
        max_frames: BLOCK,
    })
    .unwrap();
    host.execute(InstanceAction::StartProcessing { instance }).unwrap();
    let mut sound = host.processor(instance, RATE as f32).unwrap();
    let mut rig = Rig::new(
        &sound,
        &Buffers {
            max_frames: BLOCK,
            channels: 2,
            events: 64,
        },
    );
    let mut run = |rig: &mut Rig, n: u64| {
        rig.clear_inputs(BLOCK);
        let input = rig.input::<Audio>(0).unwrap();
        input.channel_mut(0).fill(0.25);
        input.channel_mut(1).fill(0.25);
        rig.run(&mut sound, &Block::new(n * u64::from(BLOCK), BLOCK, SampleRate::constant(RATE)));
        rig.output::<Audio>(0).unwrap().channel(0)[BLOCK as usize - 1]
    };
    run(&mut rig, 0);
    let heard = architect::rt::assert_no_alloc(|| (1..200).map(|n| run(&mut rig, n)).last().unwrap());
    assert!((heard - 0.25).abs() < 1e-3, "fully dry: {heard}");
}

/// What a VST2's chunk is turned into for the Audio Unit standing in for it
/// is a class info an Audio Unit takes; another unit's is refused.
#[test]
fn a_vst2s_chunk_is_taken_as_a_class_info() {
    let host = host();
    let instance = host.instantiate(delay()).unwrap();
    let as_delay = plugin_host::stand_in_state(b"VC2!<x/>", &delay());
    host.load_state(instance, as_delay).expect("its own codes");
    let another = plugin_host::stand_in_state(b"VC2!<x/>", &PluginId::new(Format::Au, "aumf.NPAX.NDSP"));
    assert!(host.load_state(instance, another).is_err(), "another unit's");
}
