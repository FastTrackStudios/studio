use rpp::builder::TrackBuilder;

use daw_convert_rpp::fixed_lane_settings;

/// Map a PT fade-def curve byte to a REAPER fade curve. PT/the converter only
/// distinguishes linear (`0`) from curved (non-zero); curved fades map to
/// Bezier, matching the official converter's behaviour.
pub(crate) fn pt_fade_curve(curve: u8) -> rpp::types::item::FadeCurveType {
    use rpp::types::item::FadeCurveType;
    if curve == 0 { FadeCurveType::Linear } else { FadeCurveType::Bezier }
}

/// Apply the track-level fixed-lane metadata (`FIXEDLANES`/`LANENAME`/`LANEREC`)
/// for a Pro Tools track whose playlists were emitted across fixed lanes.
///
/// Shared by the audio and MIDI track paths. Lane 0 is the active playlist
/// (named after `playlist_name`, falling back to the track name when empty);
/// lanes 1..N are the alternates in order. Call only when
/// `track.has_alternate_playlists()`.
pub(crate) fn apply_fixed_lane_settings(t: TrackBuilder, track: &pro_tools::Track) -> TrackBuilder {
    let mut lane_names: Vec<String> = Vec::with_capacity(track.playlist_count());
    let active_name = if track.playlist_name.is_empty() {
        track.name.clone()
    } else {
        track.playlist_name.clone()
    };
    lane_names.push(active_name);
    for pl in &track.alternate_playlists {
        lane_names.push(pl.name.clone());
    }
    fixed_lane_settings(t, lane_names)
}

/// Emit one Pro Tools playlist's region placements as REAPER items on a single
/// track builder.
///
/// Shared by both the active playlist and every alternate (comp) playlist so
/// alternates get the SAME source/offset/fade treatment as lane 0 — see
/// [`import_protools`]. `lane` is the REAPER fixed-lane index (`LANE` token):
/// `None` for ordinary single-playlist tracks (unchanged output), `Some(n)` for
/// fixed-lane tracks where lane 0 is the active playlist and 1..N the alternates.
///
/// `regions` is the playlist's own placement list; per-track fade defs
/// (`track.fades`) are matched by timeline position, so they only attach to the
/// active playlist (alternates carry no matching fade entries — acceptable, PT
/// stores fades against the active playlist only).
#[allow(clippy::too_many_arguments)]
pub(crate) fn emit_audio_playlist(
    mut t: TrackBuilder,
    regions: &[pro_tools::TrackRegion],
    lane: Option<i32>,
    track: &pro_tools::Track,
    session: &pro_tools::ProToolsSession,
    sample_rate: f64,
    resolve_audio_path: &dyn Fn(&str) -> String,
) -> TrackBuilder {
    for tr in regions {
        if tr.region_index as usize >= session.audio_regions.len() {
            continue;
        }
        let region = &session.audio_regions[tr.region_index as usize];

        let position_secs = tr.start_pos as f64 / sample_rate;
        let length_secs = region.length as f64 / sample_rate;
        let offset_secs = region.sample_offset as f64 / sample_rate;

        if length_secs <= 0.0 {
            continue;
        }

        // Get source filename and resolve to absolute on-disk path. The region's
        // `audio_file_index` from the parser is currently unreliable, so we match
        // the region NAME against the audio file stems (PT auto-generates region
        // names like "02 LORD OF THE FIGHT (Vocals)_1-03.L" where the part before
        // the trailing "-NN.L/R" is the source filename stem).
        fn region_to_file_stem(region_name: &str) -> &str {
            let without_chan = region_name
                .strip_suffix(".L")
                .or_else(|| region_name.strip_suffix(".R"))
                .unwrap_or(region_name);
            if let Some(idx) = without_chan.rfind('-') {
                let suffix = &without_chan[idx + 1..];
                if !suffix.is_empty() && suffix.chars().all(|c| c.is_ascii_digit()) {
                    return &without_chan[..idx];
                }
            }
            without_chan
        }
        let stem = region_to_file_stem(&region.name);
        let filename = session
            .audio_files
            .iter()
            .find(|f| {
                f.filename
                    .strip_suffix(".wav")
                    .or_else(|| f.filename.strip_suffix(".WAV"))
                    .map(|s| s == stem)
                    .unwrap_or(false)
            })
            .or_else(|| {
                session.audio_files.iter().find(|f| {
                    f.filename
                        .strip_suffix(".wav")
                        .or_else(|| f.filename.strip_suffix(".WAV"))
                        .map(|s| stem.starts_with(s) || s.starts_with(stem))
                        .unwrap_or(false)
                })
            })
            .map(|f| f.filename.as_str())
            .unwrap_or("");
        let absolute_path = resolve_audio_path(filename);

        // Match fade entries to this item by timeline position. See
        // `import_protools` for the full PT 0x262f fade-def encoding notes.
        let item_start = tr.start_pos;
        let item_end = item_start.saturating_add(region.length);
        let mut fade_in_secs: Option<(f64, u8)> = None;
        let mut fade_out_secs: Option<(f64, u8)> = None;
        let tolerance: u64 = (sample_rate as u64) / 1000; // ±1 ms
        let starts_in_crossfade = regions.iter().any(|o| {
            let os = o.start_pos;
            let ol = session.audio_regions.get(o.region_index as usize).map(|r| r.length).unwrap_or(0);
            os < item_start && item_start < os.saturating_add(ol)
        });
        for f in &track.fades {
            let crossfade = f.in_length > 0 && f.out_length > 0;
            let fade_total = f.in_length.max(f.out_length);
            if fade_total == 0 {
                continue;
            }
            if f.start_pos.abs_diff(item_start) <= tolerance {
                if f.in_length > 0 {
                    fade_in_secs = Some((f.in_length as f64 / sample_rate, f.curve));
                } else if f.out_length > 0 && starts_in_crossfade {
                    fade_in_secs = Some((f.out_length as f64 / sample_rate, f.curve));
                }
            }
            let f_end = f.start_pos.saturating_add(fade_total);
            if (crossfade && f.start_pos.abs_diff(item_end) <= tolerance) || (f.out_length > 0 && f_end.abs_diff(item_end) <= tolerance) {
                let out_len = if f.out_length > 0 { f.out_length } else { f.in_length };
                fade_out_secs = Some((out_len as f64 / sample_rate, f.curve));
            }
        }

        // Strip the trailing `.L`/`.R` channel suffix so a stereo clip reads as
        // one clean stereo item, matching the official converter.
        let clip_name = region
            .name
            .strip_suffix(".L")
            .or_else(|| region.name.strip_suffix(".R"))
            .unwrap_or(&region.name);

        t = t.item(position_secs, length_secs, |item| {
            let mut item = item;
            if !absolute_path.is_empty() {
                item = item.source_wave(&absolute_path).take_name(clip_name);
            } else {
                item = item.name(clip_name);
            }
            if offset_secs > 0.0 {
                item = item.slip_offset(offset_secs);
            }
            if let Some((fi, c)) = fade_in_secs {
                item = item.fade_in(fi, pt_fade_curve(c));
            }
            if let Some((fo, c)) = fade_out_secs {
                item = item.fade_out(fo, pt_fade_curve(c));
            }
            if let Some(l) = lane {
                item = item.fixed_lane(l);
            }
            item
        });
    }
    t
}

/// Emit one Pro Tools MIDI playlist's region placements as REAPER MIDI items on
/// a single track builder.
///
/// The MIDI counterpart of [`emit_audio_playlist`]: shared by both the active
/// playlist and every alternate (comp) playlist so alternates get the SAME
/// comp-flatten / note-window / fallback-duration treatment as lane 0. `lane` is
/// the REAPER fixed-lane index (`LANE` token): `None` for ordinary
/// single-playlist tracks (unchanged output), `Some(n)` for fixed-lane tracks
/// where lane 0 is the active playlist and 1..N the alternates.
pub(crate) fn emit_midi_playlist(
    mut t: TrackBuilder,
    regions: &[pro_tools::TrackRegion],
    lane: Option<i32>,
    session: &pro_tools::ProToolsSession,
    sample_rate: f64,
) -> TrackBuilder {
    for tr in regions {
        if tr.region_index as usize >= session.midi_regions.len() {
            continue;
        }
        let region = &session.midi_regions[tr.region_index as usize];

        // Comp flatten: keep only this placement's notes — those
        // within the clip's source window `[clip_lo, note_trim)`
        // (chunk-tick space). See `TrackRegion`.
        let clip_lo = tr.clip_lo_ticks;
        let note_trim = tr.note_trim_ticks;

        let position_secs = tr.start_pos as f64 / sample_rate;
        let length_secs = region.length as f64 / sample_rate;

        if length_secs <= 0.0 || region.events.is_empty() {
            continue;
        }

        t = t.item(position_secs, length_secs, |item| {
            // `.midi(...)` adds the MIDI take; do NOT also call
            // `.source_midi()` — that would push an empty MIDI take
            // first, leaving the real data on take #1 (and REAPER
            // would render the item as silent take #0).
            let mut item = item.name(&region.name).midi(|midi| {
                // Pro Tools stores MIDI at 960,000 ticks/quarter; tell
                // the REAPER builder to use the same PPQN so positions
                // and durations don't need numeric rescaling.
                let mut midi = midi.ticks_per_qn(960_000);

                // Many PT regions store duration=0 for every event
                // (a paired note-on/note-off encoding the parser
                // doesn't fully reconstruct yet). For those events,
                // fall back to "until the next note of the same
                // pitch" so notes sustain naturally instead of
                // truncating to silence.
                const FALLBACK_DUR: u64 = 480_000; // half a quarter
                let region_end = region.length.max(FALLBACK_DUR);

                for (i, event) in region.events.iter().enumerate() {
                    if event.velocity == 0 || event.position < clip_lo || event.position >= note_trim {
                        continue;
                    }
                    let dur = if event.duration > 0 {
                        event.duration as u32
                    } else {
                        // Find the next note of the SAME pitch and
                        // end this one just before it. Failing that,
                        // use the region end, capped at one quarter.
                        let next = region.events[i + 1..].iter().find(|e| e.note == event.note).map(|e| e.position);
                        let end = next.unwrap_or(region_end);
                        let span = end.saturating_sub(event.position);
                        span.clamp(FALLBACK_DUR, 960_000) as u32
                    };
                    // Emit relative to the clip's kept-window
                    // start so notes sit inside the item, which
                    // begins `clip_lo` into the take.
                    midi = midi
                        .at(event.position.saturating_sub(clip_lo))
                        .note(0, 0, event.note, event.velocity, dur);
                }
                midi
            });
            if let Some(l) = lane {
                item = item.fixed_lane(l);
            }
            item
        });
    }
    t
}
