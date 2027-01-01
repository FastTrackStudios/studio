//! The selected item: its gain checked before it's set, its fades, how it
//! plays, what it plays, and its envelopes' points relative to its start.
use audio_item::{AudioItem, AudioItemAction, ChannelMode, StretchMode, inverted, stretch_mode};
use automation::{AutomationAction, Envelope, EnvelopeId, Target};
use curve::Point;
use dioxus::prelude::*;
use item::{Fade, FadeEnd, FadeShape, Item, ItemAction, ItemId};
use item_editing::{Levels, TRUE_PEAK_LIMIT};
use project::ProjectState;

use crate::{Edit, Number, Reads};
use components::Press;

fn add(project: &ProjectState, target: Target, at: f64) -> AutomationAction {
    if let Some(lane) = project.automation.on(&target.address()) {
        let mut point = Point::new(at, lane.value_at(at).unwrap_or_else(|| target.neutral()));
        point.shape = lane.default_shape;
        AutomationAction::AddPoint { id: lane.id, point }
    } else {
        let last = project.automation.envelopes().iter().map(|lane| lane.id.0).max().unwrap_or(0);
        let point = Point::new(at, target.neutral());
        let mut envelope = Envelope::new(EnvelopeId(last + 1), target);
        envelope.points.push(point);
        AutomationAction::AddEnvelope { envelope }
    }
}

#[component]
pub(super) fn Properties(
    project: ReadSignal<ProjectState>,
    id: ItemId,
    playhead: ReadSignal<f32>,
    reads: ReadSignal<Reads>,
    send: EventHandler<Edit>,
    /// A gain being chosen, drawn on the lanes; nothing, it's done with.
    onpropose: EventHandler<Vec<ItemAction>>,
) -> Element {
    let look = theme::current::use_look();
    let chrome = &look.chrome;
    let mut chosen = use_signal(|| 0usize);
    let state = project.read();
    let Some(item) = state.items.get(id) else { return rsx! {} };
    let Some(audio) = AudioItem::from_data(&item.data) else {
        return rsx! {};
    };
    let flipped = inverted(&item.data);
    let change = move |action: AudioItemAction| {
        let change = action.to_item_action(&project.peek().items);
        if let Ok(action) = change {
            send.call(Edit::Items(vec![action]));
        }
    };
    let stretch = move |mode: Option<StretchMode>| {
        let kept = ItemAction::SetPreservePitch {
            id,
            preserve: mode.is_some(),
        };
        let mode = mode.and_then(|mode| {
            let set = AudioItemAction::SetStretchMode { id, mode };
            set.to_item_action(&project.peek().items).ok()
        });
        send.call(Edit::Items([kept].into_iter().chain(mode).collect()));
    };
    let lanes = [
        ("Volume", Target::ItemVolume(id)),
        ("Pan", Target::ItemPan(id)),
        ("Mute", Target::ItemMute(id)),
        ("Pitch", Target::ItemPitch(id)),
    ];
    let target = lanes[chosen()].1.clone();
    let range = target.range();
    let home = target.neutral();
    let value_unit = if chosen() == 3 { " st" } else { "" };
    let lane = state.automation.on(&target.address());
    let beats = lane.is_some_and(|lane| lane.time == automation::EnvelopeTime::Beats);
    let unit = if beats { " beats" } else { " s" };
    let local = |seconds| {
        if beats {
            state.tempo.beats_at(time::Seconds(seconds)).0
        } else {
            seconds
        }
    };
    let length = local(item.length);
    let at = local((f64::from(playhead()) - item.position).clamp(0.0, item.length));
    let occupied = lane.is_some_and(|lane| lane.points.iter().any(|p| (p.at - at).abs() < 1e-6));
    let row = "display:flex; align-items:center; flex-wrap:wrap; gap:4px;";
    rsx! {
        div { style: "position:absolute; z-index:4; top:38px; left:4px; width:340px; max-width:calc(100% - 8px); max-height:calc(100% - 42px); box-sizing:border-box; overflow:auto; display:flex; flex-direction:column; gap:8px; padding:10px; border:1px solid {chrome.border.css()}; border-radius:8px; background:{chrome.surface.css()}; color:{chrome.text.css()}; font-size:12px;",
            Level { project, id, reads, send, onpropose }
            Fades { fade_in: item.fade_in, fade_out: item.fade_out, id, send }
            Playback { item: item.clone(), send }
            div { style: "{row} justify-content:space-between;",
                strong { "Channels" }
                Press { name: "Invert polarity", word: "Invert polarity", on: flipped, onpress: move |()| change(AudioItemAction::SetItemPolarity { id, inverted: !flipped }) }
            }
            div { style: "{row}",
                for (name, channels) in [("Normal",ChannelMode::Normal),("Mono",ChannelMode::Mono),("Left",ChannelMode::Left),("Right",ChannelMode::Right)] {
                    Press { name, word: name, on: channels == audio.channels, onpress: move |()| change(AudioItemAction::SetChannelMode { id, channels }) }
                }
            }
            div { style: "{row}",
                strong { style: "margin-right:auto;", "Stretch" }
                // Pitch with speed, or kept: then what it looks after.
                Press { name: "Tape", word: "Tape", on: !item.preserve_pitch, onpress: move |()| stretch(None) }
                for (name, mode) in [("Balanced", StretchMode::Balanced), ("Attacks", StretchMode::Attacks), ("Sustained", StretchMode::Sustained)] {
                    Press { name, word: name, on: item.preserve_pitch && mode == stretch_mode(&item.data), onpress: move |()| stretch(Some(mode)) }
                }
            }
            Source { item: item.clone(), reads }
            strong { style:"border-top:1px solid {chrome.border.css()}; padding-top:10px;", "Item envelope" }
            div { style:"{row}",
                for (n,(name,_)) in lanes.into_iter().enumerate() {
                    Press { name, word: name, on: chosen() == n, onpress: move |()| chosen.set(n) }
                }
            }
            div { style:"{row} justify-content:space-between;",
                span { "From item start" }
                Press { name:"Add point at playhead", word: format!("+ Point at {at:.3}{unit}"), off: occupied, onpress: move |()| {
                    let action = add(&project.peek(), target.clone(), at);
                    send.call(Edit::Envelope(action));
                } }
            }
            if let Some(envelope) = lane {
                for (point, &p) in envelope.identified() {
                    {
                        let id = envelope.id;
                        let move_to = move |to| send.call(Edit::Envelope(AutomationAction::MovePoint { id, point, to }));
                        rsx! {
                            div { key:"{point:?}", style:"{row} justify-content:space-between;",
                                Number { name:"Point time", value:p.at, home:0., range:(0.,length), per_px:0.01, step:0.001, unit, onset:move |at| move_to(Point { at,..p }) }
                                Number { name:"Point value", value:p.value, home, range, per_px:if chosen() == 3 {0.1} else {0.01}, step:if chosen()==2 {1.} else {0.01}, unit:value_unit, onset:move |value| move_to(Point { value,..p }) }
                                Press { name:"Remove point", word:"Remove", onpress:move |()| send.call(Edit::Envelope(AutomationAction::DeletePoint { id, point })) }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// What's above each part of the panel.
fn row_style() -> &'static str {
    "display:flex; align-items:center; flex-wrap:wrap; gap:4px;"
}

fn db(gain: f64) -> f64 {
    20.0 * gain.max(1e-9).log10()
}

/// What `id` was last measured as.
fn levels_of(reads: &Reads, id: ItemId) -> Option<Levels> {
    reads.levels.as_ref().filter(|(item, _)| *item == id).and_then(|(_, said)| *said)
}

/// The gain that takes an item measured as `levels` to `lufs`, if it can be
/// said.
#[must_use]
fn gain_to(levels: &Levels, lufs: f64) -> Option<f64> {
    levels.lufs.map(|now| lufs - now)
}

/// The item's gain: chosen, heard against its true peak, then set.
#[component]
fn Level(
    project: ReadSignal<ProjectState>,
    id: ItemId,
    reads: ReadSignal<Reads>,
    send: EventHandler<Edit>,
    onpropose: EventHandler<Vec<ItemAction>>,
) -> Element {
    let look = theme::current::use_look();
    let chrome = &look.chrome;
    // What it's measured from: asked again when that changes, not its gain.
    let heard = use_memo(move || {
        let project = project.read();
        let item = project.items.get(id)?;
        let audio = AudioItem::from_data(&item.data)?;
        Some((
            audio.source,
            audio.channels as u8,
            item.offset,
            item.length,
            item.rate,
            item.stretch_markers.clone(),
        ))
    });
    use_effect(move || {
        if heard.read().is_some() {
            send.call(Edit::Levels(id));
        }
    });
    let gain = use_memo(move || {
        let project = project.read();
        project
            .items
            .get(id)
            .and_then(|item| AudioItem::from_data(&item.data))
            .map_or(1.0, |audio| audio.gain)
    });
    let mut proposed = use_signal(|| None::<f64>);
    // Set, by this or by anything else: nothing is proposed any more.
    use_effect(move || {
        gain();
        if proposed.peek().is_some() {
            proposed.set(None);
        }
    });
    let mut propose = move |to: f64| {
        let to = to.clamp(-60.0, 60.0);
        let now = db(*gain.peek());
        let next = ((to - now).abs() > 0.005).then_some(to);
        proposed.set(next);
        let drawn = next.and_then(|to| {
            let set = AudioItemAction::SetItemGain {
                id,
                gain: 10f64.powf(to / 20.0),
            };
            set.to_item_action(&project.peek().items).ok()
        });
        onpropose.call(drawn.into_iter().collect());
    };
    let levels = levels_of(&reads.read(), id);
    let now = db(gain());
    let to = proposed().unwrap_or(now);
    let peak = levels.and_then(|levels| levels.peak_at(to));
    let over = peak.is_some_and(|peak| peak > TRUE_PEAK_LIMIT + 0.005);
    let most = levels.and_then(|levels| levels.most_gain());
    let loud = levels.and_then(|levels| levels.lufs).map(|lufs| lufs + to);
    let said = match (peak, loud) {
        (Some(peak), Some(loud)) => format!("True peak {peak:.1} dBTP · {loud:.1} LUFS"),
        (Some(peak), None) => format!("True peak {peak:.1} dBTP"),
        _ if levels.is_some() => "Silent".to_owned(),
        _ => "Measuring\u{2026}".to_owned(),
    };
    let ink = if over { look.states.rec.css() } else { chrome.text_dim.css() };
    rsx! {
        div { style: "{row_style()}",
            strong { style: "margin-right:auto;", "Gain" }
            Number { name: "Item gain", value: to, home: 0.0, range: (-60.0, 60.0), per_px: 0.1, step: 0.1, unit: " dB", signed: true, onset: move |to| propose(to) }
            Number {
                name: "Item loudness", value: loud.unwrap_or(-70.0), home: -16.0, range: (-70.0, 0.0), per_px: 0.1, step: 0.1, unit: " LUFS",
                off: loud.is_none(),
                onset: move |lufs| if let Some(to) = levels.and_then(|levels| gain_to(&levels, lufs)) { propose(to) },
            }
        }
        div { style: "{row_style()}",
            span { "data-item-peak": "{over}", style: "margin-right:auto; color:{ink}; font-variant-numeric:tabular-nums;", "{said}" }
            if proposed().is_some() {
                Press { name: "Leave the gain", word: "Cancel", onpress: move |()| propose(db(*gain.peek())) }
                if let Some(most) = most.filter(|_| over) {
                    Press { name: "Set the gain", word: format!("Set {most:+.1} dB, the most under {TRUE_PEAK_LIMIT:.0} dBTP"), on: true, onpress: move |()| {
                        onpropose.call(Vec::new());
                        send.call(Edit::SetGain { item: id, db: most });
                    } }
                } else {
                    Press { name: "Set the gain", word: format!("Set {to:+.1} dB"), on: true, onpress: move |()| {
                        onpropose.call(Vec::new());
                        send.call(Edit::SetGain { item: id, db: to });
                    } }
                }
            }
        }
    }
}

/// The shapes a fade has, as they're offered.
const SHAPES: [(FadeShape, &str); 8] = [
    (FadeShape::Linear, "Straight"),
    (FadeShape::EqualPower, "Equal power"),
    (FadeShape::FastStart, "Fast start"),
    (FadeShape::FastEnd, "Fast end"),
    (FadeShape::FastStartSteep, "Faster start"),
    (FadeShape::FastEndSteep, "Faster end"),
    (FadeShape::SlowStartEnd, "S"),
    (FadeShape::SlowStartEndSteep, "Steep S"),
];

/// The path of a fade in a box 18 by 14; a fade out is the same turned round.
fn fade_path(fade: Fade, out: bool) -> String {
    let point = |n: u32| {
        let along = f64::from(n) / 12.0;
        let x = 1.0 + 16.0 * if out { 1.0 - along } else { along };
        format!("{x:.1} {:.1}", 13.0 - 12.0 * fade.shape.bent(along, fade.curve))
    };
    format!("M{}", (0..=12).map(point).collect::<Vec<_>>().join("L"))
}

#[component]
fn Fades(fade_in: Fade, fade_out: Fade, id: ItemId, send: EventHandler<Edit>) -> Element {
    let look = theme::current::use_look();
    let chrome = &look.chrome;
    rsx! {
        for (end, fade, name) in [(FadeEnd::In, fade_in, "Fade in"), (FadeEnd::Out, fade_out, "Fade out")] {
            div { key: "{name}", style: "{row_style()}",
                strong { style: "margin-right:auto;", "{name}" }
                Number {
                    name: "{name} length", value: fade.seconds * 1000.0, home: 0.0, range: (0.0, 60_000.0), per_px: 2.0, step: 1.0, unit: " ms",
                    onset: move |ms: f64| {
                        let seconds = ms / 1000.0;
                        let (fade_in, fade_out) = if end == FadeEnd::In { (seconds, fade_out.seconds) } else { (fade_in.seconds, seconds) };
                        send.call(Edit::Items(vec![ItemAction::SetFades { id, fade_in, fade_out }]));
                    },
                }
                Number {
                    name: "{name} curve", value: fade.curve * 100.0, home: 0.0, range: (-100.0, 100.0), per_px: 1.0, step: 1.0, unit: " %", signed: true,
                    onset: move |curve: f64| send.call(Edit::Items(vec![ItemAction::SetFadeShape { id, end, shape: fade.shape, curve: curve / 100.0 }])),
                }
            }
            div { style: "display:flex; gap:2px;",
                for (shape, word, ground) in SHAPES.map(|(shape, word)| (shape, word, if shape == fade.shape { chrome.accent.css() } else { chrome.surface_deep.css() })) {
                    div {
                        key: "{word}",
                        "data-press": "{name}: {word}",
                        "data-on": "{shape == fade.shape}",
                        role: "button",
                        "aria-label": "{name}: {word}",
                        title: "{word}",
                        style: "flex:1 1 0; height:26px; display:flex; align-items:center; justify-content:center; border-radius:5px; cursor:pointer; background:{ground};",
                        onclick: move |event: MouseEvent| {
                            event.stop_propagation();
                            send.call(Edit::Items(vec![ItemAction::SetFadeShape { id, end, shape, curve: fade.curve }]));
                        },
                        svg { width: "18", height: "14", view_box: "0 0 18 14", style: "width:18px; height:14px;",
                            path { d: fade_path(Fade { shape, curve: fade.curve, ..fade }, end == FadeEnd::Out), fill: "none", stroke: "{chrome.text_bright.css()}", stroke_width: "1.5" }
                        }
                    }
                }
            }
        }
    }
}

/// How the item plays its recording.
#[component]
fn Playback(item: Item, send: EventHandler<Edit>) -> Element {
    use timebase::Timebase;
    let id = item.id;
    let one = move |action: ItemAction| send.call(Edit::Items(vec![action]));
    rsx! {
        div { style: "{row_style()}",
            strong { style: "margin-right:auto;", "Playback" }
            Number { name: "Item rate", value: item.rate * 100.0, home: 100.0, range: (10.0, 1000.0), per_px: 0.5, step: 0.1, unit: " %", onset: move |rate: f64| one(ItemAction::SetRate { id, rate: rate / 100.0 }) }
            Number { name: "Item pitch", value: item.pitch, home: 0.0, range: (-item::MAX_PITCH, item::MAX_PITCH), per_px: 0.1, step: 0.01, unit: " st", signed: true, onset: move |semitones| one(ItemAction::SetPitch { id, semitones }) }
        }
        div { style: "{row_style()}",
            Press { name: "Reverse", word: "Reverse", on: item.reversed, onpress: move |()| one(ItemAction::SetReverse { id, reversed: !item.reversed }) }
            Press { name: "Loop the recording", word: "Loop", on: item.loop_source, onpress: move |()| one(ItemAction::SetLoopSource { id, looped: !item.loop_source }) }
            Press { name: "Mute item", word: "Mute", on: item.muted, onpress: move |()| one(ItemAction::SetItemMute { id, muted: !item.muted }) }
            Press { name: "Lock item", word: "Lock", on: item.locked, onpress: move |()| one(ItemAction::SetItemLock { id, locked: !item.locked }) }
        }
        div { style: "{row_style()}",
            span { style: "margin-right:auto;", "When the tempo changes" }
            for (word, timebase) in [("Project", None), ("Stay", Some(Timebase::Time)), ("Move", Some(Timebase::BeatsPosition)), ("Stretch along", Some(Timebase::Beats))] {
                Press { key: "{word}", name: "Tempo: {word}", word, on: item.timebase == timebase, onpress: move |()| one(ItemAction::SetItemTimebase { id, timebase }) }
            }
        }
    }
}

/// What it plays, and which part of it.
#[component]
fn Source(item: Item, reads: ReadSignal<Reads>) -> Element {
    let look = theme::current::use_look();
    let source = AudioItem::from_data(&item.data).map(|audio| audio.source.0).unwrap_or_default();
    let file = source.rsplit(['/', '\\']).next().unwrap_or(&source).to_owned();
    let warp = audio_item::warp::Warp::of(&item);
    let (a, b) = (warp.at(0.0), warp.at(item.length));
    let (from, to) = (a.min(b), a.max(b));
    let levels = levels_of(&reads.read(), item.id);
    let of = levels.map_or_else(String::new, |levels| {
        let channels = match levels.channels {
            1 => "mono".to_owned(),
            2 => "stereo".to_owned(),
            n => format!("{n} channels"),
        };
        format!(" of {:.2} s · {channels} · {} kHz", levels.seconds, f64::from(levels.rate) / 1000.0)
    });
    rsx! {
        div { "data-item-source": "{file}", style: "display:flex; flex-direction:column; gap:2px;",
            div { style: "display:flex; gap:8px;",
                strong { "Source" }
                span { title: "{source}", style: "min-width:0; overflow:hidden; text-overflow:ellipsis; white-space:nowrap;", "{file}" }
            }
            span { style: "color:{look.chrome.text_dim.css()};", "Plays {from:.2} to {to:.2} s{of}" }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use track::{Track, TrackId};

    fn song() -> ProjectState {
        let id = ItemId(1);
        let item = AudioItem::new("tone.wav").item(id, TrackId(1), 2., 4.);
        let mut project = ProjectState::from_parts([Track::new(TrackId(1), "Tone")], [item]);
        for at in [0., 2.5] {
            let action = add(&project, Target::ItemVolume(id), at);
            project = project.apply_all(&[action.into()]).unwrap();
        }
        project
    }

    fn panel() -> Element {
        let mut project = use_signal(song);
        let playhead = use_signal(|| 3.25_f32);
        let mut reads = use_signal(Reads::default);
        rsx! {
            style { "body {{ margin:0; background:#17191d; font-family:sans-serif; }}" }
            div { style:"position:absolute; inset:0;",
                Properties { project, id: ItemId(1), playhead, reads, onpropose: |_| {}, send: move |edit| {
                    let actions:Vec<project::ProjectAction> = match edit {
                        Edit::Items(items) => items.into_iter().map(Into::into).collect(),
                        Edit::Envelope(action) => vec![action.into()],
                        Edit::Levels(item) => {
                            let said = Levels { true_peak_db: Some(-6.0), lufs: Some(-20.0), rate: 48_000, channels: 2, seconds: 12.0 };
                            return reads.write().levels = Some((item, Some(said)));
                        }
                        Edit::SetGain { item, db } => {
                            let set = AudioItemAction::SetItemGain { id: item, gain: 10f64.powf(db / 20.0) };
                            vec![set.to_item_action(&project.peek().items).unwrap().into()]
                        }
                        _ => panic!("an item edit"),
                    };
                    let after = project.peek().apply_all(&actions).unwrap();
                    project.set(after);
                } }
            }
        }
    }

    #[test]
    fn two_points_share_one_item_envelope() {
        let project = song();
        let [lane] = project.automation.envelopes() else {
            panic!("one lane")
        };
        assert_eq!(lane.points, [Point::new(0., 1.), Point::new(2.5, 1.)]);
        let mut window = headless_window::Headless::new(VirtualDom::new(panel), (360, 640), 0.);
        window.settle(1.);
        for (n, name) in ["Invert polarity", "Right", "Attacks", "Add point at playhead"]
            .into_iter()
            .enumerate()
        {
            let name = name.replace(' ', "\u{a0}");
            let at = window.middle(&format!(r#"[data-press="{name}"]"#)).unwrap();
            let now = 10. * (n + 1) as f64;
            window.down(at, now);
            window.up(at, now + 1.);
            window.settle(now + 2.);
        }
        for name in ["Invert polarity", "Right", "Attacks"] {
            let name = name.replace(' ', "\u{a0}");
            assert!(window.find(&format!(r#"[data-press="{name}"][data-on=true]"#)).is_some());
        }
        if let Some(dir) = std::env::var_os("STUDIO_SHOTS") {
            headless_window::write_png(&std::path::PathBuf::from(dir).join("867.png"), &window.pixels()).unwrap();
        }
    }

    /// A gain is chosen and checked before anything changes; over the limit
    /// the most that's under it is what's offered.
    #[test]
    fn a_gain_over_the_true_peak_limit_is_offered_as_the_most_there_is() {
        let mut window = headless_window::Headless::new(VirtualDom::new(panel), (360, 640), 0.);
        window.settle(1.);
        window.settle(2.);
        let words = |window: &headless_window::Headless| window.tree().snapshot();
        assert!(words(&window).contains("True peak -6.0 dBTP"), "measured: {}", words(&window));
        assert!(window.find("[data-press=Set\u{a0}the\u{a0}gain]").is_none(), "nothing's proposed");
        // Seven dB up: its peak would be at +1.
        let from = window
            .middle("[data-number=Item\u{a0}gain]")
            .or_else(|| window.middle(r#"[data-number="Item gain"]"#))
            .expect("the gain");
        let to = (from.0 + 70.0, from.1);
        window.down(from, 10.);
        window.move_to(to, true, 11.);
        window.up(to, 12.);
        window.settle(13.);
        assert!(window.find("[data-item-peak=true]").is_some(), "over: {}", words(&window));
        assert!(words(&window).contains("the most under -1 dBTP"));
        if let Some(dir) = std::env::var_os("STUDIO_SHOTS") {
            headless_window::write_png(&std::path::PathBuf::from(dir).join("864-gain.png"), &window.pixels()).unwrap();
        }
        let set = window.middle("[data-press=Set\u{a0}the\u{a0}gain]").expect("offered");
        window.down(set, 20.);
        window.up(set, 21.);
        window.settle(22.);
        window.settle(23.);
        assert!(window.find("[data-item-peak=false]").is_some());
        assert!(words(&window).contains("True peak -1.0 dBTP"), "{}", words(&window));
    }
}
