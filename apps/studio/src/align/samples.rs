//! Compare individual post-insert sample returns with the mono sum of
//! the corresponding close mics, before the printed group processing.
use super::*;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

#[derive(Clone, Debug, serde::Serialize)]
pub(super) struct Reading {
    track: TrackId,
    name: String,
    hits: usize,
    r: f64,
    before_db: f64,
    after_db: f64,
    flip: bool,
    silent: bool,
}
fn source(song: &ProjectState, t: TrackId) -> Option<&item::Item> {
    let mut audio = song.items.on(t).filter(|i| i.kind == "audio" && !i.muted);
    if let Some(print) = song.items.on(t).filter(|i| !i.muted).find(|i| project::prints::printed(i)) {
        return Some(print);
    }
    let first = audio.next()?;
    audio.next().is_none().then_some(first)
}
fn role(song: &ProjectState, t: TrackId) -> Option<(String, bool)> {
    let track = song.tracks.get(t)?;
    let name = track.name.to_lowercase();
    let words = |s: &str| s.split(|c: char| !c.is_alphanumeric()).map(str::to_owned).collect::<Vec<_>>();
    let parts = words(&name);
    let sample = parts
        .iter()
        .any(|s| matches!(s.as_str(), "sample" | "samples" | "trig" | "trigger"));
    let mut parent = Some(track);
    while let Some(node) = parent {
        for word in words(&node.name.to_lowercase()) {
            if matches!(word.as_str(), "kick" | "snare") || word.strip_prefix('t').is_some_and(|x| x.parse::<u32>().is_ok()) {
                if !sample
                    && !parts
                        .iter()
                        .any(|s| matches!(s.as_str(), "in" | "out" | "top" | "bot" | "bottom") || s == &word)
                {
                    return None;
                }
                if !sample && track.name.eq_ignore_ascii_case(&word) && song.tracks.all().iter().any(|x| x.parent == Some(t)) {
                    return None;
                }
                return Some((word, sample));
            }
        }
        parent = node.parent.and_then(|p| song.tracks.get(p));
    }
    None
}
pub(super) fn groups(song: &ProjectState, tracks: &[TrackId]) -> Vec<(String, TrackId, Vec<TrackId>)> {
    let mut mics = BTreeMap::<String, Vec<TrackId>>::new();
    let mut samples = vec![];
    for t in song.tracks.all() {
        let Some((drum, sample)) = role(song, t.id) else { continue };
        let Some(i) = source(song, t.id) else { continue };
        if sample {
            if !project::prints::printed(i) && t.name.eq_ignore_ascii_case("Trig") {
                continue;
            }
            samples.push((drum, t.id))
        } else {
            mics.entry(drum).or_default().push(t.id)
        }
    }
    samples
        .into_iter()
        .filter_map(|(name, id)| {
            let close = mics.get(&name)?;
            tracks
                .iter()
                .any(|&root| song.tracks.is_within(id, root) || close.iter().any(|&t| song.tracks.is_within(t, root)))
                .then(|| (name, id, close.clone()))
        })
        .collect()
}
fn audio(song: &ProjectState, track: TrackId, folder: &Path) -> Result<Vec<f32>, String> {
    let item = source(song, track).ok_or("No source")?;
    let file = audio_item::AudioItem::from_data(&item.data).ok_or("No audio")?;
    let strip = song.mixer.strip(track);
    let gain = (file.gain * strip.gain * if strip.inverted { -1. } else { 1. }) as f32;
    let mut reader = hound::WavReader::open(folder.join(file.source.0)).map_err(|e| e.to_string())?;
    let spec = reader.spec();
    let n = spec.channels as usize;
    if n == 0 || spec.sample_rate != RATE as u32 || item.rate != 1. || item.position < 0. || item.position + item.length > 3600. {
        return Err("Use 48 kHz returns up to one hour".into());
    }
    reader.seek((item.offset * RATE as f64).round() as u32).map_err(|e| e.to_string())?;
    let mut out = vec![0.; (item.position * RATE as f64).round() as usize];
    let frames = (item.length * RATE as f64).round() as usize;
    let mut sum = 0.;
    let mut take = |index: usize, v: f32| {
        sum += v;
        if (index + 1).is_multiple_of(n) {
            out.push(sum * gain / n as f32);
            sum = 0.;
        }
    };
    if spec.sample_format == hound::SampleFormat::Float {
        for (i, v) in reader.samples::<f32>().take(n * frames).enumerate() {
            take(i, v.map_err(|e| e.to_string())?)
        }
    } else {
        let scale = 2f32.powi(i32::from(spec.bits_per_sample) - 1);
        for (i, v) in reader.samples::<i32>().take(n * frames).enumerate() {
            take(i, v.map_err(|e| e.to_string())? as f32 / scale)
        }
    }
    Ok(out)
}
fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    if v.is_empty() {
        0.
    } else {
        (v[(v.len() - 1) / 2] + v[v.len() / 2]) * 0.5
    }
}
fn compare(track: TrackId, name: String, mic: &[f32], sample: &[f32]) -> Reading {
    let peak = sample.iter().copied().map(f32::abs).fold(0., f32::max);
    let mut hits = Vec::new();
    // A decay crossing the threshold again is not a new attack. Require
    // 30 ms below it as well as the 65 ms minimum between attacks.
    let mut quiet = 1440;
    let mut next = 0;
    for (i, &s) in sample.iter().enumerate() {
        if s.abs() <= 0.08 * peak || peak < 1e-7 {
            quiet += 1;
            continue;
        }
        let attack = quiet >= 1440;
        quiet = 0;
        if i < next || !attack {
            continue;
        }
        let start = i.saturating_sub(96);
        let end = (i + 1056).min(mic.len()).min(sample.len());
        if end <= start + 480 {
            continue;
        }
        next = i + 3120;
        let (mut xx, mut yy, mut xy) = (0., 0., 0.);
        for j in start..end {
            let (x, y) = (f64::from(mic[j]), f64::from(sample[j]));
            xx += x * x;
            yy += y * y;
            xy += x * y;
        }
        if xx > 1e-10 && yy > 1e-10 {
            let db = |cross: f64| 10. * ((xx + yy + cross) / xx).max(1e-12).log10();
            hits.push((xy / (xx * yy).sqrt(), db(2. * xy), db(-2. * xy)))
        }
    }
    let r = median(hits.iter().map(|h| h.0).collect());
    let before_db = median(hits.iter().map(|h| h.1).collect());
    let flipped = median(hits.iter().map(|h| h.2).collect());
    let flip = r < -0.15 && flipped > before_db + 0.5;
    Reading {
        track,
        name,
        hits: hits.len(),
        r,
        before_db,
        after_db: if flip { flipped } else { before_db },
        flip,
        silent: peak < 1e-7,
    }
}
pub(super) fn measure(song: &ProjectState, tracks: &[TrackId], folder: &Path) -> Result<Vec<Reading>, String> {
    let mut rows = vec![];
    for (drum, id, close) in groups(song, tracks) {
        let sample = audio(song, id, folder)?;
        let mut mic = vec![0.; sample.len()];
        for t in close {
            for (a, b) in mic.iter_mut().zip(audio(song, t, folder)?) {
                *a += b;
            }
        }
        rows.push(compare(
            id,
            format!("{} · {}", drum.to_uppercase(), song.tracks.get(id).unwrap().name),
            &mic,
            &sample,
        ));
    }
    Ok(rows)
}
pub(super) fn edits(song: &ProjectState, rows: &[Reading], selected: &BTreeSet<TrackId>) -> Vec<actions::Action> {
    rows.iter()
        .filter(|r| r.flip && selected.contains(&r.track))
        .map(|r| {
            mixer::MixerAction::SetPolarity {
                id: r.track.into(),
                inverted: !song.mixer.strip(r.track).inverted,
            }
            .into()
        })
        .collect()
}

#[component]
pub(super) fn Panel(mut mode: Signal<bool>) -> Element {
    crate::screen::use_dialog_keys();
    let screen: Screen = use_context();
    let mut open = screen.align;
    let song = use_hook(|| screen.project.peek().clone());
    let mut selected = use_signal(BTreeSet::<TrackId>::new);
    let mut result = use_signal(|| None::<Result<Vec<Reading>, String>>);
    use_hook(|| {
        let song = song.clone();
        let tracks = screen.timeline.peek().presence.tracks.iter().copied().collect::<Vec<_>>();
        let folder = screen
            .platform
            .hub
            .as_ref()
            .and_then(|h| h.borrow().engine().session_folder())
            .unwrap_or_default();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || drop(tx.send(measure(&song, &tracks, &folder))));
        spawn(async move {
            loop {
                match rx.try_recv() {
                    Ok(rows) => {
                        result.set(Some(rows));
                        break;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => futures_timer::Delay::new(std::time::Duration::from_millis(60)).await,
                    Err(_) => {
                        result.set(Some(Err("Measurement stopped".into())));
                        break;
                    }
                }
            }
        });
    });
    let btn = "padding:6px 10px;background:#35383e;color:white;border:0;border-radius:4px;";
    let row = "display:grid;grid-template-columns:40px 170px 64px 145px 190px 100px;align-items:center;padding:9px 4px;border-top:1px solid #414449;";
    let mut refused = screen.refused;
    rsx! {
        div{style:"width:740px;padding:18px;background:#202226;color:#eee;font:13px sans-serif;border-radius:6px;",tabindex:0,autofocus:true,onkeydown:move|e|if e.key().to_string()=="Escape"{open.set(false)},
            div{style:"display:flex;align-items:center;gap:12px;margin-bottom:14px;",
                strong{style:"flex:1;","Samples against close mics"}
                button{style:btn,onclick:move |_|mode.set(false),"Microphones…"}
                button{style:btn,onclick:move |_|open.set(false),"×"}
            }
            match result(){
                None=>rsx!{"Measuring returns…"},
                Some(Err(why))=>rsx!{"{why}"},
                Some(Ok(rows))=>rsx!{
                    div{style:"{row}color:#a6afbf;",span{"Use"}span{"Sample"}span{"Hits"}span{"r before → after"}span{"Sum vs mics · dB"}span{"Proposal"}}
                    for r in &rows{
                        {
                            let id=r.track;
                            let checked=selected.read().contains(&id);
                            rsx!{div{style:row,
                                button{role:"checkbox",disabled:!r.flip,aria_checked:if checked{"true"}else{"false"},style:"width:18px;height:18px;border:1px solid #747984;color:white;padding:0;border-radius:3px;",background:if checked{"#176cbc"}else{"#151518"},onclick:move |_|{if checked{selected.write().remove(&id);}else{selected.write().insert(id);}},if checked{"✓"}}
                                span{"{r.name}"}span{"{r.hits}"}
                                if r.hits>0{
                                    span{{format!("{:+.2} → {:+.2}",r.r,if r.flip{-r.r}else{r.r})}}
                                    span{{format!("{:+.2} → {:+.2}",r.before_db,r.after_db)}}
                                    span{if r.flip{"Flip Ø"}else{"Keep"}}
                                }else{span{style:"grid-column:4/7;color:#ffb868;",if r.silent{"Silent return"}else{"No paired hits"}}}
                            }}
                        }
                    }
                    div{style:"display:flex;align-items:center;gap:10px;margin-top:14px;",
                        span{style:"flex:1;color:#b6bfca;","Whole return · median attack · 24 ms"}
                        button{style:"{btn}background:#176cbc;",disabled:selected.read().is_empty(),onclick:move |_|{
                            if *screen.project.peek()!=song{refused.set(Some("Song changed. Measure again.".into()))}
                            else{screen.run_actions(edits(&song,&rows,&selected.peek()))}
                            open.set(false)
                        },"Apply selected"}
                    }
                }
            }
        }
    }
}

#[test]
fn samples_against_mics_leave_silence_and_positive_attacks_alone() {
    let wave = vec![0.5; 8000];
    let check = |v| compare(TrackId(1), "Kick".into(), &wave, &vec![v; 8000]);
    assert!(check(0.).silent);
    assert!(!check(0.2).flip);
    let r = check(-0.25);
    assert_eq!(r.hits, 1);
    assert!(r.flip && r.before_db < -6. && r.after_db > 3.);
}
#[test]
#[ignore = "Needs the scratch album"]
fn samples_against_mics_album() {
    use project::Project;
    let engine = crate::tests::common::engine();
    let path = std::path::PathBuf::from(std::env::var_os("PRINT_SONG").unwrap());
    engine.open_song_file(&path).unwrap();
    let song = engine.project.state();
    let rows = measure(&song, &[TrackId(4)], path.parent().unwrap()).unwrap();
    println!("{rows:?}");
    for id in [11, 20] {
        assert!(rows.iter().any(|r| r.track.0 == id && r.flip))
    }
    assert!(rows.iter().any(|r| r.track.0 == 31 && r.silent));
    assert!(edits(&song, &rows, &BTreeSet::new()).is_empty());
    assert_eq!(edits(&song, &rows, &[TrackId(11), TrackId(20)].into()).len(), 2);
}
