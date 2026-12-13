use daw_convert_rpp::{ConvertedFx, deterministic_guid, reaper_color};
use rpp::RppSerialize;
use rpp::builder::ReaperProjectBuilder;

use crate::ConvertFx;
use crate::colour::pt_color_to_rgb;
use crate::playlists::{apply_fixed_lane_settings, emit_audio_playlist, emit_midi_playlist};

pub(crate) fn import_protools(
    path: &str,
    audio_base: Option<&str>,
    convert_fx: ConvertFx<'_>,
) -> Result<String, Box<dyn std::error::Error>> {
    let session = pro_tools::read_session(path, 48000)?;
    let sample_rate = session.session_sample_rate as f64;

    // Pro Tools stores audio files in `Audio Files/` next to the .ptx.
    // Resolve a bare filename ("kick.wav") to the on-disk absolute path so
    // REAPER items point at real audio instead of dangling-source stubs.
    // `audio_base` overrides the .ptx directory for path emission (used when
    // the .rpp will be opened on a different machine than the .ptx was read).
    let session_dir = match audio_base {
        Some(b) => std::path::PathBuf::from(b),
        None => std::path::Path::new(path)
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| std::path::PathBuf::from(".")),
    };
    // When a base override is given the files aren't local, so skip the
    // `.exists()` probes and always emit `<base>/Audio Files/<file>`.
    let force_emit = audio_base.is_some();
    let audio_files_dir = session_dir.join("Audio Files");
    let resolve_audio_path = |filename: &str| -> String {
        if filename.is_empty() {
            return String::new();
        }
        // Already absolute → use as-is.
        let p = std::path::Path::new(filename);
        if p.is_absolute() {
            return filename.to_string();
        }
        // Try Audio Files/ subdir first (the standard layout).
        let in_audio = audio_files_dir.join(filename);
        if force_emit || in_audio.exists() {
            return in_audio.to_string_lossy().into_owned();
        }
        // Fall back to session dir.
        let in_session = session_dir.join(filename);
        if in_session.exists() {
            return in_session.to_string_lossy().into_owned();
        }
        // Last resort: emit the Audio Files/ path even if the file is
        // missing — REAPER will show a "missing media" item rather than
        // an empty one, and the user can relink.
        in_audio.to_string_lossy().into_owned()
    };

    let mut builder = ReaperProjectBuilder::new();
    builder = builder.sample_rate(session.session_sample_rate as i32);

    // Initial tempo + time signature
    //
    // Pro Tools stores BPM relative to the click note value (encoded in
    // `ticks_per_beat`: 960000 = quarter, 480000 = eighth, 1440000 = dotted-quarter, etc.).
    // REAPER always interprets tempo as quarter-note BPM regardless of time signature.
    // Convert: reaper_bpm = pt_bpm × (pt_tpb / 960000).
    fn pt_bpm_to_reaper(pt_bpm: f64, pt_tpb: u64) -> f64 {
        if pt_tpb == 0 {
            pt_bpm
        } else {
            pt_bpm * (pt_tpb as f64 / 960_000.0)
        }
    }
    let init_tpb = session.tempo_events.first().map(|t| t.ticks_per_beat).unwrap_or(960_000);
    let init_bpm = pt_bpm_to_reaper(session.bpm, init_tpb);
    let (init_num, init_den) = session
        .meter_events
        .first()
        .map(|m| (m.numerator as i32, m.denominator as i32))
        .unwrap_or((4, 4));
    builder = builder.tempo_with_time_sig(init_bpm, init_num, init_den);

    // Tempo / meter envelope — emit only if there's more than one change.
    let has_tempo_changes = session.tempo_events.len() > 1;
    let has_meter_changes = session.meter_events.len() > 1;
    if has_tempo_changes || has_meter_changes {
        // Merge tempo + meter events on a single timeline keyed by sample position.
        // At each point we know the active (bpm, num, den); emit one envelope point.
        let mut positions: Vec<u64> = session
            .tempo_events
            .iter()
            .map(|t| t.sample_start)
            .chain(session.meter_events.iter().map(|m| m.sample_start))
            .collect();
        positions.sort_unstable();
        positions.dedup();

        builder = builder.tempo_envelope(|mut env| {
            let mut cur_bpm = init_bpm;
            let mut cur_num = init_num;
            let mut cur_den = init_den;
            for sample_pos in positions {
                if let Some(t) = session.tempo_events.iter().find(|t| t.sample_start == sample_pos) {
                    cur_bpm = pt_bpm_to_reaper(t.bpm, t.ticks_per_beat);
                }
                let meter_changed = session
                    .meter_events
                    .iter()
                    .find(|m| m.sample_start == sample_pos)
                    .map(|m| {
                        cur_num = m.numerator as i32;
                        cur_den = m.denominator as i32;
                    })
                    .is_some();
                let pos_secs = sample_pos as f64 / sample_rate;
                env = if meter_changed {
                    env.point_with_time_sig(pos_secs, cur_bpm, cur_num, cur_den)
                } else {
                    env.point(pos_secs, cur_bpm)
                };
            }
            env
        });
    }

    // Markers (Pro Tools Memory Locations). PT stores each marker's colour
    // directly; REAPER's MARKER colour int is `0x01000000 | (b<<16)|(g<<8)|r`
    // (Win32 RGB() order, the `0x01000000` flag = "use custom colour"), as
    // the track palette above writes it. The same bytes as the official
    // converter writes (INTRO → 0x01FF7CD6: red 0xD6, green 0x7C, blue 0xFF).
    for marker in &session.markers {
        let pos_secs = marker.sample_pos as f64 / sample_rate;
        let color = marker
            .color_rgb
            .map(|(r, g, b)| reaper_color(r.into(), g.into(), b.into()) as i32)
            .unwrap_or(0);
        builder = builder.marker_with_color(marker.number as i32, pos_secs, &marker.name, color);
    }

    // Build the unified track-emission order from PT's 0x251a display order
    // (`Track.display_order`). PT interleaves audio, MIDI, master and
    // folder/divider tracks in one on-screen list; emitting audio-then-MIDI
    // (or sorting by channel index) scrambles that. We assemble one merged
    // list — applying stereo-sibling dedup to the audio side first — then
    // stable-sort it by display order so the REAPER layout matches the source.
    #[derive(Clone, Copy)]
    enum Src {
        Audio,
        Midi,
    }
    struct Emit {
        src: Src,
        idx: usize,
        is_stereo: bool,
    }
    let mut emit: Vec<Emit> = Vec::new();
    // Pro Tools stores stereo tracks as TWO consecutive entries (one per
    // channel) sharing the same `name`, referencing the same stereo source via
    // `.L` / `.R` region siblings. Skip the R-channel sibling so we emit ONE
    // REAPER track per stereo pair.
    let mut i = 0;
    while i < session.audio_tracks.len() {
        let is_stereo = session
            .audio_tracks
            .get(i + 1)
            .map(|next| next.name == session.audio_tracks[i].name)
            .unwrap_or(false);
        emit.push(Emit {
            src: Src::Audio,
            idx: i,
            is_stereo,
        });
        i += if is_stereo { 2 } else { 1 };
    }
    for j in 0..session.midi_tracks.len() {
        emit.push(Emit {
            src: Src::Midi,
            idx: j,
            is_stereo: false,
        });
    }
    // Stable sort by PT display order. Tracks that didn't match a 0x251a entry
    // carry `u32::MAX` and sink to the bottom, keeping their relative order.
    emit.sort_by_key(|e| match e.src {
        Src::Audio => session.audio_tracks[e.idx].display_order,
        Src::Midi => session.midi_tracks[e.idx].display_order,
    });

    // Compute REAPER folder open/close from PT's reconstructed `folder_depth`
    // (0 = top level) over the merged emission order. PT's per-track depth and
    // folder-parent flag come from the `0x210b`/`0x210c` group decode in
    // dawfile-protools (see `Track::folder_depth` / `Track::is_folder`).
    //
    // REAPER models folders implicitly: a folder PARENT carries `ISBUS 1 1`
    // (handled below via `folder_start()`), and the LAST track in a folder
    // carries `ISBUS 2 -N` to pop N levels (`folder_end(N)`). We walk the
    // emission order tracking the current depth; whenever the NEXT track is
    // shallower (or we hit the end) the current track closes the difference.
    //
    // Folder parents are depth `d` and their children depth `d+1`; a leaf at
    // depth `d` that is the last before a return to depth `d-k` closes `k`
    // levels. Sessions with no `0x210c` groups have all-zero depth → no
    // folders, matching the official converter's flattening of PT "divider"
    // tracks.
    let depths: Vec<u32> = emit
        .iter()
        .map(|e| match e.src {
            Src::Audio => session.audio_tracks[e.idx].folder_depth,
            Src::Midi => session.midi_tracks[e.idx].folder_depth,
        })
        .collect();
    let folder_end_levels: Vec<i32> = {
        let n = depths.len();
        let mut ends = vec![0i32; n];
        for i in 0..n {
            let next = depths.get(i + 1).copied().unwrap_or(0);
            if depths[i] > next {
                ends[i] = (depths[i] - next) as i32;
            }
        }
        ends
    };
    // A track OPENS a REAPER folder only when the following track is deeper.
    // We drive folder-open off the reconstructed depth — NOT the raw
    // `is_folder` role byte — so PT "divider" folder-parents that have no
    // children (empty `0x210c`, e.g. the ALL THAT I AM session) stay flat,
    // matching the official converter instead of opening a folder that never
    // closes and swallows every later track.
    let folder_starts: Vec<bool> = (0..depths.len())
        .map(|i| depths.get(i + 1).copied().unwrap_or(0) > depths[i])
        .collect();

    // PT track comments are emitted as SWS/S&M Track Notes (a project-level
    // <EXTENSIONS> block keyed by track GUID), matching the official converter.
    // Collected here and appended after the project is serialized.
    let mut track_notes: Vec<(String, String)> = Vec::new();

    // PT's Master track (kind 0x05) is emitted as a normal REAPER track (REAPER's
    // own master is implicit). We tag its GUID in an <EXTENSIONS> block so a
    // future native RPP→PTX writer can round-trip it back to a PT Master rather
    // than a regular track/bus. Collected here, injected after serialization.
    let mut master_guids: Vec<String> = Vec::new();

    // Converted plugin FX, keyed by owning track name. Each entry is the raw
    // `<VST …>` block + preset name produced by the plugin bridge (e.g.
    // Omnisphere state transplanted into a Reaper VST3 chunk).
    // Normalize a track name by stripping a trailing ".NN" playlist suffix,
    // for fuzzy matching when the emitted RPP track name carries a playlist
    // suffix the PT plugin container's name does not.
    fn norm_track_name(name: &str) -> &str {
        match name.rsplit_once('.') {
            Some((base, suf)) if !suf.is_empty() && suf.chars().all(|c| c.is_ascii_digit()) => base,
            _ => name,
        }
    }
    // Pending converted plugins (track_name, fx). Claimed at most once per
    // emitted track: prefer an exact track-name match, then a normalized one.
    let mut pending_fx: Vec<(String, Option<ConvertedFx>)> = session
        .plugin_states
        .iter()
        .filter_map(|ps| convert_fx(ps).map(|fx| (ps.track_name.clone(), Some(fx))))
        .collect();
    // Claim the FX for a track: exact name match first, else normalized.
    let mut claim_fx = |track_name: &str| -> Vec<ConvertedFx> {
        if let Some(slot) = pending_fx.iter_mut().find(|(n, fx)| fx.is_some() && n == track_name) {
            return slot.1.take().into_iter().collect();
        }
        if let Some(slot) = pending_fx
            .iter_mut()
            .find(|(n, fx)| fx.is_some() && norm_track_name(n) == norm_track_name(track_name))
        {
            return slot.1.take().into_iter().collect();
        }
        Vec::new()
    };

    for (plan_idx, e) in emit.iter().enumerate() {
        let end_levels = folder_end_levels[plan_idx];
        let is_folder_start = folder_starts[plan_idx];
        match e.src {
            Src::Audio => {
                let track = &session.audio_tracks[e.idx];
                let is_stereo = e.is_stereo;
                // REAPER track names must be clean; the PT output assignment
                // (`track.output`, e.g. "Analog 1-2"/"Bus 1") is routing, not part of
                // the name. Routing-to-bus emission is a separate follow-on.
                let display_name = track.name.clone();
                let track_guid = deterministic_guid(&format!("pt:{}:{}", plan_idx, track.name));
                if !track.comment.is_empty() {
                    track_notes.push((track_guid.clone(), track.comment.clone()));
                }
                if track.is_master {
                    master_guids.push(track_guid.clone());
                }
                builder = builder.track(&display_name, |t| {
                    let mut t = t.guid(&track_guid).automation_mode(rpp::types::track::AutomationMode::Read);
                    if is_folder_start {
                        t = t.folder_start();
                    }
                    // Apply per-track mix state from PT's 0x1029 block.
                    // Volume is in 0.1 dB units (centibel); ≤ -1440 means -∞.
                    // Pan is -100..+100. For STEREO PT tracks the stored "pan" is the
                    // left-channel pan (defaults to -100 = full-left, the natural
                    // state), NOT a balance adjustment. REAPER's default stereo-pan
                    // mode would interpret pan = -1 as "mute the right channel", so
                    // for stereo we emit pan = 0 (centered balance) regardless.
                    let linear_vol = if track.volume_centibel <= -1440 {
                        0.0
                    } else {
                        10f64.powf(track.volume_centibel as f64 / 200.0)
                    };
                    let reaper_pan = if is_stereo {
                        0.0
                    } else {
                        (track.pan as f64 / 100.0).clamp(-1.0, 1.0)
                    };
                    let mut t = t.volume(linear_vol).pan(reaper_pan);
                    // Mute via `0x1029 +5`. Accurate for the LORD family stems +
                    // ClickPrint + Inst stack; over-reports on SYZ / AC GTR / El
                    // Gtr / Bass Demo where the byte is set but PT shows audible.
                    // See `lord_of_the_fight_mute_pattern` test for the diff.
                    if track.mute {
                        t = t.muted();
                    }
                    if let Some(rgb) = pt_color_to_rgb(track.color_byte) {
                        t = t.color(rgb);
                    }
                    // Preserve PT track view height (px) so the track keeps its
                    // shape on round-trip. 0 = not parsed → leave Reaper default.
                    if track.height_px > 0 {
                        t = t.height(track.height_px as i32);
                    }
                    // Volume / mute automation envelopes (parsed from 0x260a[0]
                    // / 0x260a[1]). Volume points are centibel → linear gain
                    // (1.0 = 0 dB). Mute points are step/square (Reaper MUTEENV:
                    // 0 = muted, 1 = audible).
                    if !track.volume_automation.is_empty() {
                        t = t.envelope("VOLENV2", |mut e| {
                            e = e.active().visible();
                            for bp in &track.volume_automation {
                                let secs = bp.time_samples as f64 / sample_rate;
                                let lin = 10f64.powf(bp.value_centibel as f64 / 200.0);
                                e = e.linear(secs, lin);
                            }
                            e
                        });
                    }
                    if !track.mute_automation.is_empty() {
                        t = t.envelope("MUTEENV", |mut e| {
                            e = e.active().visible();
                            for bp in &track.mute_automation {
                                let secs = bp.time_samples as f64 / sample_rate;
                                let v = if bp.muted { 1.0 } else { 0.0 };
                                e = e.square(secs, v);
                            }
                            e
                        });
                    }
                    // Pan automation (0x260d > 0x260c[0] > 0x260a[0]) → PANENV2.
                    // Stored value is pan × 100; Reaper pan is -1..1.
                    if !track.pan_automation.is_empty() {
                        t = t.envelope("PANENV2", |mut e| {
                            e = e.active().visible();
                            for bp in &track.pan_automation {
                                let secs = bp.time_samples as f64 / sample_rate;
                                e = e.linear(secs, (bp.value as f64 / 100.0).clamp(-1.0, 1.0));
                            }
                            e
                        });
                    }
                    // Alternate (comp) playlists → REAPER fixed item lanes.
                    // A PT track with >1 playlist becomes ONE fixed-lane REAPER
                    // track: lane 0 = active playlist (`track.regions`), lanes
                    // 1..N = each `track.alternate_playlists[i]`. Single-playlist
                    // tracks keep their old output (lane = None, no FIXEDLANES).
                    let has_lanes = track.has_alternate_playlists();
                    let active_lane = if has_lanes { Some(0) } else { None };
                    t = emit_audio_playlist(t, &track.regions, active_lane, track, &session, sample_rate, &resolve_audio_path);
                    if has_lanes {
                        for (i, pl) in track.alternate_playlists.iter().enumerate() {
                            t = emit_audio_playlist(
                                t,
                                &pl.regions,
                                Some(i as i32 + 1),
                                track,
                                &session,
                                sample_rate,
                                &resolve_audio_path,
                            );
                        }
                        t = apply_fixed_lane_settings(t, track);
                    }
                    if end_levels > 0 {
                        t = t.folder_end(end_levels);
                    }
                    t
                });
            }
            Src::Midi => {
                let track = &session.midi_tracks[e.idx];
                // REAPER track names must be clean; the PT output assignment
                // (`track.output`, e.g. "Analog 1-2"/"Bus 1") is routing, not part of
                // the name. Routing-to-bus emission is a separate follow-on.
                let display_name = track.name.clone();
                let track_guid = deterministic_guid(&format!("pt:{}:{}", plan_idx, track.name));
                if !track.comment.is_empty() {
                    track_notes.push((track_guid.clone(), track.comment.clone()));
                }
                if track.is_master {
                    master_guids.push(track_guid.clone());
                }
                let fxs = claim_fx(&track.name);
                let fx_guid_base = track_guid.clone();
                builder = builder.track(&display_name, |t| {
                    let mut t = t.guid(&track_guid).automation_mode(rpp::types::track::AutomationMode::Read);
                    if is_folder_start {
                        t = t.folder_start();
                    }
                    // Converted instrument plugins (e.g. Omnisphere) — transplant
                    // the full plugin state onto the track's FX chain.
                    for (i, fx) in fxs.iter().enumerate() {
                        let block = fx.raw_block.clone();
                        let preset = fx.preset_name.clone();
                        let fxid = deterministic_guid(&format!("{fx_guid_base}:fx{i}"));
                        t = t.fx(move |b| b.raw_block(block).preset(preset).fxid(fxid).wak(0, 0));
                    }
                    let linear_vol = if track.volume_centibel <= -1440 {
                        0.0
                    } else {
                        10f64.powf(track.volume_centibel as f64 / 200.0)
                    };
                    let reaper_pan = (track.pan as f64 / 100.0).clamp(-1.0, 1.0);
                    let mut t = t.volume(linear_vol).pan(reaper_pan);
                    // Mute via `0x1029 +5`. Accurate for the LORD family stems +
                    // ClickPrint + Inst stack; over-reports on SYZ / AC GTR / El
                    // Gtr / Bass Demo where the byte is set but PT shows audible.
                    // See `lord_of_the_fight_mute_pattern` test for the diff.
                    if track.mute {
                        t = t.muted();
                    }
                    if let Some(rgb) = pt_color_to_rgb(track.color_byte) {
                        t = t.color(rgb);
                    }
                    // Preserve PT track view height (px) so the track keeps its
                    // shape on round-trip. 0 = not parsed → leave Reaper default.
                    if track.height_px > 0 {
                        t = t.height(track.height_px as i32);
                    }
                    // Volume / mute automation envelopes (parsed from 0x260a[0]
                    // / 0x260a[1]). Volume points are centibel → linear gain
                    // (1.0 = 0 dB). Mute points are step/square (Reaper MUTEENV:
                    // 0 = muted, 1 = audible).
                    if !track.volume_automation.is_empty() {
                        t = t.envelope("VOLENV2", |mut e| {
                            e = e.active().visible();
                            for bp in &track.volume_automation {
                                let secs = bp.time_samples as f64 / sample_rate;
                                let lin = 10f64.powf(bp.value_centibel as f64 / 200.0);
                                e = e.linear(secs, lin);
                            }
                            e
                        });
                    }
                    if !track.mute_automation.is_empty() {
                        t = t.envelope("MUTEENV", |mut e| {
                            e = e.active().visible();
                            for bp in &track.mute_automation {
                                let secs = bp.time_samples as f64 / sample_rate;
                                let v = if bp.muted { 1.0 } else { 0.0 };
                                e = e.square(secs, v);
                            }
                            e
                        });
                    }
                    // Pan automation (0x260d > 0x260c[0] > 0x260a[0]) → PANENV2.
                    // Stored value is pan × 100; Reaper pan is -1..1.
                    if !track.pan_automation.is_empty() {
                        t = t.envelope("PANENV2", |mut e| {
                            e = e.active().visible();
                            for bp in &track.pan_automation {
                                let secs = bp.time_samples as f64 / sample_rate;
                                e = e.linear(secs, (bp.value as f64 / 100.0).clamp(-1.0, 1.0));
                            }
                            e
                        });
                    }
                    // Alternate (comp) playlists → REAPER fixed item lanes.
                    // Mirrors the audio path: a MIDI track with >1 playlist
                    // becomes ONE fixed-lane REAPER track (lane 0 = active
                    // playlist, lanes 1..N = each alternate). Single-playlist
                    // tracks keep their old output (lane = None, no FIXEDLANES).
                    let has_lanes = track.has_alternate_playlists();
                    let active_lane = if has_lanes { Some(0) } else { None };
                    t = emit_midi_playlist(t, &track.regions, active_lane, &session, sample_rate);
                    if has_lanes {
                        for (i, pl) in track.alternate_playlists.iter().enumerate() {
                            t = emit_midi_playlist(t, &pl.regions, Some(i as i32 + 1), &session, sample_rate);
                        }
                        t = apply_fixed_lane_settings(t, track);
                    }
                    if end_levels > 0 {
                        t = t.folder_end(end_levels);
                    }
                    t
                });
            }
        }
    }

    let project = builder.build();
    let mut rpp = project.to_rpp_string();

    // Append the track comments as an <EXTENSIONS> block of <S&M_TRACKNOTES>
    // entries (the SWS Track Notes format the official converter uses),
    // inserted as the last child before the project's closing `>`. Each note
    // is keyed by the track's GUID; comment lines are emitted verbatim with a
    // leading `|`.
    if !track_notes.is_empty() || !master_guids.is_empty() {
        let mut ext = String::from("  <EXTENSIONS\n");
        for (guid, comment) in &track_notes {
            ext.push_str(&format!("    <S&M_TRACKNOTES {guid}\n"));
            for line in comment.split('\n') {
                ext.push_str(&format!("      |{line}\n"));
            }
            ext.push_str("    >\n");
        }
        // Mark each PT Master track (auto-generated on import) so a native
        // RPP→PTX writer can map it back to a PT Master rather than a regular
        // track. `1` = auto-generated by the Pro Tools import.
        for guid in &master_guids {
            ext.push_str(&format!("    <FTS_PTIMPORT_MASTER {guid}\n      1\n    >\n"));
        }
        ext.push_str("  >\n");
        if let Some(pos) = rpp.rfind("\n>") {
            rpp.insert_str(pos + 1, &ext);
        } else {
            rpp.push_str(&ext);
        }
    }

    Ok(rpp)
}
