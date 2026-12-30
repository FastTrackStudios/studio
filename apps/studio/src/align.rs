//! Measure the current comp before inserts. Track delay is the default.
//! A single unambiguous source can instead be corrected under its cut.
use crate::screen::Screen;
use dioxus::prelude::*;
use effect_chains::{EffectsAction, Owner};
use project::ProjectState;
use std::sync::Arc;
use studio_engine::Engine;
use track::TrackId;
mod items;
mod pairs;
mod samples;
mod view;
pub(crate) use view::Window;

const RATE: usize = 48000;
const LIMIT: i32 = 384;
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
struct Fix {
    samples: i32,
    flip: bool,
}

#[derive(Clone, PartialEq)]
struct Mic {
    id: TrackId,
    name: String,
    attack: usize,
    audio: Arc<Vec<f32>>,
    old: Fix,
    proposed: Fix,
    apply: bool,
    reason: String,
    follows: Option<TrackId>,
}
impl Mic {
    fn value(&self, after: bool) -> Fix {
        if after && self.apply { self.proposed } else { self.old }
    }
    fn sample(&self, t: usize, fix: Fix) -> f32 {
        let Some(i) = t.checked_add_signed(-(fix.samples as isize)) else {
            return 0.;
        };
        self.audio.get(i).copied().unwrap_or_default() * if fix.flip { -1. } else { 1. }
    }
    fn space(&self) -> bool {
        let n = self.name.to_lowercase();
        n.contains("room") || overhead(&n) || n.contains("ambient")
    }
}
fn overhead(n: &str) -> bool {
    n.contains("overhead") || n.split_whitespace().any(|s| matches!(s, "oh" | "ohs" | "ohl" | "ohr"))
}
fn label(song: &ProjectState, id: TrackId) -> String {
    let Some(t) = song.tracks.get(id) else { return String::new() };
    match t.parent.and_then(|p| song.tracks.get(p)) {
        Some(p) => format!("{} {}", p.name, t.name),
        None => t.name.clone(),
    }
}
fn block(b: &signal::Block) -> bool {
    matches!(&b.kind,signal::BlockKind::Signal(k) if k=="align")
}
fn setting(song: &ProjectState, id: TrackId, rate: u32) -> Fix {
    let Some(b) = song
        .effects
        .chain(Owner::Track(id))
        .and_then(|c| c.lanes.iter().flat_map(|l| &l.blocks).find(|b| block(b)))
    else {
        return Fix::default();
    };
    Fix {
        samples: (b.params.get("delay_samples").copied().unwrap_or_default() * RATE as f64 / f64::from(rate)).round() as i32,
        flip: b.params.get("invert").is_some_and(|v| *v >= 0.5),
    }
}
fn targets(song: &ProjectState, tracks: &[TrackId]) -> Vec<TrackId> {
    song.tracks
        .all()
        .iter()
        .filter(|t| tracks.iter().any(|&p| song.tracks.is_within(t.id, p)) && song.items.on(t.id).next().is_some())
        .map(|t| t.id)
        .collect()
}
fn measure(engine: &Engine, song: &ProjectState, tracks: &[TrackId], reference: Option<TrackId>, from: f64) -> Result<Kit, String> {
    let mut ids = targets(song, tracks);
    if let Some(id) = reference
        && !ids.contains(&id)
    {
        ids.push(id)
    }
    if ids.len() < 2 {
        return Err("Select at least two microphone tracks or their folder".into());
    }
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let request = render::RenderPoints {
        points: ids
            .iter()
            .map(|&track| render::Point {
                track,
                at: render::Tap::PreFx,
            })
            .collect(),
        span: render::Span::new(from, from + 8.),
        folder: Some(dir.path().display().to_string()),
        exact: true,
        master: None,
    };
    let value = engine
        .run(actions::Request {
            by: session::Author::LOCAL,
            action: actions::Action::Listen(render::ListenAction::RenderPoints(request)),
        })
        .map_err(|e| e.to_string())?
        .ok_or("No microphone audio")?;
    let files: Vec<render::PointFile> = serde_json::from_value(value).map_err(|e| e.to_string())?;
    let mut mics = Vec::new();
    for file in files {
        let id = file.point.track;
        let mut reader = hound::WavReader::open(file.path).map_err(|e| e.to_string())?;
        let pcm = reader.samples::<f32>().collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
        let audio: Vec<f32> = pcm.as_chunks::<2>().0.iter().map(|s| 0.5 * (s[0] + s[1])).collect();
        mics.push(Mic {
            id,
            attack: hit(&audio),
            name: label(song, id),
            audio: Arc::new(audio),
            old: setting(song, id, engine.audition.rate),
            proposed: Fix::default(),
            apply: false,
            reason: String::new(),
            follows: None,
        });
    }
    let reference = reference
        .and_then(|id| mics.iter().position(|m| m.id == id))
        .or_else(|| mics.iter().position(|m| overhead(&m.name.to_lowercase())))
        .unwrap_or(0);
    Kit::new(mics, reference, engine.audition.rate)
}

#[derive(Clone, PartialEq)]
struct Kit {
    rate: u32,
    mics: Vec<Mic>,
    reference: usize,
    hits: [usize; 2],
}
fn hit(x: &[f32]) -> usize {
    // Strongest 3 ms rise, with room either side for the search.
    let energy = |s: &[f32]| s.iter().map(|a| a * a).sum::<f32>();
    (2400..x.len().saturating_sub(4800))
        .step_by(48)
        .max_by(|&a, &b| {
            let rise = |i: usize| energy(&x[i..i + 144]) - energy(&x[i - 144..i]);
            rise(a).total_cmp(&rise(b))
        })
        .unwrap_or(2400)
}
fn correlation(a: &Mic, b: &Mic, fix: Fix, at: usize) -> f64 {
    let (mut xy, mut xx, mut yy) = (0., 0., 0.);
    for i in at - 480..at + 1440 {
        let (x, y) = (f64::from(a.sample(i, a.old)), f64::from(b.sample(i, fix)));
        xy += x * y;
        xx += x * x;
        yy += y * y;
    }
    xy / (xx * yy).sqrt().max(1e-15)
}
// A periodic return can match just as well a cycle away. Require an
// explicit choice when the attack does not distinguish those placements.
fn ambiguous(a: &Mic, m: &Mic, at: usize, score: f64) -> bool {
    (-LIMIT..=LIMIT).step_by(4).any(|samples| {
        (samples - m.proposed.samples).abs() > 48 && correlation(a, m, Fix { samples, flip: false }, at).abs() >= score * 0.99
    })
}
fn best(a: &Mic, b: &Mic, at: usize) -> Fix {
    let window = |m: &Mic, fix: Fix| (at - 720..at + 1680).map(|i| f64::from(m.sample(i, fix))).collect::<Vec<_>>();
    let x = window(a, a.old);
    let mut y = window(b, Fix::default());
    let search = |wave: &[f64]| alignment_dsp::offset::correlate(&x, wave, RATE as f64, -0.008, 0.008, 0.8);
    let up = search(&y);
    for v in &mut y {
        *v = -*v
    }
    let down = search(&y);
    let flip = down.score > up.score;
    Fix {
        samples: ((if flip { down } else { up }).seconds * RATE as f64).round() as i32,
        flip,
    }
}
impl Kit {
    fn new(mics: Vec<Mic>, reference: usize, rate: u32) -> Result<Self, String> {
        if mics.len() < 2 || mics.iter().any(|m| m.audio.len() < 8000) {
            return Err("No overlapping audio".into());
        }
        let hits = ["kick", "snare"].map(|piece| {
            let mic = mics
                .iter()
                .find(|m| m.name.to_lowercase().contains(piece) && !m.name.to_lowercase().contains("trig"))
                .unwrap_or(&mics[reference]);
            mic.attack
        });
        let mut kit = Self {
            rate,
            mics,
            reference,
            hits,
        };
        kit.choose(reference)?;
        Ok(kit)
    }
    fn at(&self, i: usize) -> usize {
        let n = self.mics[i].name.to_lowercase();
        if n.contains("kick") {
            self.hits[0]
        } else if n.contains("snare") {
            self.hits[1]
        } else {
            self.mics[i].attack
        }
    }
    fn choose(&mut self, index: usize) -> Result<(), String> {
        self.independent(index)?;
        self.protect_pairs();
        self.link();
        Ok(())
    }
    fn independent(&mut self, index: usize) -> Result<(), String> {
        let a = self.mics[index].clone();
        if !a.audio.iter().any(|x| x.abs() > 1e-7) {
            return Err("Silent reference. Move the cursor to a playing passage".into());
        }
        self.reference = index;
        for i in 0..self.mics.len() {
            let at = self.at(i);
            let m = &mut self.mics[i];
            m.follows = None;
            m.proposed = best(&a, m, at);
            let score = correlation(&a, m, m.proposed, at);
            m.reason = if index == i {
                m.proposed = m.old;
                "Reference"
            } else if m.space() {
                "Keep distance"
            } else if score < 0.3 || m.proposed.samples.abs() >= LIMIT - 4 || ambiguous(&a, m, at, score) {
                "Check match"
            } else {
                ""
            }
            .into();
            m.apply = m.reason.is_empty();
        }
        for i in 0..self.mics.len() {
            let name = self.mics[i].name.to_lowercase();
            if i == index || !name.contains("trig") {
                continue;
            }
            let Some(piece) = name.split_whitespace().find(|w| !w.contains("trig")) else {
                continue;
            };
            if let Some(source) = self.mics.iter().find(|m| {
                let n = m.name.to_lowercase();
                !n.contains("trig") && n.split_whitespace().any(|w| w == piece)
            }) {
                let (id, reason) = (source.id, format!("Follows {}", source.name));
                self.mics[i].follows = Some(id);
                self.mics[i].reason = reason;
            }
        }
        self.link();
        Ok(())
    }
    fn link(&mut self) {
        for i in 0..self.mics.len() {
            if let Some(id) = self.mics[i].follows
                && let Some(src) = self.mics.iter().find(|m| m.id == id)
            {
                let (enabled, delta) = (src.apply, src.proposed.samples - src.old.samples);
                let m = &mut self.mics[i];
                m.apply = enabled;
                m.proposed = Fix {
                    samples: (m.old.samples + delta).clamp(-4800, 4800),
                    ..m.old
                };
            }
        }
    }
    fn edits(&self, song: &ProjectState) -> Vec<actions::Action> {
        let mut next = song.next_block();
        let mut edits = Vec::new();
        for m in self.mics.iter().filter(|m| m.apply && m.old != m.proposed) {
            let owner = Owner::Track(m.id);
            let mut chain = song
                .effects
                .chain(owner)
                .cloned()
                .unwrap_or_else(|| effect_chains::new_chain(owner));
            if chain.lanes.is_empty() {
                chain.lanes = effect_chains::new_chain(owner).lanes
            }
            if !chain.lanes.iter().any(|l| l.blocks.iter().any(block)) {
                chain.lanes[0].blocks.insert(0, signal::Block::signal(next.to_string(), "align"));
                next += 1;
            }
            let b = chain.lanes.iter_mut().flat_map(|l| &mut l.blocks).find(|b| block(b)).unwrap();
            b.params.insert(
                "delay_samples".into(),
                (f64::from(m.proposed.samples) * f64::from(self.rate) / RATE as f64).round(),
            );
            b.params.insert("invert".into(), f64::from(m.proposed.flip));
            b.bypass = false;
            edits.push(actions::Action::Effects(EffectsAction {
                owner,
                action: signal::ChainAction::ReplaceChain { chain },
            }));
        }
        edits
    }
    fn sum(&self, after: bool, only: Option<usize>) -> Vec<f32> {
        let mut out = vec![0.; self.mics[0].audio.len()];
        let partner = only
            .and_then(|n| {
                self.partners().into_iter().find_map(|(_, a, b)| {
                    if n == a {
                        Some(b)
                    } else if n == b {
                        Some(a)
                    } else {
                        None
                    }
                })
            })
            .unwrap_or(self.reference);
        for (i, m) in self.mics.iter().enumerate() {
            if only.is_some_and(|n| n != i && i != partner) {
                continue;
            }
            let fix = m.value(after);
            for (t, x) in out.iter_mut().enumerate() {
                *x += m.sample(t, fix)
            }
        }
        out
    }
    fn matched(&self, only: Option<usize>) -> [Vec<f32>; 2] {
        let mut sums = [false, true].map(|after| self.sum(after, only));
        for x in &mut sums {
            let mut meter = dsp_core::audio::loudness::LoudnessMeter::new();
            meter.update(RATE as f64);
            meter.process_f32(x, x);
            let gain = 10f32.powf((-23. - meter.integrated().clamp(-80., 10.) as f32) / 20.);
            for v in x {
                *v *= gain
            }
        }
        let peak = sums.iter().flatten().map(|x| x.abs()).fold(1f32, f32::max);
        for v in sums.iter_mut().flatten() {
            *v *= 0.85 / peak
        }
        sums
    }
}

pub(crate) fn requested(
    engine: &Engine,
    song: &ProjectState,
    args: &serde_json::Value,
) -> Result<(serde_json::Value, Vec<actions::Action>), String> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Ask {
        tracks: Vec<TrackId>,
        #[serde(default)]
        samples: bool,
        #[serde(default)]
        flip_samples: std::collections::BTreeSet<TrackId>,
        reference: Option<TrackId>,
        #[serde(default)]
        from: f64,
        #[serde(default)]
        apply: bool,
        #[serde(default)]
        item_offsets: bool,
        #[serde(default)]
        preview_anchors: bool,
        #[serde(default)]
        fixes: std::collections::BTreeMap<u64, Option<Fix>>,
    }
    let ask: Ask = serde_json::from_value(args.clone()).map_err(|e| e.to_string())?;
    if ask.samples && (ask.item_offsets || ask.preview_anchors) {
        return Err("Choose microphone alignment for item offsets and phrase anchors".into());
    }
    if ask.samples {
        let rows = samples::measure(song, &ask.tracks, &engine.session_folder().unwrap_or_default())?;
        let edits = if ask.apply {
            samples::edits(song, &rows, &ask.flip_samples)
        } else {
            Vec::new()
        };
        return Ok((serde_json::json!({"samples":rows,"edits":edits.len()}), edits));
    }
    let mut kit = measure(engine, song, &ask.tracks, ask.reference, ask.from)?;
    for (id, fix) in ask.fixes {
        let m = kit.mics.iter_mut().find(|m| m.id.0 == id).ok_or("Unknown mic")?;
        if let Some(f) = fix {
            if u64::from(f.samples.unsigned_abs()) * u64::from(kit.rate) > 4800 * RATE as u64
                || m.reason == "Reference"
                || m.follows.is_some()
            {
                return Err("Invalid correction or linked microphone".into());
            }
            m.proposed = f;
        }
        m.apply = fix.is_some();
    }
    kit.link();
    let a = &kit.mics[kit.reference];
    let rows=kit.mics.iter().enumerate().map(|(i,m)|{
        let at=kit.at(i);
        let anchors = if i != kit.reference && ask.preview_anchors { items::anchors(a,m) } else { Vec::new() };
        serde_json::json!({"anchors":anchors,"track":m.id,"name":m.name,"before":m.old,"proposed":m.proposed,"use":m.apply,"reason":m.reason,"r_before":correlation(a,m,m.old,at),"r_after":correlation(a,m,m.value(true),at)})
    }).collect::<Vec<_>>();
    let actions = if !ask.apply {
        Vec::new()
    } else if ask.item_offsets {
        kit.item_edits(song, ask.from)?
    } else {
        kit.edits(song)
    };
    Ok((
        serde_json::json!({"rate":RATE,"reference":a.id,"mics":rows,"pairs":kit.readings(),"edits":actions.len()}),
        actions,
    ))
}

#[cfg(test)]
mod tests;
