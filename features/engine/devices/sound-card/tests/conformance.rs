//! The audio device's promises, for the sound card. No automated check opens
//! the real sound card, so they're skipped, visibly; run them on purpose with
//! `cargo test -p sound-card -- --ignored` on a machine with one.

use sound_card::SoundCard;

audio_device_conformance::suite!(
    ignore = "opens the real sound card",
    SoundCard::new,
    |_: &mut SoundCard, frames: u64| std::thread::sleep(std::time::Duration::from_secs_f64(frames as f64 / 48_000.0 + 0.1))
);
