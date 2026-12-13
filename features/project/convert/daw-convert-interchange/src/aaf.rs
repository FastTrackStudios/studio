use rpp::RppSerialize;
use rpp::builder::ReaperProjectBuilder;

pub fn aaf_to_rpp(path: &str) -> Result<String, Box<dyn std::error::Error>> {
    let session = interchange::aaf::read_session(path)?;

    let mut builder = ReaperProjectBuilder::new();
    builder = builder.sample_rate(session.session_sample_rate as i32);

    // Markers
    for (i, marker) in session.markers.iter().enumerate() {
        let pos_secs = marker.edit_rate.to_seconds(marker.position);
        builder = builder.marker(i as i32 + 1, pos_secs, &marker.comment);
    }

    // Tracks
    for track in &session.tracks {
        // Skip non-audio/midi tracks
        match track.kind {
            interchange::aaf::TrackKind::Audio | interchange::aaf::TrackKind::Midi => {}
            _ => continue,
        }

        builder = builder.track(&track.name, |t| {
            let mut t = t;
            for clip in &track.clips {
                let position_secs = track.edit_rate.to_seconds(clip.start_position);
                let length_secs = track.edit_rate.to_seconds(clip.length);

                if length_secs <= 0.0 {
                    continue;
                }

                match &clip.kind {
                    interchange::aaf::ClipKind::SourceClip {
                        source_file, source_start, ..
                    } => {
                        t = t.item(position_secs, length_secs, |item| {
                            let mut item = item;

                            // Strip file:/// prefix from source path
                            if let Some(path_url) = source_file {
                                let file_path = path_url
                                    .strip_prefix("file:///")
                                    .or_else(|| path_url.strip_prefix("file://"))
                                    .unwrap_or(path_url);
                                item = item.source_wave(file_path);
                            }

                            // Source offset
                            let offset_secs = track.edit_rate.to_seconds(*source_start);
                            if offset_secs > 0.0 {
                                item = item.slip_offset(offset_secs);
                            }

                            item
                        });
                    }
                    interchange::aaf::ClipKind::Filler => {
                        // Silence gap — skip
                    }
                    _ => {
                        // Transitions, operations — skip for now
                    }
                }
            }
            t
        });
    }

    let project = builder.build();
    Ok(project.to_rpp_string())
}
