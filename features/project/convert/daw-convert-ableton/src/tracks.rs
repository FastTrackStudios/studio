use rpp::builder::{ItemBuilder, TrackBuilder};

use crate::colour::ableton_color_to_rgb;
use crate::devices::add_device_to_track;
use crate::warp::{keeps_pitch, warped_item};

pub(crate) fn apply_common_track_props(t: TrackBuilder, common: &ableton::TrackCommon) -> TrackBuilder {
    let mut t = t.volume(common.mixer.volume).pan(common.mixer.pan);

    if common.color != 0 {
        t = t.color(ableton_color_to_rgb(common.color));
    }

    if !common.mixer.speaker_on {
        t = t.muted();
    }

    t
}

pub(crate) fn build_audio_track(t: TrackBuilder, track: &ableton::AudioTrack, map: &ableton::tempo::TempoMap) -> TrackBuilder {
    let mut t = apply_common_track_props(t, &track.common);

    // Arrangement clips → items, placed in seconds.
    for clip in &track.arrangement_clips {
        let beats = clip.common.current_end - clip.common.current_start;
        if beats <= 0.0 {
            continue;
        }
        let position = map.seconds_at(clip.common.time);
        let length = map.span(clip.common.time, beats);
        t = t.item(position, length, |item| build_audio_item(item, clip, map, length));
    }

    // FX / Devices
    for device in &track.common.devices {
        t = add_device_to_track(t, device);
    }

    t
}

fn build_audio_item(item: ItemBuilder, clip: &ableton::AudioClip, map: &ableton::tempo::TempoMap, length: f64) -> ItemBuilder {
    let mut item = item.name(&clip.common.name);

    // Audio source
    if let Some(ref sr) = clip.sample_ref
        && let Some(ref path) = sr.path
    {
        item = item.source_wave(path.to_string_lossy().into_owned());
    }

    // Where in its file the clip starts, and how fast it plays it. Live
    // gives an arrangement clip's region in absolute beats (`CurrentStart`
    // is where the region starts on the timeline, `Time` where the clip
    // does), and where its content starts as `LoopStart`: clip beats for a
    // warped clip, read through its warp markers, and seconds into the file
    // for an unwarped one, which plays its audio as recorded.
    let lead = (clip.common.current_start - clip.common.time).max(0.0);
    let beats = clip.common.current_end - clip.common.current_start;
    let loops = clip.common.loop_settings.as_ref();
    let pins = clip.is_warped.then(|| {
        let content = loops.map_or(0.0, |l| l.loop_start + if l.loop_on { l.start_relative } else { 0.0 }) + lead;
        ableton::tempo::warp_pins(map, &clip.warp_markers, clip.common.time, content, beats)
    });
    match pins.flatten() {
        Some(pins) if length > 0.0 && pins.len() >= 2 => item = warped_item(item, &pins).preserve_pitch(keeps_pitch(clip.warp_mode)),
        _ => {
            let content = loops.map_or(0.0, |l| l.loop_start);
            let offset = content + lead * 60.0 / map.bpm_at(clip.common.time);
            if offset > 0.0 {
                item = item.slip_offset(offset);
            }
        }
    }
    let beat_seconds = 60.0 / map.bpm_at(clip.common.time);

    // Pitch
    if clip.pitch_coarse != 0.0 {
        item = item.pitch(clip.pitch_coarse);
    }

    // Fades
    if let Some(ref fades) = clip.fades {
        // Live's fades are in beats.
        if fades.fade_in_length > 0.0 {
            item = item.fade_in(fades.fade_in_length * beat_seconds, rpp::types::item::FadeCurveType::Linear);
        }
        if fades.fade_out_length > 0.0 {
            item = item.fade_out(fades.fade_out_length * beat_seconds, rpp::types::item::FadeCurveType::Linear);
        }
    }

    item
}

pub(crate) fn build_midi_track(t: TrackBuilder, track: &ableton::MidiTrack, map: &ableton::tempo::TempoMap) -> TrackBuilder {
    let mut t = apply_common_track_props(t, &track.common);

    // Arrangement MIDI clips, placed in seconds (their notes stay in ticks:
    // REAPER reads those through the tempo map itself).
    for clip in &track.arrangement_clips {
        let beats = clip.common.current_end - clip.common.current_start;
        if beats <= 0.0 {
            continue;
        }
        let position = map.seconds_at(clip.common.time);
        let length = map.span(clip.common.time, beats);
        t = t.item(position, length, |item| build_midi_item(item, clip));
    }

    // FX / Devices
    for device in &track.common.devices {
        t = add_device_to_track(t, device);
    }

    t
}

fn build_midi_item(item: ItemBuilder, clip: &ableton::MidiClip) -> ItemBuilder {
    let item = item.name(&clip.common.name);

    // Build MIDI source from key tracks
    item.source_midi().midi(|midi| {
        let mut midi = midi;
        for kt in &clip.key_tracks {
            for note in &kt.notes {
                if !note.is_enabled {
                    continue;
                }
                // Convert beat-relative time to ticks (960 tpqn default)
                let tick_pos = (note.time * 960.0) as u64;
                let tick_dur = (note.duration * 960.0) as u64;
                midi = midi.at(tick_pos).note(0, 0, kt.midi_key, note.velocity, tick_dur as u32);
            }
        }
        midi
    })
}
