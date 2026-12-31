//! The selected item's channels, polarity and points relative to its start.
use audio_item::{AudioItem, AudioItemAction, ChannelMode, StretchMode, inverted, stretch_mode};
use automation::{AutomationAction, Envelope, EnvelopeId, Target};
use curve::Point;
use dioxus::prelude::*;
use item::{ItemAction, ItemId};
use project::ProjectState;

use crate::{Edit, Number, Press};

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
pub(super) fn Properties(project: ReadSignal<ProjectState>, id: ItemId, playhead: ReadSignal<f32>, send: EventHandler<Edit>) -> Element {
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
        rsx! {
            style { "body {{ margin:0; background:#17191d; font-family:sans-serif; }}" }
            div { style:"position:absolute; inset:0;",
                Properties { project, id: ItemId(1), playhead, send: move |edit| {
                    let actions:Vec<project::ProjectAction> = match edit {
                        Edit::Items(items) => items.into_iter().map(Into::into).collect(),
                        Edit::Envelope(action) => vec![action.into()],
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
        let mut window = headless_window::Headless::new(VirtualDom::new(panel), (360, 420), 0.);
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
}
