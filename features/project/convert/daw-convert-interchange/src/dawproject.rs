use daw_convert_rpp::reaper_color;
use rpp::RppSerialize;
use rpp::builder::ReaperProjectBuilder;

pub fn dawproject_to_rpp(path: &str) -> Result<String, Box<dyn std::error::Error>> {
    let project = interchange::dawproject::read_project(path)?;

    let mut builder = ReaperProjectBuilder::new();
    builder = builder.tempo_with_time_sig(
        project.transport.tempo,
        project.transport.numerator as i32,
        project.transport.denominator as i32,
    );

    // Markers and tempo automation from arrangement
    if let Some(ref arr) = project.arrangement {
        for (i, marker) in arr.markers.iter().enumerate() {
            builder = builder.marker(i as i32 + 1, marker.time, &marker.name);
        }

        // Tempo automation
        if !arr.tempo_automation.is_empty() {
            builder = builder.tempo_envelope(|env| {
                let mut env = env;
                for tp in &arr.tempo_automation {
                    env = env.point(tp.time, tp.bpm);
                }
                env
            });
        }
    }

    // Build tracks
    add_dawproject_tracks(&mut builder, &project.tracks, project.arrangement.as_ref());

    let rpp_project = builder.build();
    Ok(rpp_project.to_rpp_string())
}

fn add_dawproject_tracks(
    builder: &mut ReaperProjectBuilder,
    tracks: &[interchange::dawproject::Track],
    arrangement: Option<&interchange::dawproject::Arrangement>,
) {
    for track in tracks {
        let is_folder = !track.children.is_empty();
        let track_id = track.id.clone();

        // Take ownership via std::mem::replace to work around borrow issues
        let old = std::mem::replace(builder, ReaperProjectBuilder::new());
        *builder = old.track(&track.name, |t| {
            let mut t = t;

            // Mixer state from channel
            if let Some(ref ch) = track.channel {
                t = t.volume(ch.volume).pan(ch.pan);
                if ch.muted {
                    t = t.muted();
                }
                if ch.solo {
                    t = t.soloed();
                }

                // Devices/plugins
                for dev in &ch.devices {
                    if !dev.enabled {
                        continue;
                    }
                    match dev.format {
                        interchange::dawproject::DeviceFormat::Vst2 => {
                            t = t.vst(&dev.name, "");
                        }
                        interchange::dawproject::DeviceFormat::Vst3 => {
                            t = t.vst3(&dev.name, "");
                        }
                        interchange::dawproject::DeviceFormat::Clap => {
                            t = t.clap(&dev.name, "");
                        }
                        _ => {}
                    }
                }
            }

            // Color
            if let Some(ref color_hex) = track.color
                && let Some(color) = parse_hex_color(color_hex)
            {
                t = t.color(color);
            }

            if is_folder {
                t = t.folder_start();
            }

            // Find lanes for this track in the arrangement
            if let Some(arr) = arrangement {
                for lane in &arr.lanes {
                    if lane.track != track_id {
                        continue;
                    }
                    if let interchange::dawproject::LaneContent::Clips(clips) = &lane.content {
                        for clip in clips {
                            if !clip.enabled {
                                continue;
                            }
                            let pos = clip.time;
                            let len = clip.duration;
                            if len <= 0.0 {
                                continue;
                            }

                            t = t.item(pos, len, |item| {
                                let mut item = item;
                                if let Some(ref name) = clip.name {
                                    item = item.name(name);
                                }

                                match &clip.content {
                                    interchange::dawproject::ClipContent::Audio(audio) => {
                                        if let Some(ref file_ref) = audio.file {
                                            item = item.source_wave(&file_ref.path);
                                        }
                                    }
                                    interchange::dawproject::ClipContent::Notes(notes) => {
                                        item = item.source_midi().midi(|midi| {
                                            let mut midi = midi;
                                            for note in notes {
                                                let tick = (note.time * 960.0) as u64;
                                                let dur = (note.duration * 960.0) as u32;
                                                let vel = (note.velocity * 127.0) as u8;
                                                midi = midi.at(tick).note(0, note.channel, note.key, vel, dur);
                                            }
                                            midi
                                        });
                                    }
                                    _ => {}
                                }

                                // Fades
                                if let Some(fade_in) = clip.fade_in_time
                                    && fade_in > 0.0
                                {
                                    item = item.fade_in(fade_in, rpp::types::item::FadeCurveType::Linear);
                                }
                                if let Some(fade_out) = clip.fade_out_time
                                    && fade_out > 0.0
                                {
                                    item = item.fade_out(fade_out, rpp::types::item::FadeCurveType::Linear);
                                }

                                item
                            });
                        }
                    }
                }
            }

            t
        });

        // Recurse for child tracks
        if !track.children.is_empty() {
            add_dawproject_tracks(builder, &track.children, arrangement);

            // Add a folder-end marker on the last child
            // We use an empty track with folder_end to close the folder
            let old = std::mem::replace(builder, ReaperProjectBuilder::new());
            *builder = old.track("", |t| t.folder_end(1));
        }
    }
}

/// Parse a hex color string like "#FF8800" into a REAPER colour ([`reaper_color`]).
fn parse_hex_color(hex: &str) -> Option<u32> {
    let hex = hex.strip_prefix('#')?;
    if hex.len() != 6 || !hex.is_ascii() {
        return None;
    }
    let r = u32::from_str_radix(&hex[0..2], 16).ok()?;
    let g = u32::from_str_radix(&hex[2..4], 16).ok()?;
    let b = u32::from_str_radix(&hex[4..6], 16).ok()?;
    Some(reaper_color(r, g, b))
}
