//! Open this machine's sound card with its inputs, play silence for three
//! seconds (the input opens after the output), and say what opened: a check by hand, never a test. What the
//! inputs hear is thrown away (counted only), never kept.

use audio::AudioBuffer;
use audio_device::{AudioDevice, Config};
use sound_card::SoundCard;
use time::{Block, SampleRate};

fn main() {
    let mut card = SoundCard::new();
    let config = Config {
        rate: SampleRate::constant(48_000),
        block_frames: 256,
        channels: 2,
        inputs: 2,
    };
    let silence = |_: &Block, _: u64, _: &AudioBuffer, out: &mut AudioBuffer| {
        for channel in out.channels_mut() {
            channel.fill(0.0);
        }
    };
    match card.open(config, Box::new(silence)) {
        Ok(()) => {
            std::thread::sleep(std::time::Duration::from_secs(3));
            let status = card.status();
            println!(
                "opened: {} inputs named {:?}; {} frames, {} xruns, latency in {} out {} frames, input dropped {}",
                config.inputs,
                card.input_names().len(),
                status.frames,
                status.xruns,
                status.latency.input_frames,
                status.latency.output_frames,
                status.input_dropped
            );
        }
        Err(why) => println!("didn't open: {why}"),
    }
}
