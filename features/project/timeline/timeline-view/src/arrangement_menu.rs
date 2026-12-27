//! Track panel and ruler menus. Only the committed choice edits the song.
use crate::prelude::*;
use key_bindings::Command;
use marker::MarkerAction as M;
use project::ProjectState;
use timeline_view_model::{Edit, tools::Target, track_edits};

#[derive(Clone, Copy, PartialEq)]
pub struct Menu {
    pub target: Target,
    pub at: tool::Point,
    pub rename: bool,
}

pub fn show(
    mut open: Signal<Option<Menu>>,
    song: &ProjectState,
    presence: &timeline::Presence,
    origin: (f32, f32),
    size: (f32, f32),
    run: impl Fn(Option<Edit>) + Copy + 'static,
) -> Element {
    let Some(menu) = open() else { return rsx! {} };
    let selection = &presence.tracks;
    let target = menu.target;
    let manager = matches!(target, Target::Automation(_));
    let width = if manager { 324. } else { 184. };
    let left = (origin.0 + menu.at.x as f32).clamp(0., (size.0 - width - 10.).max(0.));
    let top = (origin.1 + menu.at.y as f32).clamp(
        0.,
        (size.1
            - if manager || matches!(target, Target::Point(..)) {
                390.
            } else {
                174.
            })
        .max(0.),
    );
    let mut finish = move |edit| {
        open.set(None);
        run(Some(edit))
    };
    let button = "background:transparent;border:0;color:inherit;text-align:left;padding:6px 10px;cursor:pointer;";
    let contents = match target {
        Target::Point(id, point) => {
            use automation::{AutomationAction as A, PointSet};
            use curve::Shape;
            let Some(env) = song.automation.get(id) else { return rsx! {} };
            let Some(old) = env.index_of(point).and_then(|i| env.points.get(i)).copied() else {
                return rsx! {};
            };
            let set = presence
                .envelope_points
                .as_ref()
                .filter(|set| set.envelope == id && set.ids.contains(&point))
                .cloned()
                .unwrap_or(PointSet {
                    envelope: id,
                    ids: vec![point],
                });
            let position = timeline_view_model::envelope::position(song, env, &old);
            let gain = automation::edits::is_gain(&env.target);
            let unit = if gain { "dB" } else { "%" };
            let value = if gain {
                automation::edits::to_space(&env.target, old.value)
            } else {
                old.value * 100.
            };
            let address = env.target.clone();
            if menu.rename {
                rsx! {
                    span {"{position} · Value ({unit})"}
                    Name {initial:format!("{value:.5}"),onfinish:move |typed:Option<String>|{
                        let Some(text)=typed else {open.set(None);return};
                        if let Ok(number)=text.trim().parse::<f64>() && number.is_finite(){
                            let value=if gain {automation::edits::from_space(&address,number)} else {number/100.};
                            let (min,max)=automation::range(&address);
                            if (min..=max).contains(&value) {
                                finish(Edit::Project(A::MovePoint{id,point,to:curve::Point{value,..old}}.into()));
                            }
                        }
                    }}
                }
            } else {
                rsx! {
                    span {style:"padding:4px 10px;color:#adc8d6;","{position}"}
                    button {style:button,onclick:move |_|open.set(Some(Menu{rename:true,..menu})),"Value…  {value:.2} {unit}"}
                    for (label,shape,tension) in [("Linear",Shape::Linear,None),("Hold",Shape::Square,None),("S curve",Shape::SlowStartEnd,None),("Fast start",Shape::FastStart,None),("Fast end",Shape::FastEnd,None),("Bézier −50%",Shape::Bezier,Some(-0.5)),("Bézier +50%",Shape::Bezier,Some(0.5))] {
                        button {style:button,onclick:{let set=set.clone();move |_|finish(Edit::Project(A::SetShapes{set:set.clone(),shape,tension}.into()))},"{label}"}
                    }
                    for (label,factor) in [("Scale × 0.8",0.8),("Scale × 1.25",1.25)] {
                        button {style:button,onclick:{let set=set.clone();move |_|finish(Edit::Project(A::ScalePoints{set:set.clone(),factor,pivot:automation::Pivot::Centre}.into()))},"{label}"}
                    }
                    button {style:button,onclick:move |_|finish(Edit::Together(set.ids.iter().map(|&point|A::DeletePoint{id,point}.into()).collect())),"Delete points"}
                }
            }
        }
        Target::Automation(strip) => {
            use automation::{AutomationAction as A, Target as Control};
            use timeline_view_model::envelope;
            let (name, volume, pan) = match strip {
                mixer::StripId::Track(id) => (
                    song.tracks.get(id).map(|t| t.name.clone()).unwrap_or_default(),
                    Control::Volume(id),
                    Control::Pan(id),
                ),
                mixer::StripId::Master(_) => ("MASTER".into(), Control::MasterVolume, Control::MasterPan),
            };
            let owner = match strip {
                mixer::StripId::Track(id) => automation::ModeOwner::Track(id),
                _ => automation::ModeOwner::Master,
            };
            let current = song.automation.mode_of(owner);
            let apply = move |action: A| {
                if matches!(action, A::ShowEnvelope { visible: true, .. } | A::Automate { .. }) {
                    run(Some(Edit::Timeline(timeline::TimelineAction::ShowAllAutomation { on: true })));
                }
                run(Some(Edit::Project(action.into())));
            };
            let rows = song
                .automation
                .envelopes()
                .iter()
                .filter(|env| envelope::lane_track(song, env) == Some(strip))
                .map(|env| {
                    (
                        timeline_view_model::envelope_name(song, &env.target),
                        env.id,
                        env.visible,
                        env.armed,
                        env.bypassed,
                    )
                })
                .collect::<Vec<_>>();
            let controls = [("Volume", volume), ("Pan", pan)]
                .into_iter()
                .filter_map(|(label, target)| Some((label, envelope::reveal(song, target.into())?)))
                .collect::<Vec<_>>();
            rsx! {
                div {style:"padding:7px 9px;color:#adc8d6;","Automation · {name}"}
                div {style:"display:flex;",
                    for (label,action) in controls {
                        button {style:button,onclick:move |_|apply(action.clone()),"+ {label}"}
                    }
                    if strip!=mixer::StripId::MASTER {
                        button {style:button,onclick:move |_|open.set(Some(Menu{target:Target::Automation(mixer::StripId::MASTER),..menu})),"MASTER"}
                    }
                }
                div {style:"display:flex;",
                    for mode in [automation::Mode::TrimRead,automation::Mode::Read,automation::Mode::Touch,automation::Mode::Latch,automation::Mode::Write] {
                        button {style:format!("{button}padding:6px;color:{}",if mode==current {"#78d6ef"}else{"#adb1b6"}),onclick:move |_|apply(A::SetTrackMode{owner,mode}),"{mode:?}"}
                    }
                }
                for (label,id,visible,armed,bypassed) in rows {
                    div {style:"display:flex;align-items:center;border-top:1px solid #42454a;",
                        span {style:"padding-left:8px;flex:1;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;",title:label.clone(),"{label}"}
                        for (text,on,action) in [
                            ("Show",visible,A::ShowEnvelope{id,visible:!visible}),
                            ("Arm",armed,A::SetEnvelopeArmed{id,armed:!armed}),
                            ("Bypass",bypassed,A::SetEnvelopeBypassed{id,bypassed:!bypassed}),
                            ("×",false,A::RemoveEnvelope{id})] {
                            button {style:format!("{button}padding:6px;color:{}",if on {"#78d6ef"} else {"#adb1b6"}),title:if text=="×" {"Remove envelope"} else {text},onclick:move |_|apply(action.clone()),"{text}"}
                        }
                    }
                }
                button {style:button,onclick:move |_|finish(Edit::Timeline(timeline::TimelineAction::ShowLastTouched)),"Show last touched    Ctrl+Alt+L"}
            }
        }
        Target::Track(id) => {
            let path = try_consume_context::<crate::PrintPath>();
            let prints = project::prints::returns(song, id);
            let back = prints.iter().any(|i| project::prints::owners(i).contains(&id.0));
            let printable = back || prints.iter().any(|i| !i.muted);
            let selected = if selection.contains(&id) { selection.to_vec() } else { vec![id] };
            let folder = song.tracks.all().iter().any(|t| t.parent.is_some_and(|p| selected.contains(&p)));
            let song = song.clone();
            let choose = move |command| finish(Edit::Together(track_edits::plan(&song, &selected, command)));
            rsx! {
                button {style:button,onclick:move |_|open.set(Some(Menu{target:Target::Automation(id.into()),..menu})),"Automation…"}
                if let Some(path)=path && printable{
                    button{style:button,onclick:move |_|{open.set(None);path.0.call(id)},if back{"Back to print…"}else{"Mix live from here…"}}
                }
                for (label,command) in [("Duplicate tracks",Command::DuplicateTracks),("Wrap in folder",Command::WrapTracks),("Dissolve folder",Command::DissolveFolders)] {
                    if folder || command!=Command::DissolveFolders {
                        button {"data-track-command":command.name(),style:button,onclick:{let mut choose=choose.clone();move |_|choose(command)},"{label}"}
                    }
                }
            }
        }
        Target::Marker(id) | Target::Region(id) => {
            let region = matches!(target, Target::Region(_));
            let name = if region {
                song.marks.region(id).map(|r| &r.name)
            } else {
                song.marks.marker(id).map(|m| &m.name)
            };
            let Some(name) = name else { return rsx! {} };
            let mut change = move |action: M| finish(Edit::Project(action.into()));
            let colour = move |color| {
                if region {
                    M::SetRegionColor { id, color }
                } else {
                    M::SetMarkerColor { id, color }
                }
            };
            if menu.rename {
                rsx! {Name {initial:name.clone(),onfinish:move |typed:Option<String>|{
                    if let Some(name)=typed{
                        change(if region{M::RenameRegion{id,name}}else{M::RenameMarker{id,name}})
                    }else{open.set(None)}
                }}}
            } else {
                rsx! {
                    button {style:button,onclick:move |_|open.set(Some(Menu{rename:true,..menu})),"Rename…"}
                    div {style:"display:flex;gap:5px;padding:5px 9px;",
                        for rgb in [0xd66666,0xe1a753,0x76bf85,0x559bea,0x9875dc,0xcd77aa] {
                            button {"data-mark-colour":format!("{rgb:06x}"),style:format!("width:21px;height:21px;border:0;background:#{rgb:06x};"), title:format!("Colour #{rgb:06x}"),onclick:move |_|change(colour(Some(rgb)))}
                        }
                    }
                    button {style:button,onclick:move |_|change(colour(None)),"Default colour"}
                    button {"data-mark-delete":"yes",style:button,onclick:move |_|change(if region{M::RemoveRegion{id}}else{M::RemoveMarker{id}}),"Delete"}
                }
            }
        }
    };
    rsx! {
        div {style:"position:absolute;left:0;top:0;width:100%;height:100%;z-index:200;",
            onmousedown:move |_|open.set(None),
            onkeydown:move |e|{e.stop_propagation();if e.key().to_string()=="Escape"{open.set(None)}},
            div {style:"position:absolute;left:{left}px;top:{top}px;width:{width}px;max-height:380px;overflow-y:auto;display:flex;flex-direction:column;padding:3px;background:#25282d;color:#ebedf0;border:1px solid #474c54;font-size:13px;",
                onmousedown:move |e|e.stop_propagation(),
                {contents}
            }
        }
    }
}

#[component]
fn Name(initial: String, onfinish: EventHandler<Option<String>>) -> Element {
    let mut name = use_signal(|| initial);
    rsx! {
        input {"data-mark-name":"yes",autofocus:true, value:name(),oninput:move |e|name.set(e.value()),
            onkeydown:move |e|{e.stop_propagation();match e.key().to_string().as_str(){
                "Enter"=>onfinish.call(Some(name())),
                "Escape"=>onfinish.call(None),
                _=>{}
            }}
        }
        button {onclick:move |_|onfinish.call(Some(name())),"Apply"}
    }
}
