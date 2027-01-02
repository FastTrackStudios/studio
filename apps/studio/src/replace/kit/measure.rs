//! Inspect only short windows around source markers. No device or live graph.
use super::*;
use editing::{EditingAction, Shift};
use sampler_bank::SamplerBank;
pub(super) const RATE: usize = 48000;
pub(super) const BEFORE: usize = 960;
const SIZE: usize = 2400;

/// `size` samples of the recording from [`BEFORE`] ahead of `at`.
pub(super) fn window(song: &ProjectState, track: &editing::GroupTrack, at: f64, folder: &Path, size: usize) -> Option<Vec<f32>> {
    let mut items = song
        .items
        .on(track.track)
        .filter(|i| i.kind == "audio" && !i.muted && i.lane == track.lanes.as_ref().map(|l| l.source) && i.position <= at && at < i.end());
    let item = items.next()?;
    if items.next().is_some() || item.rate != 1. {
        return None;
    }
    let file = audio_item::AudioItem::from_data(&item.data)?;
    let mut wav = hound::WavReader::open(folder.join(file.source.0)).ok()?;
    let spec = wav.spec();
    let rate = spec.sample_rate as f64;
    let n = spec.channels as usize;
    if !(8000.0..=192000.).contains(&rate) || !(1..=16).contains(&n) {
        return None;
    }
    let start = at - BEFORE as f64 / RATE as f64;
    let from = start.max(item.position);
    wav.seek(((file_offset(item, from)) * rate).round() as u32).ok()?;
    let frames = ((start + size as f64 / RATE as f64).min(item.end()) - from) * rate;
    let count = (frames.ceil() as usize) * n;
    let pcm: Vec<f32> = if spec.sample_format == hound::SampleFormat::Float {
        wav.samples::<f32>().take(count).collect::<Result<_, _>>().ok()?
    } else {
        let scale = 2f32.powi(i32::from(spec.bits_per_sample) - 1);
        wav.samples::<i32>()
            .take(count)
            .map(|s| s.map(|x| x as f32 / scale))
            .collect::<Result<_, _>>()
            .ok()?
    };
    let mut out = vec![0.; size];
    for (i, v) in out.iter_mut().enumerate() {
        let pos = (start - from + i as f64 / RATE as f64) * rate;
        if pos >= 0. {
            let index = pos.round() as usize * n;
            if let Some(frame) = pcm.get(index..index + n) {
                *v = frame.iter().sum::<f32>() * file.gain as f32 / n as f32;
            }
        }
    }
    Some(out)
}

fn file_offset(item: &item::Item, from: f64) -> f64 {
    item.offset + from - item.position
}

fn strike(bank: &mut SamplerBank, note: u8, output: u32) -> Vec<f32> {
    strike_through(bank, note, SIZE, |other| f32::from(u8::from(other == output)))
}

/// `size` samples of one strike, both sides as one: each output at the gain
/// `level` gives it.
pub(super) fn strike_through(bank: &mut SamplerBank, note: u8, size: usize, level: impl Fn(u32) -> f32) -> Vec<f32> {
    let _offline = sample_stream::stream::offline_reads();
    bank.panic("kit");
    bank.warm_note_samples("kit", note, 110);
    bank.note_on("kit", note, 110);
    let mut audio = vec![0.; size];
    for chunk in audio.chunks_mut(128) {
        let mut pair = vec![0.; chunk.len() * 2];
        bank.render(&mut pair);
        let first = level(1);
        pair.iter_mut().for_each(|v| *v *= first);
        bank.for_each_return(|index, gain, src| {
            let gain = gain * level(index as u32 + 1);
            for (v, s) in pair.iter_mut().zip(src) {
                *v += s * gain;
            }
        });
        for (v, frame) in chunk.iter_mut().zip(pair.chunks_exact(2)) {
            *v = 0.5 * (frame[0] + frame[1]);
        }
    }
    audio
}

/// The kit at `preset`, to be struck here: read as it's needed.
pub(super) fn offline_bank(preset: &Path) -> Result<SamplerBank, String> {
    let mut bank = SamplerBank::new(RATE as u32);
    bank.load_instrument("kit", preset, preset.parent(), "", "")
        .map_err(|e| e.to_string())?;
    for cache in bank.sample_caches("kit") {
        cache.set_live(false);
    }
    Ok(bank)
}

/// The hits of `class` that count: heard, and not another drum's.
pub(super) fn clear_hits<'a>(group: &'a EditGroup, class: &'a str) -> impl Iterator<Item = &'a editing::Event> {
    group.events.iter().filter(move |e| {
        e.class.0 == class && e.peak_db.is_finite() && ![Flag::Bleed, Flag::Unsure, Flag::FalseDouble].iter().any(|&f| e.has(f))
    })
}

pub(super) fn close_mic<'a>(group: &'a EditGroup, class: &str) -> Option<&'a editing::GroupTrack> {
    group.tracks.iter().find(|t| !t.key && t.classes.iter().any(|c| c.0 == class))
}

/// How a strike lies over the drum's own close mic, over its first clear
/// hits: what moves it there (ms), whether its polarity is against it, and
/// how many hits agree.
pub(super) fn against_the_mic(
    song: &ProjectState,
    group: &EditGroup,
    class: &str,
    folder: &Path,
    strike: &[f32],
) -> Option<(f64, bool, usize)> {
    let mic = close_mic(group, class)?;
    let mut fits: Vec<_> = clear_hits(group, class)
        .filter_map(|e| window(song, mic, e.at, folder, SIZE))
        .filter(|wave| onset(wave).is_some())
        .take(12)
        .filter_map(|wave| fit(&wave, BEFORE, strike))
        .collect();
    fits.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (ms, ..) = *fits.get(fits.len() / 2)?;
    let against = fits.iter().filter(|(_, flip, _)| *flip).count();
    Some((ms, against * 2 > fits.len(), fits.len()))
}

// Refine the detector's envelope position to the first sample over its floor.
fn onset(mic: &[f32]) -> Option<usize> {
    let at = hits_dsp::attack_start(mic, RATE as f64, BEFORE);
    let peak = hits_dsp::attack_peak(mic, RATE as f64, at);
    if peak < 0.001 {
        return None;
    }
    let first = at.saturating_sub(12);
    mic[first..].iter().position(|s| s.abs() >= peak * 0.1).map(|i| first + i)
}

/// Compare the first 10 ms on either side of an attack, allowing a
/// sample to start late in its recording. A negative lag advances it.
pub(super) fn fit(mic: &[f32], at: usize, sample: &[f32]) -> Option<(f64, bool, f64)> {
    let peak = sample.iter().copied().map(f32::abs).fold(0., f32::max);
    if peak < 1e-6 {
        return None;
    }
    let start = sample.iter().position(|v| v.abs() >= peak * 0.1)?;
    let span = &sample[start..(start + 480).min(sample.len())];
    let power = span.iter().map(|x| x * x).sum::<f32>();
    let mut best = None;
    let mut score = 0.25;
    for pos in at.saturating_sub(72)..=at + 72 {
        let Some(other) = mic.get(pos..pos + span.len()) else { continue };
        let energy = other.iter().map(|x| x * x).sum::<f32>();
        let dot = span.iter().zip(other).map(|(x, y)| x * y).sum::<f32>();
        let r = dot.abs() / (energy * power).sqrt();
        if r > score {
            score = r;
            best = Some((
                (pos as f64 - at as f64 - start as f64) / 48.,
                dot < 0.,
                f64::from((energy / power).sqrt()).clamp(0.05, routing::MAX_GAIN),
            ));
        }
    }
    best
}

pub(super) fn pair(target: &str) -> Option<u32> {
    match target {
        "master" => Some(1),
        s => s.strip_prefix("main")?.parse().ok().filter(|v| (2..=16).contains(v)),
    }
}

pub(super) fn suggest(song: &ProjectState, group: &EditGroup, preset: &sampler_bank::PresetSpec) -> Vec<Route> {
    let mut pairs: BTreeMap<u32, Vec<&str>> = BTreeMap::new();
    if preset.routing.is_empty() {
        pairs.insert(1, vec![]);
    }
    for edge in &preset.routing {
        if let Some(output) = pair(&edge.to) {
            pairs.entry(output).or_default().push(&edge.from);
        }
    }
    let notes = group.written_notes();
    pairs
        .into_iter()
        .map(|(output, from)| {
            let label = from.join(" ").to_lowercase();
            let ambience = if label.contains("room") {
                Some("room")
            } else if label.contains("overhead") || label.contains(".oh") {
                Some("overhead")
            } else {
                None
            };
            let target = if let Some(kind) = ambience {
                song.tracks
                    .all()
                    .iter()
                    .find(|t| t.name.to_lowercase().contains(kind) || (kind == "overhead" && t.name.eq_ignore_ascii_case("oh")))
                    .map(|t| t.id)
            } else {
                let mut candidates = group.tracks.iter().filter(|t| {
                    !t.key
                        && t.classes.iter().any(|c| {
                            notes.get(c).is_some_and(|n| {
                                preset.note_routing.iter().any(|r| {
                                    r.note == *n
                                        && r.targets
                                            .iter()
                                            .any(|id| from.iter().any(|f| f.split('.').next() == Some(id.as_str())))
                                })
                            })
                        })
                });
                let first = candidates.next();
                if candidates.next().is_none() && first.is_some() {
                    first.map(|t| t.track)
                } else {
                    song.tracks
                        .all()
                        .iter()
                        .find(|t| matches!(t.name.to_lowercase().as_str(), "drums" | "drum bus" | "kit"))
                        .map(|t| t.id)
                }
            };
            Route {
                output,
                track: target.map_or(0, |t| t.0),
                gain: None,
                invert: false,
            }
        })
        .collect()
}

pub(super) fn inspect(
    song: &ProjectState,
    group: &EditGroup,
    kit: &mut Kit,
    folder: &Path,
    lines: &mut Vec<String>,
) -> Result<Vec<ProjectAction>, String> {
    let mut moves = vec![];
    let mut bank = if kit.measure {
        offline_bank(Path::new(&kit.preset))?
    } else {
        SamplerBank::new(RATE as u32)
    };
    let mut measured = BTreeMap::<u32, Vec<(bool, f64)>>::new();
    let notes = group.written_notes();
    for (class, note) in notes {
        let Some(mic) = group.tracks.iter().find(|t| !t.key && t.classes.contains(&class)) else {
            continue;
        };
        let kick = kit.repair && class.0.to_ascii_lowercase().contains("kick");
        let output = kit
            .routes
            .iter()
            .find(|r| r.track == mic.track.0)
            .or_else(|| kit.routes.first())
            .map(|r| r.output)
            .ok_or("Choose outputs")?;
        let mut sample = None;
        let mut fits = vec![];
        let mut examined = 0;
        for e in group.events.iter().filter(|e| {
            e.class == class && e.peak_db.is_finite() && ![Flag::Bleed, Flag::Unsure, Flag::FalseDouble].iter().any(|&f| e.has(f))
        }) {
            if !kick && (!kit.measure || examined >= 12) {
                break;
            }
            let Some(wave) = window(song, mic, e.at, folder, SIZE) else {
                continue;
            };
            let Some(start) = onset(&wave) else { continue };
            let early = BEFORE.saturating_sub(start);
            let repair = kick
                && (96..=384).contains(&early)
                && e.origin.replaceable()
                && e.ride.is_none()
                && e.placed.is_none()
                && !group
                    .events
                    .iter()
                    .any(|other| other.class == class && other.id != e.id && (other.at - e.at).abs() < 0.02);
            if repair {
                let to = e.at - early as f64 / RATE as f64;
                moves.push(ProjectAction::Editing(EditingAction::MoveEvent {
                    id: group.id,
                    event: e.id.clone(),
                    to: Shift::To { seconds: to },
                }));
                lines.push(format!("{} at {:.3} s · {:.2} ms earlier", class.0, e.at, early as f64 / 48.));
            }
            if kit.measure && examined < 12 {
                examined += 1;
                let hit = sample.get_or_insert_with(|| strike(&mut bank, note, output));
                if let Some(result) = fit(&wave, if repair { start } else { BEFORE }, hit) {
                    fits.push(result);
                }
            }
        }
        if kit.measure && examined == 0 && group.events.iter().any(|e| e.class == class) {
            lines.push(format!("{} · no clear source WAV, check by ear", class.0));
        }
        if !kit.measure || examined == 0 {
            continue;
        }
        if fits.is_empty() {
            lines.push(format!("{} · no reliable match, check by ear", class.0));
            continue;
        }
        fits.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (ms, flip, gain) = fits[fits.len() / 2];
        kit.align_ms.entry(note).or_insert(ms);
        measured.entry(output).or_default().push((flip, gain));
        lines.push(format!("{} · {} matches on output {output}", class.0, fits.len()));
    }
    for route in &mut kit.routes {
        if let Some(values) = measured.get_mut(&route.output) {
            values.sort_by(|a, b| a.1.total_cmp(&b.1));
            route.gain.get_or_insert(values[values.len() / 2].1);
            if values.iter().all(|v| v.0) {
                route.invert = true;
            } else if values.iter().any(|v| v.0) {
                lines.push(format!("Output {} · mixed polarity, check by ear", route.output));
            }
        }
    }
    lines.insert(
        0,
        match moves.len() {
            0 => "No kick markers to move".into(),
            1 => "Move one kick marker".into(),
            n => format!("Move {n} kick markers"),
        },
    );
    Ok(moves)
}
