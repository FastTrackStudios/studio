use window_parts::{Button, Dialog, Tick, Tone, look};

use super::*;

#[component]
pub(crate) fn Window() -> Element {
    let screen: Screen = use_context();
    if !(screen.align)() {
        return rsx! {};
    }
    rsx! {Choose{}}
}

#[component]
fn Choose() -> Element {
    let screen: Screen = use_context();
    let mut open = screen.align;
    let mode = use_signal(|| !samples::groups(&screen.project.peek(), &screen.timeline.peek().presence.tracks).is_empty());
    rsx! {
        crate::dialogs::Escape { close: move |()| open.set(false) }
        if mode() {
            samples::Panel { mode }
        } else {
            Load {}
        }
    }
}

#[component]
fn Load() -> Element {
    crate::screen::use_dialog_keys();
    let screen: Screen = use_context();
    let mut open = screen.align;
    let Some(hub) = screen.platform.hub.as_ref() else {
        return rsx! { Says { text: "No engine", onclose: move |()| open.set(false) } };
    };
    let engine = hub.borrow().engine().clone();
    let stop = engine.clone();
    use_drop(move || {
        stop.audition.stop();
    });
    let song = use_hook(|| screen.project.peek().clone());
    let mut ready = use_signal(|| None::<Result<Kit, String>>);
    use_hook(|| {
        let engine = engine.clone();
        let song = song.clone();
        let timeline = screen.timeline.peek();
        let tracks = timeline.presence.tracks.clone();
        let from = timeline.presence.time_selection.map_or(timeline.presence.edit_cursor, |r| r.start);
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || drop(tx.send(measure(&engine, &song, &tracks, None, from))));
        spawn(async move {
            loop {
                match rx.try_recv() {
                    Ok(result) => {
                        ready.set(Some(result));
                        break;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => futures_timer::Delay::new(std::time::Duration::from_millis(40)).await,
                    Err(_) => {
                        ready.set(Some(Err("Measurement interrupted".into())));
                        break;
                    }
                }
            }
        });
    });
    let mut refused = screen.refused;
    match ready() {
        Some(Ok(data)) => rsx! {Page{data,
            close:move |_|open.set(false),
            apply:move |kit:Kit|{
                if *screen.project.peek()!=song{refused.set(Some("Song changed. Measure again.".into()));open.set(false);return}
                let edits=kit.edits(&song);
                if !edits.is_empty(){screen.run_actions(edits)}
                open.set(false);
            },
            listen:move |x:Vec<f32>|{
                let rate=engine.audition.rate as usize;
                let generation=engine.audition.stop();
                let samples=(0..x.len()*rate/RATE).map(|i|[x[i*RATE/rate];2]).collect();
                if let Err(why)=engine.audition.play(generation,samples){refused.set(Some(why))}
            }
        }},
        other => {
            let text = other.and_then(Result::err).unwrap_or_else(|| "Measuring microphones…".into());
            rsx! { Says { text, onclose: move |()| open.set(false) } }
        }
    }
}

/// The dialog while there's no kit to show yet.
#[component]
fn Says(text: String, onclose: EventHandler<()>) -> Element {
    rsx! {
        Dialog { title: "Align microphones", width: 420, over: 800, onclose,
            div { class: "fts-w-note", "{text}" }
        }
    }
}

fn wave(m: &Mic, fix: Fix, t: usize) -> String {
    use std::fmt::Write;
    let points = (t - 480..t + 960).map(|i| m.sample(i, fix)).collect::<Vec<_>>();
    let peak = points.iter().map(|x| x.abs()).fold(1e-6f32, f32::max);
    let mut s = String::new();
    for (i, v) in points.iter().enumerate() {
        write!(s, "{i},{:.1} ", 66. - v * 60. / peak).unwrap()
    }
    s
}
fn delay(f: Fix) -> String {
    format!(
        "{:+}  ·  {:+.3} ms  {}",
        f.samples,
        f.samples as f64 / 48.,
        if f.flip { "Ø" } else { "+" }
    )
}

#[component]
pub(super) fn Page(data: Kit, close: EventHandler<()>, apply: EventHandler<Kit>, listen: EventHandler<Vec<f32>>) -> Element {
    let mut kit = use_signal(|| data);
    let mut first = use_signal(|| true);
    let mut focus = use_signal(|| {
        kit.peek()
            .mics
            .iter()
            .position(|m| m.name.to_lowercase().contains("snare"))
            .unwrap_or(0)
    });
    let mut after = use_signal(|| true);
    let k = kit.read();
    let selected = focus();
    let a = &k.mics[k.reference];
    let b = &k.mics[selected];
    let kick = if first() {
        k.mics
            .iter()
            .find(|m| m.name.to_lowercase().contains("kick") && !m.name.to_lowercase().contains("trig"))
            .unwrap_or(b)
    } else {
        b
    };
    let row = "display:grid;grid-template-columns:40px 165px 157px 157px 110px 102px 1fr;align-items:center;min-height:32px;gap:4px;padding:0 8px;";
    let mut adjust = move |(i, by): (usize, i32)| {
        let mut k = kit.write();
        if k.reference == i || k.mics[i].follows.is_some() {
            return;
        }
        let m = &mut k.mics[i];
        m.apply = true;
        if by == 0 {
            m.proposed.flip ^= true
        } else {
            m.proposed.samples = (m.proposed.samples + by).clamp(-4800, 4800)
        }
        k.link();
    };
    let keys = move |event: KeyboardEvent| {
        let i = focus();
        match event.key().to_string().as_str() {
            "u" | "U" => {
                let mut k = kit.write();
                if i != k.reference && k.mics[i].follows.is_none() {
                    k.mics[i].apply ^= true;
                    k.link();
                }
            }
            "ArrowUp" => {
                first.set(false);
                focus.set(i.saturating_sub(1));
            }
            "ArrowDown" => {
                first.set(false);
                focus.set((i + 1).min(kit.peek().mics.len() - 1));
            }
            "ArrowLeft" => adjust((i, -1)),
            "ArrowRight" => adjust((i, 1)),
            "f" | "F" => adjust((i, 0)),
            "a" | "A" => listen.call(kit.peek().matched(None)[0].clone()),
            "b" | "B" => listen.call(kit.peek().matched(None)[1].clone()),
            _ => {}
        }
    };
    const REFERENCE: &str = look::LIT;
    const MICROPHONE: &str = look::WARN;
    rsx! {
        Dialog { title: "Align microphones", width: 1040, over: 800, onclose: move |()| close.call(()), onkey: keys,
            beside: rsx! {
                span { style: "color:{REFERENCE};", "Reference · {a.name}" }
                Button {
                    disabled: selected == k.reference || !b.audio.iter().any(|x| x.abs() > 1e-7),
                    onpress: move |()| {
                        // The button is disabled on silent rows.
                        kit.write().choose(focus()).expect("audible reference");
                    },
                    "Use focused mic"
                }
            },
            div { class: "fts-w-note", style: "flex:none; display:flex; gap:10px;",
                span { style: "color:{REFERENCE};", "{a.name}" }
                span { style: "color:{MICROPHONE};", "Microphone" }
                span { if after() { "After" } else { "Before" } }
            }
            div { style: "flex:none; display:flex; gap:12px;",
                for (n , (title , mic)) in [("Kick", kick), ("Snare", b)].into_iter().enumerate() {
                    div { style: "flex:1 1 0; min-width:0; box-sizing:border-box; padding:6px 8px; border:1px solid {look::LINE}; border-radius:8px; background:{look::GROUND};",
                        {format!("{} hit   ·   {}   ·   30 ms    r {:+.3}", title, mic.name, correlation(a, mic, mic.value(after()), k.hits[n]))}
                        svg { view_box: "0 0 1440 132", width: "100%", height: "100", preserve_aspect_ratio: "none",
                            path { d: "M0 66H1440 M480 0V132", stroke: look::HOVER, stroke_width: "2" }
                            polyline { fill: "none", stroke: REFERENCE, stroke_width: "2", points: wave(a, a.old, k.hits[n]) }
                            polyline { fill: "none", stroke: MICROPHONE, stroke_width: "2", points: wave(mic, mic.value(after()), k.hits[n]) }
                        }
                    }
                }
            }
            div { class: "fts-w-note", style: "flex:none; display:flex; gap:12px;",
                for p in k.readings() {
                    span { style: "flex:1 1 0; min-width:0;",
                        {format!("{} pair   r {:+.3} → {:+.3}    ·    20–120 Hz   {:.2} → {:.2} dBFS", p.drum, p.before.r, p.after.r, p.before.low_dbfs, p.after.low_dbfs)}
                    }
                }
            }
            div { class: "fts-w-note", style: "flex:none; {row}",
                for name in ["Use", "Microphone", "Before · smp / ms", "Proposed · smp / ms", "r before → after", "Sample / Ø", "Status"] {
                    span { "{name}" }
                }
            }
            div { class: "fts-w-list", style: "min-height:120px;",
                for (i , m) in k.mics.iter().enumerate() {
                    div {
                        style: "flex:none; {row} border-top:1px solid {look::LINE};",
                        background: if selected == i { "#22395f" } else { "transparent" },
                        Tick {
                            on: m.apply,
                            label: "",
                            disabled: i == k.reference || m.follows.is_some(),
                            aria_label: "Use {m.name}",
                            ontick: move |_| {
                                let mut k = kit.write();
                                k.mics[i].apply ^= true;
                                k.link();
                            },
                        }
                        Button {
                            bar: true,
                            tone: Tone::Quiet,
                            style: "min-width:0; justify-content:flex-start; overflow:hidden; text-overflow:ellipsis; color:{look::TEXT};",
                            onpress: move |()| {
                                first.set(false);
                                focus.set(i);
                            },
                            "{m.name}"
                        }
                        span { {delay(m.old)} }
                        span { {delay(m.proposed)} }
                        span { {format!("{:+.2} → {:+.2}", correlation(a, m, m.old, k.at(i)), correlation(a, m, m.value(true), k.at(i)))} }
                        div { style: "display:flex; gap:4px;",
                            if i != k.reference && m.follows.is_none() {
                                for (text , by , does) in [("−", -1, "One sample earlier"), ("+", 1, "One sample later"), ("Ø", 0, "Flip the polarity")] {
                                    Button {
                                        bar: true,
                                        style: "width:26px; padding:0;",
                                        title: does,
                                        aria_label: does,
                                        onpress: move |()| {
                                            first.set(false);
                                            focus.set(i);
                                            adjust((i, by));
                                        },
                                        "{text}"
                                    }
                                }
                            }
                        }
                        span { class: "fts-w-note", "{m.reason}" }
                    }
                }
            }
            div { class: "fts-w-foot",
                for (name , changed , pair) in [("Kit A", false, false), ("Kit B", true, false), ("Pair A", false, true), ("Pair B", true, true)] {
                    Button {
                        onpress: move |()| {
                            after.set(changed);
                            listen.call(kit.peek().matched(pair.then_some(focus()))[usize::from(changed)].clone());
                        },
                        "{name}"
                    }
                }
                Button { onpress: move |()| listen.call(Vec::new()), "Stop" }
                span { class: "fts-w-note", style: "flex:1 1 0;", "Level matched · 48 kHz" }
                Button { tone: Tone::Main, onpress: move |()| apply.call(kit()), "Apply selected" }
            }
        }
    }
}
