//! Every audio clip of a Live set, where it plays and how it is warped, one
//! JSON object a line: what a repair of an older import compares against.
//!
//! `cargo run -p daw-convert-ableton --example warp_pins -- <set.als>`
//!
//! `start` and `length` are the item's seconds on the converted timeline,
//! `pins` its `(timeline seconds, seconds into its audio)` from
//! `ableton::tempo::warp_pins`, and `keeps_pitch` the warp mode's
//! preserve-pitch.

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args().nth(1).ok_or("warp_pins <set.als>")?;
    let set = ableton::read_live_set(&path)?;
    let map = ableton::tempo::TempoMap::of(&set);
    for track in &set.audio_tracks {
        for clip in &track.arrangement_clips {
            let beats = clip.common.current_end - clip.common.current_start;
            if beats <= 0.0 {
                continue;
            }
            let start = map.seconds_at(clip.common.time);
            let length = map.span(clip.common.time, beats);
            let lead = (clip.common.current_start - clip.common.time).max(0.0);
            let loops = clip.common.loop_settings.as_ref();
            let content = loops.map_or(0.0, |l| l.loop_start + if l.loop_on { l.start_relative } else { 0.0 }) + lead;
            let pins = clip
                .is_warped
                .then(|| ableton::tempo::warp_pins(&map, &clip.warp_markers, clip.common.time, content, beats))
                .flatten()
                .unwrap_or_default();
            let pins: Vec<String> = pins
                .iter()
                .map(|(at, source)| format!("[{:.9},{:.9}]", start + at, source))
                .collect();
            let source = clip
                .sample_ref
                .as_ref()
                .and_then(|s| s.path.as_ref())
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default();
            println!(
                "{{\"track\":{:?},\"source\":{:?},\"warp_mode\":{},\"warped\":{},\"keeps_pitch\":{},\"start\":{:.9},\"length\":{:.9},\"pins\":[{}]}}",
                track.common.effective_name,
                source,
                clip.warp_mode,
                clip.is_warped,
                daw_convert_ableton::keeps_pitch(clip.warp_mode),
                start,
                length,
                pins.join(","),
            );
        }
    }
    Ok(())
}
