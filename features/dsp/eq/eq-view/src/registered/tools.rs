//! Translate drawn or measured log-frequency curves into ordinary band edits.
use super::*;
use eq::id;
use eq_dsp::analyzer::{AnalyzerSnapshot, sharing};

use super::fitting::{self, Bell};

pub(super) fn peaks(s: &AnalyzerSnapshot) -> Vec<(f64, f64)> {
    let mut peaks = s
        .post_db
        .windows(3)
        .enumerate()
        .filter_map(|(i, db)| {
            let hz = *s.freq_hz.get(i + 1)?;
            (db[1] > -90. && db[1] > db[0] && db[1] >= db[2] && (20.0..=20000.0).contains(&hz)).then_some((f64::from(hz), f64::from(db[1])))
        })
        .collect::<Vec<_>>();
    peaks.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut visible = Vec::<(f64, f64)>::new();
    for peak in peaks {
        if visible.iter().all(|p| (p.0 / peak.0).log2().abs() > 0.14) {
            visible.push(peak);
        }
        if visible.len() == 24 {
            break;
        }
    }
    visible
}

pub(super) fn add_bells(face: &FaceProps, curve: &[Bell]) -> Option<usize> {
    let slots = (0..eq::BANDS).filter(|&i| hardware::plain_of(face, &eq::band_id(id::BAND_ON, i), 0.) < 0.5);
    let mut first = None;
    for (band, &(hz, gain, q)) in slots.zip(curve) {
        first.get_or_insert(band);
        // A disabled slot may have been dynamic or keyed. Start from a clean bell.
        for field in eq::BAND_IDS.into_iter().skip(1).chain([id::BAND_ON]) {
            if let Some((p, old)) = hardware::value_of(face, &eq::band_id(field, band)) {
                let v = match field {
                    id::BAND_ON => 1.,
                    id::BAND_SHAPE => 0.,
                    id::BAND_GAIN => gain,
                    id::BAND_FREQ => hz,
                    id::BAND_Q => q,
                    _ => p.default,
                };
                if old != v {
                    face.on_change.call((p.id.clone(), p.clamp(v)));
                }
            }
        }
    }
    first
}

#[component]
pub(super) fn Monitor(
    face: FaceProps,
    mut selected: Signal<usize>,
    mut snapshot: Signal<AnalyzerSnapshot>,
    mut source: Signal<Option<u64>>,
    mut grabbing: Signal<bool>,
    mut file: Signal<Option<(Vec<f32>, Vec<f32>)>>,
) -> Element {
    let mut reference = use_signal(|| None::<u64>);
    let mut frozen = use_signal(|| false);
    let mut amount = use_signal(|| 65_u8);
    let mut count = use_signal(|| 8_usize);
    let mut message = use_signal(String::new);
    let mut instances = sharing::list_others(0);
    instances.sort_by_key(|entry| entry.0);
    #[cfg(not(target_arch = "wasm32"))]
    use_future(move || async move {
        loop {
            futures_timer::Delay::new(std::time::Duration::from_millis(40)).await;
            if !frozen()
                && !grabbing()
                && let Some(id) = source()
            {
                if let Some(analyzer) = sharing::analyzer(id) {
                    analyzer.set_external_source(reference().filter(|peer| *peer != id));
                    let mut settings = analyzer.settings();
                    settings.show_external = true;
                    settings.show_collisions = true;
                    analyzer.set_settings(settings);
                    analyzer.tick(25.);
                    let mut next = analyzer.snapshot();
                    if let Some((hz, db)) = &*file.peek() {
                        next.ext_freq_hz.clone_from(hz);
                        next.ext_db.clone_from(db);
                        next.collision.clear();
                    }
                    snapshot.set(next);
                } else {
                    source.set(None);
                    snapshot.set(AnalyzerSnapshot::default());
                }
            }
        }
    });
    let mut fit = move |edits: Vec<Bell>| {
        if let Some(i) = add_bells(&face, &edits) {
            selected.set(i);
            message.set(String::new());
        } else {
            message.set(
                if edits.is_empty() {
                    "No usable difference or peak"
                } else {
                    "All bands in use"
                }
                .into(),
            );
        }
    };

    rsx! {
        label { "Monitor "
            select { onchange: move |e| {
                source.set(e.value().parse().ok()); grabbing.set(false); file.set(None);
                reference.set(None);
                snapshot.set(AnalyzerSnapshot::default());
                frozen.set(false);
            },
                option { value: "", "Off" }
                for (id, name) in &instances {
                    option { value: "{id}", selected: source() == Some(*id), "{name}" }
                }
            }
        }
        if source().is_some() {
            label { "Compare "
                select { onchange: move |e| { reference.set(e.value().parse().ok()); file.set(None); frozen.set(false); grabbing.set(false); },
                    option { value: "", selected: reference().is_none(), "Sidechain" }
                    for (id, name) in &instances {
                        if Some(*id) != source() { option { value: "{id}", selected: reference() == Some(*id), "{name}" } }
                    }
                }
            }
            if let Some(instance)=source() { InstanceEditor {key:"{instance}-{selected}",instance,band:selected()} }
            button { onclick: move |_| frozen.toggle(), if frozen() { "Resume" } else { "Freeze" } }
            button { onclick: move |_| grabbing.toggle(), if grabbing() { "Finish grab" } else { "Grab peaks" } }
            details { style:"flex-basis:100%",
                summary { style:"cursor:pointer", "Match EQ" }
                div { style:"display:flex;align-items:center;gap:12px;flex-wrap:wrap;margin-top:8px",
                    label { "Reference WAV "
                        input { r#type:"file", accept:".wav,audio/wav", onchange:move |evt| async move {
                            let Some(upload)=evt.files().into_iter().next() else {return};
                            if upload.size()>256*1024*1024 {message.set("WAV exceeds 256 MiB".into());return}
                            let Some(id)=source() else {return};
                            let tilt=sharing::analyzer(id).map_or(0.,|a|a.settings().tilt_db_per_oct);
                            let Ok(bytes)=upload.read_bytes().await else {message.set("Cannot read WAV".into());return};
                            if source()!=Some(id) {return}
                            match fitting::reference(&bytes,tilt) {
                                Ok(data)=>{file.set(Some(data)); frozen.set(false); grabbing.set(false); message.set("Using WAV reference".into());}
                                Err(err)=>message.set(err.into())
                            }
                        } }
                    }
                    if file.read().is_some() { button { onclick:move |_| {file.set(None); frozen.set(false); message.set(String::new());}, "Use live reference" } }
                    label { "Amount {amount}% " input { r#type:"range", min:0,max:100,value:"{amount}",oninput:move |e| if let Ok(n)=e.value().parse(){amount.set(n)} } }
                    label { "Bands {count} " input { r#type:"range", min:1,max:24,value:"{count}",oninput:move |e| if let Ok(n)=e.value().parse(){count.set(n)} } }
                    button { onclick:move |_| fit(fitting::fit(fitting::difference(&snapshot.read(),f64::from(amount())/100.),count())), "Apply match" }
                }
            }
            "{message}"
        }
    }
}

pub(super) fn spectrum(s: &AnalyzerSnapshot) -> Element {
    let line = |hz: &[f32], db: &[f32]| {
        hz.iter()
            .zip(db)
            .filter(|(f, _)| (20.0..=20000.0).contains(*f))
            .map(|(&f, &v)| format!("{:.1},{:.1} ", panel::x_at(f64::from(f)), (-v * 2.5).clamp(0., 246.)))
            .collect::<String>()
    };
    let main = line(&s.freq_hz, &s.post_db);
    let external = line(&s.ext_freq_hz, &s.ext_db);
    rsx! {
        for (&hz, &amount) in s.freq_hz.iter().zip(&s.collision) {
            if amount > 0.05 && (20.0..=20000.0).contains(&hz) {
                rect { x: "{panel::x_at(f64::from(hz))}", width: "3", height: "246", fill: "#fa6557", opacity: "{amount * 0.5}" }
            }
        }
        polyline { points: main, stroke: "#789edf", stroke_width: "1.4", fill: "none" }
        polyline { points: external, stroke: "#eeb066", stroke_width: "1.4", fill: "none" }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn match_ignores_level_and_tracks_tone() {
        let mut s = AnalyzerSnapshot {
            freq_hz: vec![125., 250., 500.],
            post_db: vec![-30., -20., -30.],
            ext_freq_hz: vec![125., 250., 500.],
            ext_db: vec![-20., -10., -20.],
            ..Default::default()
        };
        assert!(fitting::fit(fitting::difference(&s, 1.), 8).is_empty());
        assert_eq!(peaks(&s), vec![(250., -20.)]);
        s.ext_db[2] += 9.;
        let curve = fitting::difference(&s, 1.);
        assert!(curve[0].1 < 0. && curve.last().unwrap().1 > 0.);
        assert_eq!(fitting::sketch(&[(320., 107.)])[0].1, 4.);
    }
}

/// The monitor target is explicit. Its controls write to that engine mailbox,
/// independently of the open panel's local preset and undo history.
#[component]
fn InstanceEditor(instance: u64, band: usize) -> Element {
    let mut target = use_signal(|| eq::band_position(band, id::BAND_GAIN).unwrap_or_default());
    let mut refresh = use_signal(|| 0u32);
    let mut status = use_signal(String::new);
    let _ = refresh();
    #[cfg(not(target_arch = "wasm32"))]
    use_future(move || async move {
        loop {
            futures_timer::Delay::new(std::time::Duration::from_millis(150)).await;
            refresh.with_mut(|r| *r = r.wrapping_add(1));
        }
    });
    let Some(remote) = sharing::controls(instance) else {
        return rsx! {};
    };
    let parameters = eq::parameters();
    let values = (remote.values)().0.to_vec();
    let editing = remote.clone();
    let face = FaceProps {
        parameters,
        values,
        form: FormFactor::Panel,
        name: String::new(),
        processor: PROCESSOR.into(),
        bypassed: false,
        on_bypass: None,
        on_change: EventHandler::new(move |(id, v)| {
            if let Some(i) = eq::parameters().iter().position(|p| p.id == id) {
                (editing.set)(i, v);
                refresh.with_mut(|r| *r = r.wrapping_add(1));
            }
        }),
    };
    let waiting = (remote.learning)().is_some();
    let learn = remote.clone();
    rsx! {
        details {style:"flex-basis:100%",
            summary {style:"cursor:pointer","Edit monitored EQ · Band {band+1} / MIDI Learn"}
            div {style:"display:grid;grid-template-columns:repeat(auto-fit,minmax(108px,1fr));gap:8px;margin:10px 0",
                for field in eq::BAND_IDS { {panel::control(&face,&eq::band_id(field,band),false)} }
                {panel::control(&face,id::OUTPUT,false)}
            }
            if let Some(mask)=(remote.mask)(band) {
                div {style:"display:flex;flex-wrap:wrap;gap:5px;margin:10px 0",
                    span {"Speakers "}
                    for (i,name) in (remote.speakers)().iter().enumerate() {
                        {let handle=remote.clone(); let bit=1u16<<i; rsx! {
                            button {style:if mask&bit!=0 {"background:#39796d"} else {""},aria_pressed:if mask&bit!=0 {"true"} else {"false"},
                                onclick:move |_| { (handle.select)(band,mask^bit); refresh.with_mut(|r|*r=r.wrapping_add(1)); },"{name}"}
                        }}
                    }
                }
            }
            label { "MIDI target "
                select { onchange:move |e| if let Ok(i)=e.value().parse(){target.set(i);status.set(String::new());},
                    for (i,p) in face.parameters.iter().enumerate() {
                        option { value:"{i}",selected:i==target(),"{p.name}" }
                    }
                }
            }
            button {onclick:move |_| {
                let ok=(learn.learn)((!waiting).then_some(target()));
                status.set(if ok {String::new()} else {"This control requires latency compensation".into()});
                refresh.with_mut(|r|*r=r.wrapping_add(1));
            }, if waiting {"Cancel learn"} else {"Learn CC"} }
            button {onclick:move |_| {(remote.forget)(target());(remote.learn)(None);status.set("Mapping cleared".into());}, "Forget CC"}
            if waiting { " Move a MIDI controller on the routed MIDI input." }
            "{status}"
        }
    }
}
