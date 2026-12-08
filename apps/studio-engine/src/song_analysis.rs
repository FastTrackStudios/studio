//! A song's analysis for agents, as `listen.analyze_song` and
//! `listen.analyze_setlist` answer it.
//!
//! - **What the session already has, first** ([`from_session`]): its hit
//!   items (and drum markers an older import left) per kit piece, its
//!   sections (regions), its markers and its cues (lighting and cue
//!   items). Nothing is read from audio for these.
//! - **What it doesn't, computed once** ([`stems`]): each track's audio
//!   read straight from its items' files (where each plays, its offset,
//!   rate, stretch markers, reverse, loop, fades and gain; no effects, no
//!   faders, no mix rendered), for `render_engine::analyze`, which keeps it
//!   beside the song keyed by [`content_key`].
//! - **Every song of a setlist ahead** ([`analyse_folder`]): the same, for a
//!   song read from its session file, on a thread of its own.

use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
};

use audio_item_player::warp::Warp;
use media::{MediaId, MediaStore as _};
use project::{ProjectState, lanes::Owner};
use render::{Stem, Stems};

/// FNV-1a over what the stems are read from: the items, the tempo and the
/// tracks (a mixer or lighting edit leaves a kept analysis current).
pub(crate) fn content_key(state: &ProjectState) -> u64 {
    let mut bytes = serde_json::to_vec(state.items.all()).unwrap_or_default();
    bytes.extend(serde_json::to_vec(&state.tempo).unwrap_or_default());
    for track in state.tracks.all() {
        bytes.extend(track.id.0.to_le_bytes());
        bytes.extend(track.name.as_bytes());
    }
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// Where each beat starts, seconds, from 0 to past `end`.
fn beats(state: &ProjectState, end: f64) -> Vec<f64> {
    let mut beats = Vec::new();
    let mut beat = 0.0;
    loop {
        let at = state.tempo.seconds_at(time::Beats(beat)).0;
        beats.push(at);
        if at > end || beats.len() > 200_000 {
            break;
        }
        beat += 1.0;
    }
    beats
}

/// A file read whole as mono, at about `rate` (its own rate divided by a
/// whole number): its samples and their rate.
fn mono(store: &media_store::FileStore, id: &MediaId, rate: u32) -> Option<(Vec<f32>, f64)> {
    let mut frames = store.read(id.clone()).ok()?;
    let channels = frames.channels().max(1);
    let own = frames.rate().max(1);
    let by = (own / rate.max(1)).max(1) as usize;
    let mut out = Vec::with_capacity(frames.frames() as usize / by + 1);
    let mut chunk = vec![0.0f32; 65_536 * channels];
    let (mut from, mut sum, mut summed) = (0u64, 0.0f32, 0usize);
    loop {
        let read = frames.read(from, &mut chunk);
        if read == 0 {
            break;
        }
        for frame in chunk[..read * channels].chunks_exact(channels) {
            sum += frame.iter().sum::<f32>() / channels as f32;
            summed += 1;
            if summed == by {
                out.push(sum / by as f32);
                (sum, summed) = (0.0, 0);
            }
        }
        from += read as u64;
    }
    Some((out, f64::from(own) / by as f64))
}

/// Each track's audio read from its items' files, mono at `rate`, from 0 s.
///
/// # Errors
///
/// None yet: a file that isn't there is that item's silence, as it plays.
pub(crate) fn stems(state: &ProjectState, folder: &Path, rate: u32) -> Result<Stems, String> {
    let store = media_store::FileStore::new(time::SampleRate::constant(48_000));
    store.set_folder(folder.to_string_lossy().into_owned());
    let end = state.items.all().iter().map(item::Item::end).fold(0.0, f64::max);
    let length = (end * f64::from(rate)).ceil() as usize + 1;
    let all = state.tracks.all();
    // A track a thread: reading the files is most of it.
    let next = std::sync::atomic::AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(4, usize::from).min(all.len().max(1));
    let mut read: Vec<(usize, Stem)> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                scope.spawn(|| {
                    let mut mine = Vec::new();
                    loop {
                        let n = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(track) = all.get(n) else { break };
                        if let Some(stem) = stem_of(state, track, &store, rate, length) {
                            mine.push((n, stem));
                        }
                    }
                    mine
                })
            })
            .collect();
        workers.into_iter().flat_map(|worker| worker.join().unwrap_or_default()).collect()
    });
    read.sort_by_key(|(n, _)| *n);
    Ok(Stems {
        rate,
        beats: beats(state, end),
        tracks: read.into_iter().map(|(_, stem)| stem).collect(),
    })
}

/// `track`'s playing pieces read from their files, `length` samples at `rate`; none without audio.
fn stem_of(state: &ProjectState, track: &track::Track, store: &media_store::FileStore, rate: u32, length: usize) -> Option<Stem> {
    let fps = f64::from(rate);
    let on_track = state.items.on(track.id).filter(|item| item.kind == audio_item::KIND && !item.muted);
    let lanes = state.compings.get(Owner::Track(track.id));
    let pieces = audio_item::comp::pieces(on_track, lanes, |item| state.compings.get(Owner::Item(item)));
    if pieces.is_empty() {
        return None;
    }
    let mut samples = vec![0.0f32; length];
    let mut files: HashMap<String, Option<(Vec<f32>, f64)>> = HashMap::new();
    for piece in &pieces {
        let Some(audio) = audio_item::AudioItem::from_data(&piece.data) else {
            continue;
        };
        let Some((content, content_rate)) = files
            .entry(audio.source.0.clone())
            .or_insert_with(|| mono(store, &audio.source, rate))
        else {
            continue;
        };
        if content.is_empty() {
            continue;
        }
        let warp = Warp::of(piece, fps);
        let start = (piece.position * fps).round() as i64;
        let frames = (piece.length * fps).round() as i64;
        let (fade_in, fade_out) = ((piece.fade_in.seconds * fps) as i64, (piece.fade_out.seconds * fps) as i64);
        let scale = *content_rate / fps;
        let gain = audio.gain as f32;
        for k in 0..frames {
            let Some(out) = usize::try_from(start + k).ok().and_then(|at| samples.get_mut(at)) else {
                continue;
            };
            let mut at = warp.at(k as f64) * scale;
            if piece.loop_source {
                at = at.rem_euclid(content.len() as f64);
            }
            if at < 0.0 {
                continue;
            }
            let (i, frac) = (at as usize, (at - at.floor()) as f32);
            let Some(a) = content.get(i) else { continue };
            let b = content.get(i + 1).unwrap_or(a);
            let fade = item::fade_level(k, frames, fade_in, fade_out) as f32;
            *out += (a + (b - a) * frac) * gain * fade;
        }
    }
    Some(Stem {
        track: track.id,
        name: track.name.clone(),
        samples,
    })
}

/// What the session already holds of its analysis: hits per kit piece
/// (`[beats, bar, beat in bar, strength, seconds]`), sections, markers and
/// cues. Read, never computed.
pub(crate) fn from_session(state: &ProjectState) -> serde_json::Value {
    let hits = drum_hits::hits_with(&state.marks, state.items.all(), &state.tempo);
    let mut pieces: BTreeMap<String, Vec<[f64; 5]>> = BTreeMap::new();
    for onset in hits.sections.iter().flat_map(|section| section.onsets.iter()).chain(&hits.outside) {
        let r = |v: f64, by: f64| (v * by).round() / by;
        pieces.entry(onset.kind.clone()).or_default().push([
            r(onset.beats, 100.0),
            f64::from(onset.bar),
            r(onset.beat, 100.0),
            r(f64::from(onset.strength), 100.0),
            r(onset.seconds, 1000.0),
        ]);
    }
    for list in pieces.values_mut() {
        list.sort_by(|a, b| a[0].total_cmp(&b[0]));
    }
    let beats_at = |seconds: f64| (state.tempo.beats_at(time::Seconds(seconds)).0 * 100.0).round() / 100.0;
    let sections: Vec<serde_json::Value> = state
        .marks
        .regions()
        .iter()
        .map(|region| serde_json::json!({"name": region.name, "start": region.start, "end": region.end, "from_beat": beats_at(region.start), "to_beat": beats_at(region.end)}))
        .collect();
    let markers: Vec<serde_json::Value> = state
        .marks
        .markers()
        .iter()
        .map(|marker| serde_json::json!({"name": marker.name, "at": marker.at, "beat": beats_at(marker.at)}))
        .collect();
    let cues: Vec<serde_json::Value> = state
        .items
        .all()
        .iter()
        .filter(|item| item.kind == "cue" || item.kind == lighting_item::KIND)
        .map(|item| {
            let track = state.tracks.get(item.track).map(|t| t.name.clone()).unwrap_or_default();
            serde_json::json!({"kind": item.kind, "track": track, "at": item.position, "beat": beats_at(item.position), "length": item.length, "notes": item.notes})
        })
        .collect();
    serde_json::json!({
        "hits": {"pieces": pieces, "counts": hits.counts, "row": "[beats, bar, beat in bar, strength, seconds]"},
        "sections": sections,
        "markers": markers,
        "cues": cues,
    })
}

/// The song in `folder` analysed and kept beside it, unless what's kept is
/// current: `"kept"` or `"analysed"`.
///
/// # Errors
///
/// Its session file can't be read, or its analysis can't be written.
pub(crate) fn analyse_folder(folder: &Path) -> Result<&'static str, String> {
    let name = folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let file = folder.join(format!("{name}.{}", session_history::EXTENSION));
    let text = std::fs::read_to_string(&file).map_err(|why| format!("{}: {why}", file.display()))?;
    let state = session_text::from_text(&text).map_err(|why| why.to_string())?;
    let key = content_key(&state);
    let kept = render_engine::analyze::file_of(&folder.display().to_string(), &name);
    if render_engine::analyze::load(&kept, key).is_some() {
        return Ok("kept");
    }
    let stems = stems(&state, folder, render_engine::analyze::RATE)?;
    render_engine::analyze::save(&kept, key, &render_engine::analyze::analyse(&stems))
        .map_err(|why| format!("{}: {why}", kept.display()))?;
    Ok("analysed")
}
