//! Track panel and ruler menus. Only the committed choice edits the song.
use crate::prelude::*;
use key_bindings::Command;
use marker::MarkerAction as M;
use project::ProjectState;
use timeline_view_model::fingers::offers::{self, Offer};
use timeline_view_model::{Edit, editing_ui, tools::Target, track_edits};

#[derive(Clone, Copy, PartialEq)]
pub struct Menu {
    pub target: Target,
    pub at: tool::Point,
    pub rename: bool,
    /// A finger opened it: its rows are tall enough for one.
    pub finger: bool,
}

/// A choice in the menu, as a row of the kit's own menu.
pub(crate) const BUTTON: &str = "flex-shrink:0;border:0;border-radius:5px;text-align:left;padding:4px 10px;font:inherit;cursor:default;";
/// The same as a finger's target.
const FINGER_BUTTON: &str =
    "flex-shrink:0;border:0;border-radius:8px;text-align:left;height:44px;padding:0 14px;font:inherit;font-size:16px;cursor:default;";
/// The one chosen of a row of buttons.
const LIT_ROW: &str = "background:#2f6fea;color:#ffffff;";
/// How much a best comp goes by one thing.
const LISTENS: [(&str, f64); 3] = [("Off", 0.0), ("Some", 0.5), ("Full", 1.0)];
/// Lit under the pointer, as the kit's menu is.
const LIT: &str = ".fts-track-menu-item { background: transparent; color: inherit; }
.fts-track-menu-item:hover { background: #2f6fea; color: #ffffff; }
.fts-track-menu-off { background: transparent; color: inherit; }
.fts-menu-by-finger button { box-sizing: border-box; min-height: 44px; }";

/// The menu `open`, at its point from `origin` in a layer of `size`: the
/// `whole` window, or the arrangement's box where the window doesn't say how
/// big it is.
pub fn show(
    mut open: Signal<Option<Menu>>,
    curve: Signal<CurveMenu>,
    rows_for: crate::tcp::RowsFor,
    (song, timeline): (&ProjectState, &timeline::Timeline),
    crossed: impl Fn(f64, f64) -> Vec<(automation::EnvelopeId, f32, f32)>,
    (origin, size, whole): ((f32, f32), (f32, f32), bool),
    run: impl Fn(Option<Edit>) + Copy + 'static,
) -> Element {
    let Some(menu) = open() else { return rsx! {} };
    let presence = &timeline.presence;
    let selection = &presence.tracks;
    let target = menu.target;
    let offered = match target {
        Target::Items => offers::for_items(song, timeline),
        Target::Place(at) => offers::for_place(song, timeline, at),
        _ => Vec::new(),
    };
    if offered.is_empty() && matches!(target, Target::Place(_)) {
        return rsx! {};
    }
    let manager = matches!(target, Target::Automation(_) | Target::Curve(..) | Target::Sends(_));
    let clips = crate::clip_menu::of(target, song, presence);
    let height = if matches!(target, Target::Curve(..) | Target::RowChoices(_) | Target::RowDetails(_))
        || menu.finger
            && matches!(
                target,
                Target::Track(_) | Target::Promote(_) | Target::BestComp(..) | Target::Takes(..) | Target::Slice { .. }
            ) {
        550.
    } else {
        380.
    };
    let mut slides = Vec::new();
    if let Some([id]) = clips.as_ref().map(|menu| menu.coloured.as_slice()) {
        let step = timeline_view_model::snapping::step(timeline.view.grid, timeline_view_model::ruler(song), timeline.view.zoom);
        for (label, by) in [("Slide left one grid step", -step), ("Slide right one grid step", step)] {
            if let Some(edit) = timeline_view_model::clip_menu::slide(song, *id, by) {
                slides.push((label, edit));
            }
        }
    }
    let width = match target {
        Target::RowChoices(_) | Target::RowDetails(_) => 290f32.min((size.0 - 12.).max(0.)),
        Target::ItemProperties(_) => 288f32.min((size.0 - 12.).max(0.)),
        Target::RegionContents(..) => 280f32.min((size.0 - 12.).max(0.)),
        Target::Tempo(_) => 236.,
        Target::Automation(_) => 410.,
        Target::Track(_) | Target::Promote(_) | Target::BestComp(..) | Target::Takes(..) | Target::RemoveTracks(_) if !menu.finger => 220.,
        Target::Slice { .. } if !menu.finger => 210.,
        _ if manager => 324.,
        _ if clips.is_some() || menu.finger => 264.,
        // Room for "Automate (track to Touch)" on one line.
        Target::Control(..) => 214.,
        _ => 184.,
    };
    let last = (size.0 - width - 10.).max(0.);
    let mut left = (origin.0 + menu.at.x as f32).clamp(0., last);
    if let Target::Slice { range, .. } = target {
        let after = origin.0 + (range.end * timeline.view.zoom) as f32 + 12.;
        let before = origin.0 + (range.start * timeline.view.zoom) as f32 - width - 12.;
        if (0. ..=last).contains(&after) {
            left = after;
        } else if (0. ..=last).contains(&before) {
            left = before;
        }
    }
    let needs = if !offered.is_empty() {
        offered.len() as f32 * if menu.finger { 44. } else { 27. } + 22.
    } else if menu.finger
        || manager
        || matches!(target, Target::RowChoices(_) | Target::RowDetails(_))
        || matches!(target, Target::Point(..))
    {
        height + 10.
    } else if matches!(target, Target::Region(_) | Target::Marker(_)) {
        310.
    } else if matches!(target, Target::Tempo(_) | Target::ItemProperties(_) | Target::RegionContents(..)) {
        240.
    } else if matches!(target, Target::Slice { .. }) {
        236.
    } else if let Some(clips) = &clips {
        crate::clip_menu::height(clips) + 26.0 * slides.len() as f32
    } else {
        174.
    };
    let (edge, away, height) = opens(origin.1 + menu.at.y as f32, size.1, needs, height);
    let mut finish = move |edit| {
        open.set(None);
        run(Some(edit))
    };
    let button = if menu.finger { FINGER_BUTTON } else { BUTTON };
    let swatch = if menu.finger { 35 } else { 21 };
    let recorded = try_consume_context::<crate::RecordedTempo>();
    let mut highlights = Vec::new();
    let mut grips = Vec::new();
    let mut shaping = None;
    let contents = match target {
        Target::Tempo(id) => {
            use timeline_view_model::song_lanes::{self, tempo_band};
            let index = id.and_then(|id| song.tempo.point_index(id));
            if id.is_some() && index.is_none() {
                return rsx! {};
            }
            let rows = id.map(|id| tempo_band::choices(&song.tempo, id)).unwrap_or_default();
            rsx! {
                TapTempo { on_apply:move |bpm| finish(song_lanes::set_tempo(index,bpm)) }
                if let Some(crate::RecordedTempo(listen))=recorded {
                    button {"data-tempo-from-recording":"",class:"fts-track-menu-item",style:button,onclick:move |_|{open.set(None);listen.call(());},"Tempo from the recording…"}
                }
                if id.is_some(){
                    div {style:"padding:4px 10px;color:#aeb5c0;","Drag to move or change BPM"}
                    if rows.len()>1 {div {style:"padding:4px 10px;color:#aeb5c0;","Alt-drag to bend the ramp"}}
                }
                for (label,edit) in rows {
                    button {"data-tempo-choice":"{label}",class:"fts-track-menu-item",style:button,onclick:move |_|finish(edit.clone()),"{label}"}
                }
            }
        }

        Target::ItemProperties(pressed) => {
            let ids = pressed
                .filter(|id| !presence.items.contains(id))
                .map(|id| vec![id])
                .unwrap_or_else(|| presence.items.clone());
            let Some(values) = timeline_view_model::clip_menu::Properties::read(song, &ids) else {
                return rsx! {};
            };
            rsx! {crate::clip_menu::Inspector{values,done:move |edit:Option<Edit>|{open.set(None);run(edit)}}}
        }
        Target::Clip(..) | Target::Lane(..) => {
            let Some(clips) = clips else { return rsx! {} };
            let properties = if let Target::Clip(id, _) = target
                && !clips.coloured.is_empty()
            {
                rsx! {button {"data-clip-properties":"open",class:"fts-track-menu-item",style:button,onclick:move |_|open.set(Some(Menu{target:Target::ItemProperties(Some(id)),..menu})),"Item properties…"}}
            } else {
                rsx! {}
            };
            let rows = crate::clip_menu::show(clips, slides, open, run);
            rsx! {{properties}{rows}}
        }
        Target::Slice {
            range,
            top,
            bottom,
            destination,
        } => {
            let rows = crossed(top, bottom);
            let count = rows.len();
            let cursor = destination.unwrap_or(presence.edit_cursor);
            let to = if destination.is_some() { "here" } else { "edit cursor" };
            let x = origin.0 + (range.start * timeline.view.zoom) as f32;
            let width = ((range.end - range.start) * timeline.view.zoom) as f32;
            let mut ids = Vec::new();
            for (id, y, h) in rows {
                ids.push(id);
                for (left, edge) in [(true, x), (false, x + width)] {
                    for (tilt, center) in [(true, origin.1 + y + 5.), (false, origin.1 + y + h * 0.55)] {
                        let (label, cursor, color) = if tilt {
                            ("Tilt", "ns-resize", "#ffc46d")
                        } else {
                            ("Stretch", "ew-resize", "#91baff")
                        };
                        let name = format!("{}-{}", label.to_lowercase(), if left { "start" } else { "end" });
                        let style = format!(
                            "position:absolute;left:{}px;top:{}px;height:14px;width:14px;padding:0;border-radius:4px;background:{color};border:2px solid #142136;cursor:{cursor};",
                            edge - 7.,
                            center - 7.
                        );
                        grips.push((name, style, label, tilt, left, h));
                    }
                }
                highlights.push(format!("position:absolute;cursor:move;left:{x}px;top:{}px;width:{width}px;height:{h}px;background:rgba(70,140,255,0.17);border:1px solid #649dff;",origin.1+y));
            }
            let mut timeline = timeline.clone();
            timeline.presence.edit_cursor = cursor;
            let input = std::rc::Rc::new((song.clone(), timeline, ids));
            shaping = Some((input.clone(), range));
            let area = input.clone();
            rsx! {
                div {style:"padding:6px 10px;color:#a4caff;", "{count} lanes · to {to}"}
                if (cursor-range.start).abs()<1e-10 {
                    div {style:"padding:6px 10px;", "Place the cursor at a different destination first"}
                }else{
                    for (label, copy, clips) in [("Copy automation",true,false),("Move automation",false,false),("Copy with clips",true,true),("Move with clips",false,true)] {
                        {
                            let input=input.clone();
                            rsx!{button {class:"fts-track-menu-item",style:button,"data-slice":label,onclick:move |_|{
                                if let Some(edit)=timeline_view_model::drag::lane_slice(&input.0,&input.1,range,&input.2,copy,clips){finish(edit)}
                            },"{label}"}}
                        }
                    }
                }
                button{class:"fts-track-menu-item",style:button,"data-slice":"capture",onclick:move |_|{
                    if let Some(edit)=items::capture_area(&area.0,&area.2,range){finish(edit)}
                },"Make automation items"}
                if menu.finger{
                    for (label,shape) in [
                        ("Stretch ½",timeline_view_model::stretch::ShapeArea::Stretch{left:false,seconds:(range.start-range.end)/2.}),
                        ("Stretch 2×",timeline_view_model::stretch::ShapeArea::Stretch{left:false,seconds:range.end-range.start}),
                        ("Tilt end up",timeline_view_model::stretch::ShapeArea::Tilt{left:false,by:0.05}),
                        ("Tilt end down",timeline_view_model::stretch::ShapeArea::Tilt{left:false,by:-0.05}),
                    ]{
                        {let area=input.clone();rsx!{button{class:"fts-track-menu-item",style:button,onclick:move |_|{
                            if let Some(edit)=timeline_view_model::stretch::shape_area(&area.0,&area.2,range,shape){finish(edit)}
                        },"{label}"}}}
                    }
                }
                button{class:"fts-track-menu-item",style:button,"data-slice":"clear",onclick:move |_|{
                    if let Some(edit)=timeline_view_model::stretch::shape_area(&input.0,&input.2,range,timeline_view_model::stretch::ShapeArea::Clear){finish(edit)}
                },"Clear inside edges"}
            }
        }
        Target::Curve(envelope, seconds) => {
            let (buttons, sections) = curve.read().buttons(song, presence, envelope, seconds);
            let pool = timeline_view_model::automation_items::at(song, envelope, seconds).map(|i| i.pool.0);
            let empty = buttons.is_empty();
            rsx! {
                if let Some(range)=presence.time_selection && (seconds-range.start).abs()>1e-10 && crossed(0.,f64::MAX).len()>1{
                    button{class:"fts-track-menu-item",style:button,onclick:move |_|open.set(Some(Menu{target:Target::Slice{range,top:0.,bottom:f64::MAX,destination:Some(seconds)},..menu})), "Time selection on all shown lanes…"}
                }
                if empty {div {style:"padding:6px;", "Ctrl+Alt-drag to select points between two times"}}

                div {style:"display:grid;grid-template-columns:1fr 1fr;",
                    for (index,choice) in buttons.into_iter().enumerate() {
                        {
                            let heading=sections.iter().find(|(start,_)|*start==index).map(|(_,name)| match (*name,pool){
                                ("Pool", Some(id))=>format!("Pool {id}"),
                                _=>name.to_string(),
                            });
                            let mut state=curve;
                            let selected=curve.read().index==index;
                            let style=format!("{button}padding:3px 7px;background:{};color:{};",if selected{"#31343a"}else{"transparent"},if choice.1==Choice::Rate(curve.read().rate){"#5b9bff"}else{"#e5e7eb"});
                            let reset=choice.1.clone();
                            rsx! {
                                if let Some(heading)=heading {
                                    div {style:"grid-column:1 / -1;padding:5px 7px 2px;color:#969eab;font-size:12px;", "{heading}"}
                                }
                                button {style, "data-curve-choice":"{choice.0}",
                                    onclick:move |_|{
                                        if let Some(edit)=state.write().choose(index,&choice.1,false){finish(edit)}
                                    },
                                    ondoubleclick:move |e|{
                                        if !e.modifiers().alt() && let Choice::Level(item,base)=reset {
                                            finish(level(item,base,if base{0.}else{1.}));
                                        }
                                    },
                                    "{choice.0}"
                                }
                            }
                        }
                    }
                }
            }
        }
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
                    span {style:"padding:4px 10px;color:#969eab;","{position}"}
                    button {class:"fts-track-menu-item",style:button,onclick:move |_|open.set(Some(Menu{rename:true,..menu})),"Value…  {value:.2} {unit}"}
                    for (label,shape,tension) in [("Linear",Shape::Linear,None),("Hold",Shape::Square,None),("S curve",Shape::SlowStartEnd,None),("Fast start",Shape::FastStart,None),("Fast end",Shape::FastEnd,None),("Bézier −50%",Shape::Bezier,Some(-0.5)),("Bézier +50%",Shape::Bezier,Some(0.5))] {
                        button {class:"fts-track-menu-item",style:button,onclick:{let set=set.clone();move |_|finish(Edit::Project(A::SetShapes{set:set.clone(),shape,tension}.into()))},"{label}"}
                    }
                    for (label,factor) in [("Scale × 0.8",0.8),("Scale × 1.25",1.25)] {
                        button {class:"fts-track-menu-item",style:button,onclick:{let set=set.clone();move |_|finish(Edit::Project(A::ScalePoints{set:set.clone(),factor,pivot:automation::Pivot::Centre}.into()))},"{label}"}
                    }
                    if set.ids.len()>1 {
                        for (label,direction) in [("Tilt end up",1.),("Tilt end down",-1.)] {
                            button {class:"fts-track-menu-item",style:button,onclick:{let set=set.clone();move |_|finish(Edit::Project(A::TiltPoints{set:set.clone(),left_by:0.,right_by:direction*if gain{0.5}else{0.01}}.into()))},"{label}"}
                        }
                        button {class:"fts-track-menu-item",style:button,onclick:move |_|finish(timeline_view_model::automation_items::action(timeline::ItemCurve::Capture{envelope:id,points:true})),"Make automation item"}
                    }
                    button {class:"fts-track-menu-item",style:button,onclick:move |_|finish(Edit::Together(set.ids.iter().map(|&point|A::DeletePoint{id,point}.into()).collect())),"Delete points"}
                }
            }
        }
        Target::Control(track, control) => {
            use mixer_view_model::{list::Row, passes};
            let rows = passes::control_rows(song, track.into(), control, None);
            rsx! {
                for row in rows {
                    match row {
                        Row::Pick{label,checked,edit}=>rsx!{
                            button {class:"fts-track-menu-item",style:button,onclick:move |_|{
                                if passes::reveal(&edit)==Some(true){run(Some(Edit::Timeline(timeline::TimelineAction::ShowAllAutomation{on:true})));}
                                finish(edit.clone().into())
                            },if checked {"✓ "}"{label}"}
                        },
                        Row::Heading(label)|Row::Dim(label)=>rsx!{span {style:"padding:5px 10px;color:#969eab;","{label}"}},
                        _=>rsx!{},
                    }
                }
                button {class:"fts-track-menu-item",style:button,onclick:move |_|open.set(Some(Menu{target:Target::Automation(track.into()),..menu})),"Track mode…"}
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
            use mixer_view_model::modes;
            let current = modes::mode_of(song, strip);
            let choices = modes::MODES.map(|mode| (mode, Edit::from(modes::set_mode(song, strip, selection, mode))));
            let apply = move |action: A| {
                if envelope::shows_a_lane(&action) {
                    if strip == mixer::StripId::MASTER {
                        run(Some(Edit::Timeline(timeline::TimelineAction::ShowMaster { on: true })));
                    }
                    run(Some(Edit::Timeline(timeline::TimelineAction::ShowAllAutomation { on: true })));
                }
                run(Some(Edit::Project(action.into())));
            };
            let last = try_consume_context::<crate::LastTouchedMenu>();
            let master = strip == mixer::StripId::MASTER;
            let preview = try_consume_context::<crate::PreviewMenu>();
            let effects = try_consume_context::<crate::StripParameters>();
            let parameters = if menu.rename {
                effects.map(|list| list.0.call(strip)).unwrap_or_default()
            } else {
                Vec::new()
            };
            let picks = if menu.rename && !master {
                last.map(|last| last.0.call(())).unwrap_or_default()
            } else {
                Vec::new()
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
                        env.placement == automation::Placement::OverMedia,
                        automation::edits::is_gain(&env.target).then_some(env.scaling),
                    )
                })
                .collect::<Vec<_>>();
            let controls = [
                ("Volume", volume.address()),
                (if master { "Balance" } else { "Pan" }, pan.address()),
                ("Mute", envelope::mute_address(strip)),
            ]
            .into_iter()
            .filter_map(|(label, target)| {
                let unwritten = song.unwritten(&target, None);
                Some((label, envelope::reveal(song, target, unwritten)?))
            })
            .collect::<Vec<_>>();
            rsx! {
                div {style:"padding:7px 9px;color:#969eab;","Automation · {name}"}
                div {style:"display:flex;padding:0 6px 6px;gap:2px;",
                    for (mode,edit) in choices {
                        button {
                            "data-automation-mode":modes::mode_name(mode),
                            "aria-pressed":"{mode==current}",
                            style:format!("border:0;border-radius:4px;padding:6px 7px;cursor:pointer;white-space:nowrap;color:{};background:{};",
                                if mode==current {"#0d0f12"} else {modes::mode_colour(mode)},
                                if mode==current {modes::mode_colour(mode)} else {"#26282d"}),
                            onclick:move |_|finish(edit.clone()),
                            {modes::mode_label(mode).unwrap_or("Trim")}
                        }
                    }
                }
                div {style:"display:flex;",
                    for (label,action) in controls {
                        button {class:"fts-track-menu-item",style:button,onclick:move |_|apply(action.clone()),"+ {label}"}
                    }
                    if effects.is_some(){
                        button {class:"fts-track-menu-item",style:button,onclick:move |_|open.set(Some(Menu{rename:!menu.rename,..menu})),"+ FX parameter…"}
                    }
                    if strip!=mixer::StripId::MASTER {
                        button {class:"fts-track-menu-item",style:button,onclick:move |_|open.set(Some(Menu{target:Target::Automation(mixer::StripId::MASTER),..menu})),"MASTER"}
                    }
                }
                if let Some(held)=preview{
                    for row in held.previews.call(strip){
                        if let mixer_view_model::list::Row::Pick{label,edit,..}=row{
                            button{class:"fts-track-menu-item",style:button,onclick:move |_|{held.punch.call(edit.clone());open.set(None);},"{label}"}
                        }
                    }
                }
                if menu.rename{
                    ParameterChoices { parameters, onpick:move |action|apply(action) }
                }
                for (label,id,visible,armed,bypassed,over,scale) in rows {
                    div {style:"display:flex;align-items:center;border-top:1px solid #2a2c31;",
                        span {style:"padding-left:8px;flex:1;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;",title:label.clone(),"{label}"}
                        if let Some(scaling) = scale {
                            button {style:format!("{button}background:transparent;padding:6px;color:#969eab;"),
                                "data-volume-scale":"{id.0}",title:"How volume points are joined. Click to switch.",
                                onclick:move |_|apply(A::SetEnvelopeScaling{id,scaling:match scaling {
                                    curve::Scaling::Amplitude=>curve::Scaling::Fader,
                                    curve::Scaling::Fader=>curve::Scaling::Amplitude,
                                }}),
                                if scaling == curve::Scaling::Amplitude { "Amplitude" } else { "Fader" }
                            }
                        }
                        for (text,on,action) in [
                            ("Over",over,A::SetEnvelopePlacement{id,placement:if over {automation::Placement::Lane}else{automation::Placement::OverMedia}}),
                            ("Show",visible,A::ShowEnvelope{id,visible:!visible}),
                            ("Arm",armed,A::SetEnvelopeArmed{id,armed:!armed}),
                            ("Bypass",bypassed,A::SetEnvelopeBypassed{id,bypassed:!bypassed}),
                            ("×",false,A::RemoveEnvelope{id})] {
                            button {style:format!("{button}background:transparent;padding:6px;color:{}",if on {"#5b9bff"} else {"#969eab"}),title:if text=="×" {"Remove envelope"} else if text=="Over" {"Show over media. Shift-drag a point to edit it."} else {text},onclick:move |_|apply(action.clone()),"{text}"}
                        }
                    }
                }
                button {class:"fts-track-menu-item",style:button,
                    oncontextmenu:move |e|{
                        e.prevent_default();
                        if let Some(last)=last {
                            let rows=last.0.call(());
                            if !rows.is_empty(){open.set(Some(Menu{rename:true,..menu}));}
                        }
                    },
                    onclick:move |_|finish(Edit::Timeline(timeline::TimelineAction::ShowLastTouched)),"Show last touched    Ctrl+Alt+L"}
                if menu.rename {
                    for row in picks {
                        match row {
                            mixer_view_model::list::Row::Pick{label,checked,edit}=>rsx!{
                                button {class:"fts-track-menu-item",style:button,onclick:move |_|{
                                    if mixer_view_model::passes::reveal(&edit)==Some(true){run(Some(Edit::Timeline(timeline::TimelineAction::ShowAllAutomation{on:true})));}
                                    finish(edit.clone().into())
                                },if checked {"✓ "}"{label}"}
                            },
                            mixer_view_model::list::Row::Dim(why)=>rsx!{span {style:"padding:5px 10px;color:#969eab;","{why}"}},
                            _=>rsx!{},
                        }
                    }
                }
            }
        }
        Target::Sends(id) => {
            use mixer_view_model::sends;
            let destinations = sends::targets(song, id);
            let existing = sends::out_of(song, id);
            let parent = mixer_view_model::strips(song, None)
                .into_iter()
                .find(|strip| strip.id == mixer::StripId::Track(id));
            let song = song.clone();
            rsx! {
                if let Some(strip)=parent && let Some(action)=mixer_view_model::gesture::toggle_parent_send(&strip) {
                    button { class:"fts-track-menu-item",style:button, onclick:move |_|finish(action.clone().into()), if strip.parent_send {"✓ "} "Parent send" }
                }
                for row in existing {
                    div { style:"display:flex;align-items:center;padding-left:10px;gap:4px;",
                        span {style:"flex:1;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;","{row.name}"}
                        button {class:"fts-track-menu-item",style:button,onclick:move |_|finish(sends::toggle_mute(&row).into()),if row.muted {"Unmute"}else{"Mute"}}
                    }
                }
                div {style:"padding:7px 9px;color:#969eab;","Add send"}
                for target in destinations.into_iter().filter(|t|t.refused.is_none()){
                    {let edit=sends::add(&song,id,target.track);rsx!{
                        button{class:"fts-track-menu-item",style:button,onclick:move |_|finish(edit.clone().into()),"{target.name}"}
                    }}
                }
            }
        }
        Target::RowDetails(id) => {
            let look = song.mixer.look(id);
            let kind = song.tracks.get(id).and_then(|track| track.kind);
            let held = timeline_view_model::kind_lanes::kind_of(song, id);
            rsx! {RowDetails{id,look,kind,held,done:move |edit:Option<Edit>|{open.set(None);run(edit)}}}
        }
        Target::RowChoices(id) => {
            let selected = if selection.contains(&id) { selection.clone() } else { vec![id] };
            let children = track_edits::children(song, id);
            let group = (selected.len() > 1)
                .then(|| mixer_view_model::groups::new_group(song, &selected))
                .flatten();
            let groups = song
                .groups
                .all()
                .filter(|(_, g)| g.members.contains_key(&id))
                .map(|(slot, g)| format!("G{} {}", slot.0, g.name))
                .collect::<Vec<_>>()
                .join(", ");
            let names = song.tracks.all().iter().map(|t| (t.id, t.name.clone())).collect::<Vec<_>>();
            let initial = timeline.view.track_filter.clone();
            let song = song.clone();
            rsx! {
                RowSearch{names,initial,done:move |edit:Edit|finish(edit)}
                if !children.is_empty(){
                    button {"data-select-children":"all",class:"fts-track-menu-item",style:button,onclick:move |_|finish(timeline::TimelineAction::SelectTracks{tracks:children.clone(),how:timeline::Pick::Only}.into()),"Select folder children"}
                }
                if !groups.is_empty(){div{style:"padding:4px 10px;overflow-wrap:anywhere;","Groups · {groups}"}}
                if let Some(group)=group{
                    button {"data-selection-group":"new",class:"fts-track-menu-item",style:button,onclick:move |_|finish(Edit::Project(project::ProjectAction::Group(group.clone()))),"Group selected tracks"}
                }
                button {"data-track-copy":"empty",class:"fts-track-menu-item",style:button,onclick:move |_|finish(Edit::Together(track_edits::without_items(&song,&selected))),"Duplicate without items"}
                button {"data-track-details":"open",class:"fts-track-menu-item",style:button,onclick:move |_|open.set(Some(Menu{target:Target::RowDetails(id),..menu})),"Notes, colour, icon and type…"}
            }
        }
        Target::RemoveTracks(id) => {
            let selected = if selection.contains(&id) { selection.clone() } else { vec![id] };
            let actions = timeline_view_model::gesture::remove_tracks(song, &selected);
            let keep = timeline_view_model::gesture::keep_children(song, &selected);
            let own = song.items.all().iter().filter(|item| selected.contains(&item.track)).count();
            let locked = |batch: &[project::ProjectAction]| {
                batch.iter().any(|a|matches!(a,project::ProjectAction::Track(track::TrackAction::RemoveTrack{id}) if song.tracks.get(*id).is_some_and(|t|t.edit_locked)))
            };
            let blocked = locked(&actions);
            let keep = keep.filter(|batch| !locked(batch));
            let tracks = actions
                .iter()
                .filter(|a| matches!(a, project::ProjectAction::Track(track::TrackAction::RemoveTrack { .. })))
                .count();
            let clips = actions
                .iter()
                .filter(|a| matches!(a, project::ProjectAction::Item(item::ItemAction::RemoveItem { .. })))
                .count();
            let track_word = if tracks == 1 { "track" } else { "tracks" };
            let clip_word = if clips == 1 { "clip" } else { "clips" };
            rsx! {
                div {"data-removal-counts":"{tracks} {clips}",style:"padding:7px 10px;", "Delete {tracks} {track_word} and {clips} {clip_word}?"}
                if tracks>selected.len(){div {style:"padding:3px 10px 8px;color:#bec3cc;", "Includes folder contents"}}
                button{class:"fts-track-menu-item",style:button,onclick:move |_|open.set(None),"Cancel"}
                if blocked{div {style:"padding:4px 10px;","Unlock track edits before deleting a locked row."}}
                if let Some(keep)=keep{
                    if own>0 {div {style:"padding:4px 10px;","Keeping children still deletes {own} clips on the selected rows."}}
                    button{"data-remove-tracks":"keep",class:"fts-track-menu-item",style:button,onclick:{let selected=selected.clone();move |_|{
                        finish(Edit::Together(keep.clone()));
                        run(Some(timeline::TimelineAction::SelectTracks{tracks:selected.clone(),how:timeline::Pick::Remove}.into()));
                    }},"Keep children"}
                }
                button{"data-remove-tracks":"confirm",disabled:blocked,class:"fts-track-menu-item",style:"{button}color:#ff9494;",onclick:move |_|{
                    finish(Edit::Together(actions.clone()));
                    run(Some(timeline::TimelineAction::SelectTracks{tracks:selected.clone(),how:timeline::Pick::Remove}.into()));
                },if tracks>selected.len(){"Delete with children"}else{"Delete"}}
            }
        }
        Target::Promote(id) => {
            let selection = presence.time_selection;
            let choices = editing_ui::promotions(song, id, selection);
            let song = std::rc::Rc::new(song.clone());
            rsx! {
                button { class:"fts-track-menu-item",style:button,onclick:move |_|open.set(Some(Menu{target:Target::Track(id),..menu})),"‹ Track menu" }
                div {style:"padding:4px 10px;color:#abb4c4;",
                    if selection.is_some() { "Promote selection into comp" } else { "Promote full take into comp" }
                }
                for (lane,name,missing) in choices {
                    button { "data-promote":"{lane.0}", class:"fts-track-menu-item",style:"{button}overflow-wrap:anywhere;",
                        onclick:{let song=song.clone();move |_| if let Some(edit)=editing_ui::promote(&song,id,lane,selection){finish(edit)}},
                        "{name}"
                        if !missing.is_empty() {
                            div {style:"font-size:12px;opacity:0.85;", "Missing on {missing}"}
                        }
                    }
                }
            }
        }
        Target::Takes(id, lane) => {
            let view = &timeline.view;
            let (from, within) = (view.takes_from, presence.time_selection);
            let rated = lane.map(|lane| (lane, timeline_view_model::takes::rating(song, view, id, lane, within)));
            let (song, now) = (std::rc::Rc::new(song.clone()), std::rc::Rc::new(timeline.clone()));
            rsx! {
                if let Some((lane, rating)) = rated {
                    div {style:"padding:4px 10px;color:#abb4c4;", if within.is_some() {"Rate this take in the selection"} else {"Rate this take"} }
                    div {style:"display:flex;gap:2px;",
                        for stars in 0..=5_u8 {
                            button {"data-rate":"{stars}",class:"fts-track-menu-item",
                                style:format!("{button}flex:1;text-align:center;padding-left:0;padding-right:0;{}",if rating==Some(item::Rating::Up(stars)) || stars==0 && rating.is_none() {LIT_ROW} else {""}),
                                onclick:{let (song,now)=(song.clone(),now.clone());move |_|{
                                    open.set(None);
                                    run(timeline_view_model::takes::rate(&song,&now,id,lane,stars));
                                }},
                                if stars==0 {"None"} else {"{stars}"}
                            }
                        }
                    }
                } else {
                    button { class:"fts-track-menu-item",style:button,onclick:move |_|open.set(Some(Menu{target:Target::Track(id),..menu})),"‹ Track menu" }
                }
                div {style:"padding:4px 10px;color:#abb4c4;", "Show takes with stars" }
                div {style:"display:flex;gap:2px;",
                    for stars in 0..=5_u8 {
                        button {"data-takes-from":"{stars}",class:"fts-track-menu-item",
                            style:format!("{button}flex:1;text-align:center;padding-left:0;padding-right:0;{}",if from==stars {LIT_ROW} else {""}),
                            onclick:move |_|finish(timeline::TimelineAction::ShowTakesFrom{stars}.into()),
                            if stars==0 {"All"} else {"{stars}+"}
                        }
                    }
                }
            }
        }
        Target::BestComp(id, listen) => {
            let counts = [
                ("Timing", listen.timing),
                ("Pitch", listen.pitch),
                ("Level", listen.level),
                ("Rating", listen.rating),
            ];
            // `listen` with `what` counting `much`.
            let with = move |what: &str, much: f64| match what {
                "Timing" => comping::Listening { timing: much, ..listen },
                "Pitch" => comping::Listening { pitch: much, ..listen },
                "Level" => comping::Listening { level: much, ..listen },
                _ => comping::Listening { rating: much, ..listen },
            };
            let hears = counts.iter().any(|(_, much)| *much > 0.);
            rsx! {
                button { class:"fts-track-menu-item",style:button,onclick:move |_|open.set(Some(Menu{target:Target::Track(id),..menu})),"‹ Track menu" }
                div {style:"padding:4px 10px;color:#abb4c4;", "Best comp listens for" }
                for (what,counts) in counts {
                    div {style:"display:flex;align-items:center;gap:3px;padding-left:10px;",
                        span {style:"flex:1;","{what}"}
                        for (label,much) in LISTENS {
                            button {"data-listen":"{what} {label}",class:"fts-track-menu-item",
                                style:format!("{button}{}",if counts==much {LIT_ROW} else {""}),
                                onclick:move |_|open.set(Some(Menu{target:Target::BestComp(id,with(what,much)),..menu})),"{label}"}
                        }
                    }
                }
                button {"data-best-comp":"make",disabled:!hears,class:"fts-track-menu-item",
                    style:format!("{button}{}",if hears {""} else {"opacity:0.5;"}),
                    onclick:move |_| if hears {finish(editing_ui::best_comp(id,listen))},
                    if hears {"Make best comp"} else {"Choose what to listen for"}
                }
            }
        }
        Target::Track(id) => {
            let path = try_consume_context::<crate::PrintPath>();
            let prints = project::prints::returns(song, id);
            let back = prints.iter().any(|i| project::prints::owners(i).contains(&id.0));
            let printable = back || prints.iter().any(|i| !i.muted);
            let selected = if selection.contains(&id) { selection.to_vec() } else { vec![id] };
            let rows = selected.clone();
            let folders: std::collections::BTreeSet<_> = song.tracks.all().iter().filter_map(|track| track.parent).collect();
            let protected = song.tracks.get(id).is_some_and(|t| t.edit_locked);
            let locked = song.mixer.strip(id).volume_locked;
            let folder = song.tracks.all().iter().any(|t| t.parent.is_some_and(|p| selected.contains(&p)));
            // On the row itself where they're mostly wanted (`tcp.frame`).
            let row = mixer_view_model::row_tools::RowTools::of(song);
            let hits = row.finds_hits(id).then(|| ("Hits", editing_ui::hits(song, id)));
            let comp = row.can_comp(id);
            let stacked = timeline_view_model::folds::stack(song, &timeline.view.folded, id).lanes().len() > 1;
            // Its audio, MIDI and lighting on a lane each, or on one.
            let split = (timeline_view_model::kind_lanes::held(song, id).len() > 1)
                .then(|| song.tracks.get(id).is_some_and(|track| timeline.view.splits_kinds(track)));
            let promote = editing_ui::can_promote(song, id, presence.time_selection);
            let song = song.clone();
            let choose = move |command| finish(Edit::Together(track_edits::plan(&song, &selected, command)));
            rsx! {
                button {"data-track-choices":"open",class:"fts-track-menu-item",style:button,onclick:move |_|open.set(Some(Menu{target:Target::RowChoices(id),..menu})),"Select, filter and group…"}
                button {"data-track-edit-lock":"toggle",class:"fts-track-menu-item",style:button,
                    onclick:move |_|finish(Edit::Project(track::TrackAction::SetTrackEditLock{id,locked:!protected}.into())),
                    if protected {"Unlock track edits"}else{"Lock track edits"}
                }
                button {class:"fts-track-menu-item",style:button,onclick:move |_|open.set(Some(Menu{target:Target::Automation(id.into()),..menu})),"Automation…"}
                button { class:"fts-track-menu-item",style: button,
                    onclick: move |_| finish(mixer_view_model::gesture::toggle_volume_lock(id.into(), locked).into()),
                    if locked { "✓ " } "Lock volume"
                }
                if let Some(path)=path && printable{
                    button{class:"fts-track-menu-item",style:button,onclick:move |_|{open.set(None);path.0.call(id)},if back{"Back to print…"}else{"Mix live from here…"}}
                }
                for (label,edit) in hits {
                    button {"data-track-tool":label,class:"fts-track-menu-item",style:button,onclick:move |_|finish(edit.clone()),"{label}"}
                }
                if comp {
                    button {"data-track-tool":"Best comp",class:"fts-track-menu-item",style:button,onclick:move |_|open.set(Some(Menu{target:Target::BestComp(id,comping::Listening::default()),..menu})),"Best comp…"}
                }
                if stacked {
                    button {"data-track-tool":"takes",class:"fts-track-menu-item",style:button,onclick:move |_|open.set(Some(Menu{target:Target::Takes(id,None),..menu})),"Show takes by stars…"}
                }
                if let Some(split)=split {
                    button {"data-track-lanes":"kinds",class:"fts-track-menu-item",style:button,
                        onclick:move |_|finish(timeline::TimelineAction::SplitKinds{track:id,split:!split}.into()),
                        if split { "✓ " } "Lane for each type"
                    }
                }
                if promote {
                    button {"data-track-tool":"promote",class:"fts-track-menu-item",style:button,onclick:move |_|open.set(Some(Menu{target:Target::Promote(id),..menu})),"Promote to comp…"}
                }
                if rows_for == crate::tcp::RowsFor::Mouse {
                    div {style:"display:flex;gap:3px;",
                        for (label,height) in [("Short",Some(36)),("Tall",Some(112)),("Reset",None)] {
                            button {class:"fts-track-menu-item",style:button,"data-track-height":label,title:"Track height",onclick:{let rows=rows.clone();move |_|finish(Edit::Together(rows.iter().map(|&id|track::TrackAction::SetHeight{id,height}.into()).collect()))},"{label}"}
                        }
                    }
                }
                if folder {
                    div{style:"display:flex;gap:3px;",
                    for (label,folded) in [("Fold all",true),("Unfold all",false)] {
                        button {class:"fts-track-menu-item",style:button,onclick:{let folders=folders.clone();move |_|{
                            open.set(None);
                            for &track in &folders{run(Some(timeline::TimelineAction::FoldTrack{track,folded}.into()))}
                        }},"{label}"}
                    }}
                }
                for (label,command) in [("Duplicate tracks",Command::DuplicateTracks),("Wrap in folder",Command::WrapTracks),("Dissolve folder",Command::DissolveFolders)] {
                    if folder || command!=Command::DissolveFolders {
                        button {"data-track-command":command.name(),class:"fts-track-menu-item",style:button,onclick:{let mut choose=choose.clone();move |_|choose(command)},"{label}"}
                    }
                }
                button{"data-remove-tracks":"delete",class:"fts-track-menu-item",style:button,onclick:move |_|open.set(Some(Menu{target:Target::RemoveTracks(id),..menu})),"Delete tracks…"}
            }
        }
        Target::Items | Target::Place(_) => rsx! {
            if matches!(target,Target::Items) && !presence.items.is_empty(){
                button {"data-clip-properties":"open",class:"fts-track-menu-item",style:button,onclick:move |_|open.set(Some(Menu{target:Target::ItemProperties(None),..menu})),"Item properties…"}
            }
            for Offer { command, label, edits } in offered {
                button { "data-offer": command.name(), class: "fts-track-menu-item", style: button,
                    onclick: move |_| {
                        open.set(None);
                        for edit in edits.clone() {
                            run(Some(edit));
                        }
                    },
                    "{label}"
                }
            }
        },
        Target::RegionContents(id, choice) => {
            use timeline_view_model::contents::{self, Operation::*};
            let mut choose = move |choice| {
                open.set(Some(Menu {
                    target: Target::RegionContents(id, choice),
                    ..menu
                }))
            };
            let Some(region) = song.marks.region(id) else { return rsx! {} };
            let name = region.name.clone();
            let label = |op| match op {
                Duplicate => "Duplicate after",
                Earlier => "Move earlier",
                Later => "Move later",
                Delete => "Delete region and contents",
            };
            let body = if let Some(op) = choice {
                match contents::plan(song, id, op) {
                    Err(reason) => rsx! {div {style:"padding:6px 10px;","{reason}"}},
                    Ok(preview) => {
                        let count = preview.items;
                        let order = if preview.order.is_empty() {
                            "No regions left on this lane".to_owned()
                        } else {
                            preview.order.join(" → ")
                        };
                        let detail = match op {
                            Delete => "Remove this time from all tracks and close the gap.",
                            Duplicate => "Insert a copy on all tracks and shift later material.",
                            _ => "Reorder all tracks together.",
                        };
                        rsx! {
                            div {style:"padding:4px 10px 8px;overflow-wrap:anywhere;",
                                div {"Items in region · {count}"}
                                div {style:"margin-top:6px;","{detail}"}
                                div {style:"margin-top:8px;","After · {order}"}
                            }
                            button {"data-region-contents":"confirm",class:"fts-track-menu-item",style:button,onclick:move |_|finish(Edit::Together(preview.actions.clone())),"{label(op)}"}
                        }
                    }
                }
            } else {
                rsx! {for op in [Duplicate,Earlier,Later,Delete] {
                    button {"data-region-contents":label(op),class:"fts-track-menu-item",style:button,onclick:move |_|choose(Some(op)),"{label(op)}…"}
                }}
            };
            rsx! {
                div {style:"padding:5px 10px;font-weight:600;overflow-wrap:anywhere;","{name}"}
                {body}
                if choice.is_some(){button {class:"fts-track-menu-item",style:button,onclick:move |_|choose(None),"Back"}}
                button {"data-region-contents":"cancel",class:"fts-track-menu-item",style:button,onclick:move |_|open.set(None),"Cancel"}
            }
        }
        Target::Marker(id) | Target::Region(id) => {
            use timeline_view_model::song_lanes::kinds;
            let region = matches!(target, Target::Region(_));
            let roles = if region { kinds::REGIONS } else { kinds::FLAGS };
            let choices = roles
                .iter()
                .map(|&role| (role, kinds::assign(&song.marks, id, role)))
                .collect::<Vec<_>>();
            let name = if region {
                song.marks.region(id).map(|r| &r.name)
            } else {
                song.marks.marker(id).map(|m| &m.name)
            };
            let Some(name) = name else { return rsx! {} };
            let section = song.marks.region(id).filter(|_| region);
            let section = section.map(|section| timeline::Range {
                start: section.start,
                end: section.end,
            });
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
                    if let Some(range)=section {
                        button {"data-section-loop":"yes",class:"fts-track-menu-item",style:button,onclick:move |_|{
                            open.set(None);
                            for edit in timeline_view_model::gesture::looped(range){run(Some(edit))}
                        },"Loop"}
                        button {"data-region-contents":"open",class:"fts-track-menu-item",style:button,onclick:move |_|open.set(Some(Menu{target:Target::RegionContents(id,None),..menu})),"Edit with contents…"}
                    }
                    button {"data-mark-rename":"open",class:"fts-track-menu-item",style:button,onclick:move |_|open.set(Some(Menu{rename:true,..menu})),"Rename…"}
                    div {style:"display:flex;gap:5px;padding:5px 9px;",
                        for rgb in kinds::COLOURS {
                            button {"data-mark-colour":format!("{rgb:06x}"),style:format!("width:{swatch}px;height:{swatch}px;border:0;background:#{rgb:06x};"), title:format!("Colour #{rgb:06x}"),onclick:move |_|change(colour(Some(rgb)))}
                        }
                    }
                    button {class:"fts-track-menu-item",style:button,onclick:move |_|change(colour(None)),"Default colour"}
                    if !region { div {style:"padding:3px 10px;color:#aeb5c0;","Name this marker"} }
                    for (role,choice) in choices {
                        button {"data-mark-kind":role, class:"fts-track-menu-item",style:button,disabled:choice.is_err(),
                            title:choice.as_ref().err().copied().unwrap_or(role),
                            onclick:move |_|if let Ok(edit)=choice.clone(){finish(edit)},
                            if role=="Sections" {"Section"} else {"{role}"}
                        }
                    }
                    button {"data-mark-delete":"yes",class:"fts-track-menu-item",style:button,onclick:move |_|change(if region{M::RemoveRegion{id}}else{M::RemoveMarker{id}}),"Delete"}
                }
            }
        }
    };
    let mut curve = curve;
    let layer = if whole { "position:fixed" } else { "position:absolute" };
    rsx! {
        div {style:"{layer};inset:0;z-index:200;",
            onmousedown:move |_|open.set(None),
            // A finger's tap sends no press, only the click.
            onclick:move |_|open.set(None),
            onkeydown:move |e|{if !matches!(target,Target::Curve(..)){e.stop_propagation();if e.key().to_string()=="Escape"{open.set(None)}}},
            onmouseup:move |event|{
                let Some((input,range))=&shaping else{return};
                let Some(grip)=curve.write().grip.take() else{return};
                event.stop_propagation();
                let at=event.client_coordinates();
                use timeline_view_model::stretch::{ShapeArea,shape_area};
                if let Some(copy)=grip.moving{
                    if (at.x-grip.x).abs()<3.{return;}
                    let mut timeline=input.1.clone();
                    timeline.presence.edit_cursor=(range.start+(at.x-grip.x)/timeline.view.zoom).max(0.);
                    if let Some(edit)=timeline_view_model::drag::lane_slice(&input.0,&timeline,*range,&input.2,copy,false){finish(edit)}
                    return;
                }
                let shape=if grip.tilt{
                    ShapeArea::Tilt{left:grip.left,by:(grip.y-at.y)/grip.height}
                }else{
                    ShapeArea::Stretch{left:grip.left,seconds:(at.x-grip.x)/input.1.view.zoom}
                };
                if let Some(edit)=shape_area(&input.0,&input.2,*range,shape){finish(edit)}
            },
            for highlight in highlights {div {style:highlight,"data-shape-area":"body",onmousedown:move |event|{
                event.stop_propagation();
                let at=event.client_coordinates();
                let keys=event.modifiers();
                curve.write().grip=Some(AreaGrip{x:at.x,y:at.y,height:1.,left:false,tilt:false,moving:Some(keys.ctrl()||keys.meta())});
            }}}
            for (name,style,label,tilt,left,h) in grips{
                button{style:style,title:label,"data-shape-area":name,onmousedown:move |event|{
                    event.stop_propagation();
                    let at=event.client_coordinates();
                    curve.write().grip=Some(AreaGrip{x:at.x,y:at.y,height:f64::from(h).max(1.),left,tilt,moving:None});
                }}
            }
            components::OnTop {on_close:move |()|open.set(None)}
            div {class:if menu.finger {"fts-menu-by-finger"},style:"position:absolute;left:{left}px;{edge}:{away}px;width:{width}px;max-height:{height}px;overflow-y:auto;display:flex;flex-direction:column;padding:5px;background:#1d1e22;color:#e5e7eb;border:1px solid #34363c;border-radius:9px;box-shadow:0 10px 28px rgba(0,0,0,0.45);font-size:13px;",
                onmousedown:move |e|e.stop_propagation(),
                onclick:move |e|e.stop_propagation(),
                style { {LIT} }
                {contents}
            }
        }
    }
}

/// Where a menu asked for at `y` of a box `box_height` tall opens: down from
/// there, or up where it `needs` more than is left below and there's more
/// above. Its edge there (its distance from the box's own), and the most it
/// may be tall. Either way it touches the click, however few rows it has.
fn opens(y: f32, box_height: f32, needs: f32, most: f32) -> (&'static str, f32, f32) {
    let above = y.clamp(0., box_height.max(0.));
    let below = (box_height - above).max(0.);
    if below >= needs || below >= above {
        ("top", above, most.min((below - 10.).max(0.)))
    } else {
        ("bottom", below, most.min((above - 10.).max(0.)))
    }
}

fn matches_parameter(label: &str, query: &str) -> bool {
    let label = label.to_lowercase();
    query.split_whitespace().all(|word| label.contains(&word.to_lowercase()))
}

#[component]
fn ParameterChoices(
    parameters: Vec<(String, automation::AutomationAction)>,
    onpick: EventHandler<automation::AutomationAction>,
) -> Element {
    let mut search = use_signal(String::new);
    let query = search();
    let mut rows = parameters
        .into_iter()
        .filter(|(label, _)| matches_parameter(label, &query))
        .peekable();
    let first = rows.peek().map(|(_, action)| action.clone());
    rsx! {
        input {autofocus:true,placeholder:"Find effect or parameter…",value:query.clone(),
            style:"flex:none;margin:3px 6px;padding:5px 8px;background:#111214;color:#e5e7eb;border:1px solid #34363c;border-radius:6px;",
            oninput:move |e|search.set(e.value()),
            onkeydown:move |e|{if e.key().to_string()=="Enter" && let Some(action)=first.clone(){onpick.call(action);}}
        }
        if rows.peek().is_none(){span{style:"padding:6px 10px;",if query.is_empty(){"No more parameters available"}else{"No matching parameter"}}}
        for (label,action) in rows{
            button {class:"fts-track-menu-item",style:BUTTON,onclick:move |_|onpick.call(action.clone()),"{label}"}
        }
    }
}

#[test]
fn parameter_filter_matches_effect_and_parameter_in_any_order() {
    assert!(matches_parameter("Delay / Mix", "mix DEL"));
    assert!(matches_parameter("Delay / Feedback", ""));
    assert!(!matches_parameter("Mic / Mix", "delay mix"));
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

use automation::{AutomationItem as Item, AutomationItemAction as A};
use timeline_view_model::automation_items::{self as items, action, single};

#[derive(Clone, PartialEq)]
enum Choice {
    Commit(Edit),
    Level(Item, bool),
    Rate(u16),
}

struct AreaGrip {
    moving: Option<bool>,
    x: f64,
    y: f64,
    height: f64,
    left: bool,
    tilt: bool,
}

pub struct CurveMenu {
    grip: Option<AreaGrip>,
    index: usize,
    rate: u16,
    typed: String,
}

impl Default for CurveMenu {
    fn default() -> Self {
        Self {
            index: 0,
            grip: None,
            rate: 4,
            typed: String::new(),
        }
    }
}

fn level(item: Item, base: bool, value: f64) -> Edit {
    let (baseline, amplitude) = if base { (value, item.amplitude) } else { (item.baseline, value) };
    single(A::SetAutomationItemLevel {
        id: item.id,
        baseline,
        amplitude,
    })
}

type Sections = Vec<(usize, &'static str)>;

/// Headings span both columns. The last row in a group may have just one choice.
fn vertical(index: usize, n: usize, sections: &Sections, down: bool) -> usize {
    let mut rows = Vec::new();
    for i in 0..n {
        if sections.iter().any(|(start, _)| *start == i) || rows.last().is_none_or(|start| i - start == 2) {
            rows.push(i);
        }
    }
    let row = rows.partition_point(|start| *start <= index) - 1;
    let next = if down {
        (row + 1) % rows.len()
    } else {
        (row + rows.len() - 1) % rows.len()
    };
    (rows[next] + index - rows[row]).min(rows.get(next + 1).copied().unwrap_or(n) - 1)
}

impl CurveMenu {
    fn buttons(
        &self,
        song: &ProjectState,
        presence: &timeline::Presence,
        envelope: automation::EnvelopeId,
        seconds: f64,
    ) -> (Vec<(String, Choice)>, Sections) {
        use timeline::{ItemCurve, ItemWave};
        let mut buttons = Vec::new();
        let mut sections = Vec::new();
        let selected = presence
            .envelope_points
            .as_ref()
            .is_some_and(|s| s.envelope == envelope && s.ids.len() > 1);
        for (allowed, label, points) in [
            (presence.time_selection.is_some(), "From time selection", false),
            (selected, "From points", true),
        ] {
            if allowed {
                buttons.push((label.into(), Choice::Commit(action(ItemCurve::Capture { envelope, points }))));
            }
        }
        if !buttons.is_empty() || items::at(song, envelope, seconds).is_some() {
            sections.push((0, "Position"));
        }
        if items::at(song, envelope, seconds).is_none() {
            use timeline_view_model::stretch;
            if let Some(set) = presence.envelope_points.as_ref().filter(|set| set.envelope != envelope)
                && let Some(points) = timeline_view_model::envelope::Copied::of(song, set)
                && let Some((label, edit)) = points.here(song, envelope, seconds.max(0.))
            {
                sections.push((buttons.len(), "Selected points"));
                buttons.push((label.into(), Choice::Commit(edit)));
            }
            for (name, edits) in [
                ("Selected time", stretch::choices(song, presence, envelope)),
                ("Copy selected time to", stretch::copies(song, presence, envelope)),
            ] {
                if !edits.is_empty() {
                    sections.push((buttons.len(), name));
                    buttons.extend(edits.into_iter().map(|(label, edit)| (label, Choice::Commit(edit))));
                }
            }
        }
        let Some(i) = items::at(song, envelope, seconds).copied() else {
            return (buttons, sections);
        };
        let id = i.id;
        for (label, at) in [("← Move", (i.at - i.length).max(0.)), ("Move →", i.at + i.length)] {
            buttons.push((label.into(), Choice::Commit(single(A::MoveAutomationItem { id, at }))));
        }
        if let Some(env) = song.automation.get(envelope) {
            for (label, scale) in [("Stretch ½", 0.5), ("Stretch 2×", 2.)] {
                let end = timeline_view_model::envelope::seconds_of(song, env, i.at + i.length * scale);
                buttons.push((label.into(), Choice::Commit(action(ItemCurve::Stretch { id, end }))));
            }
        }
        let (position, pool): (Vec<_>, Vec<_>) = items::choices(song, id, seconds).into_iter().partition(|(_, edit)| {
            matches!(
                edit,
                Edit::Project(project::ProjectAction::AutomationItems(
                    A::SplitAutomationItem { .. } | A::SetAutomationItemBounds { .. }
                ))
            )
        });
        buttons.extend(position.into_iter().map(|(label, edit)| (label.into(), Choice::Commit(edit))));
        sections.push((buttons.len(), "Level"));
        for (label, value, base) in [("Baseline", i.baseline, true), ("Amplitude", i.amplitude, false)] {
            let shown = if self.index == buttons.len() && !self.typed.is_empty() {
                self.typed.clone()
            } else {
                format!("{:.2}", value * 100.)
            };
            buttons.push((format!("{label} {shown}%"), Choice::Level(i, base)));
        }
        sections.push((buttons.len(), "Shape"));
        for (label, wave) in [
            ("Sine", ItemWave::Sine),
            ("Triangle", ItemWave::Triangle),
            ("Saw", ItemWave::Saw),
            ("Square", ItemWave::Square),
            ("Ramp", ItemWave::Ramp),
        ] {
            buttons.push((
                label.into(),
                Choice::Commit(action(ItemCurve::Shape {
                    id,
                    wave,
                    denominator: self.rate,
                })),
            ));
        }
        sections.push((buttons.len(), "Points per bar"));
        for d in [1, 2, 4, 8, 16, 32, 64] {
            buttons.push((format!("1/{d}"), Choice::Rate(d)));
        }
        sections.push((buttons.len(), "Pool"));
        buttons.extend(pool.into_iter().map(|(label, edit)| (label.into(), Choice::Commit(edit))));
        (buttons, sections)
    }

    fn choose(&mut self, index: usize, choice: &Choice, enter: bool) -> Option<Edit> {
        self.index = index;
        match choice {
            Choice::Commit(edit) => return Some(edit.clone()),
            Choice::Rate(rate) => self.rate = *rate,
            Choice::Level(i, base) if enter => {
                let value = self.typed.parse::<f64>().ok()? / 100.;
                return ((if *base { 0. } else { -1. }..=1.).contains(&value)).then(|| level(*i, *base, value));
            }
            Choice::Level(..) => {}
        }
        self.typed.clear();
        None
    }

    pub fn key(
        &mut self,
        song: &ProjectState,
        presence: &timeline::Presence,
        envelope: automation::EnvelopeId,
        seconds: f64,
        key: &str,
        shift: bool,
    ) -> Option<Edit> {
        let (buttons, sections) = self.buttons(song, presence, envelope, seconds);
        if buttons.is_empty() {
            return None;
        }
        let n = buttons.len();
        self.index %= n;
        let choice = &buttons[self.index].1;
        let step = match key {
            "Tab" if shift => -1,
            "Tab" | "ArrowRight" => 1,
            "ArrowLeft" => -1,
            "ArrowDown" | "ArrowUp" => {
                self.index = vertical(self.index, n, &sections, key == "ArrowDown");
                self.typed.clear();
                return None;
            }
            "Enter" | " " => return self.choose(self.index, choice, true),
            _ => {
                if matches!(choice, Choice::Level(..)) {
                    if key == "Backspace" {
                        self.typed.pop();
                    } else if key.len() == 1 && "0123456789.-".contains(key) && self.typed.len() < 9 {
                        self.typed.push_str(key);
                    }
                }
                return None;
            }
        };
        self.index = (self.index as isize + step).rem_euclid(n as isize) as usize;
        self.typed.clear();
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The list of modes low in the window opens up from the click, its foot
    /// at it: not where a list of its greatest height would start.
    #[test]
    fn a_menu_touches_the_click_wherever_it_is() {
        assert_eq!(opens(100., 1000., 390., 380.), ("top", 100., 380.));
        assert_eq!(opens(900., 1000., 390., 380.), ("bottom", 100., 380.));
        assert_eq!(opens(300., 500., 390., 380.), ("bottom", 200., 290.), "as tall as there's room for");
        assert_eq!(opens(200., 500., 390., 380.), ("top", 200., 290.));
        assert_eq!(opens(-40., 500., 390., 380.), ("top", 0., 380.), "a row scrolled away");
    }

    #[test]
    fn headings_skip_empty_cells() {
        let sections = vec![(0, "Shape"), (5, "Points per bar"), (12, "Pool")];
        assert_eq!(vertical(3, 14, &sections, true), 4);
        assert_eq!(vertical(4, 14, &sections, true), 5);
        assert_eq!(vertical(5, 14, &sections, false), 4);
        assert_eq!(vertical(13, 14, &sections, true), 1);
    }

    #[test]
    fn typed_percentages_leave_the_other_control_alone() {
        let i = Item::new(
            automation::AutomationItemId(3),
            automation::EnvelopeId(1),
            automation::PoolId(4),
            0.,
            1.,
        );
        let mut menu = CurveMenu::default();
        menu.typed = "-25".into();
        assert_eq!(
            menu.choose(2, &Choice::Level(i, false), true),
            Some(single(A::SetAutomationItemLevel {
                id: i.id,
                baseline: 0.,
                amplitude: -0.25
            }))
        );
        assert!(menu.choose(3, &Choice::Level(i, true), true).is_none());
        menu.typed = "75".into();
        assert_eq!(
            menu.choose(3, &Choice::Level(i, true), true),
            Some(single(A::SetAutomationItemLevel {
                id: i.id,
                baseline: 0.75,
                amplitude: 1.
            }))
        );
    }
}

#[cfg(test)]
mod transfer {
    use super::*;
    use automation::{AutomationAction, Envelope, EnvelopeId, PointSet};
    fn example() -> (ProjectState, timeline::Timeline) {
        let mut song = view_fixtures::one_track().project;
        let mut pan = Envelope::new(EnvelopeId(51), automation::Target::MasterPan);
        pan.visible = true;
        pan.points = vec![curve::Point::new(1., -1.), curve::Point::new(3., 1.)];
        let mut gain = Envelope::new(EnvelopeId(52), automation::Target::MasterVolume);
        gain.visible = true;
        for envelope in [pan, gain] {
            song = song.apply(&AutomationAction::AddEnvelope { envelope }.into()).unwrap();
        }
        let mut line = timeline::Timeline::default();
        line.presence.envelope_points = Some(PointSet {
            envelope: EnvelopeId(51),
            ids: song.automation.get(EnvelopeId(51)).unwrap().point_ids.clone(),
        });
        (song, line)
    }

    #[test]
    fn fit_the_selected_points_here_even_on_an_empty_lane() {
        let (song, line) = example();
        let (buttons, _) = CurveMenu::default().buttons(&song, &line.presence, EnvelopeId(52), 6.);
        let (_, Choice::Commit(Edit::Project(action))) = buttons
            .iter()
            .find(|(name, _)| name == "Fit points here")
            .expect("offer the conversion")
        else {
            panic!("one undo")
        };
        let next = song.apply(action).unwrap();
        assert_eq!(next.automation.get(EnvelopeId(51)), song.automation.get(EnvelopeId(51)));
        let points = &next.automation.get(EnvelopeId(52)).unwrap().points;
        assert_eq!((points[0].at, points[1].at), (6., 8.));
        assert_eq!(points[0].value, 0.);
        assert!((points[1].value - automation::MAX_GAIN).abs() < 1e-6);
    }
}

/// A tap series stays local until the chosen tempo is applied.
#[component]
fn TapTempo(on_apply: EventHandler<f64>) -> Element {
    let clock = use_hook(web_time::Instant::now);
    let mut taps = use_signal(timeline_view_model::song_lanes::tempo_band::Taps::default);
    let mut result = use_signal(|| None::<f64>);
    rsx! {
        button { "data-tap-tempo":"", class:"fts-track-menu-item",style:BUTTON,
            onclick:move |_|result.set(taps.write().tap(clock.elapsed().as_secs_f64())),
            "Tap tempo"
        }
        if let Some(bpm)=result(){
            button {class:"fts-track-menu-item",style:BUTTON,onclick:move |_|on_apply.call(bpm),"Apply {bpm:.1} BPM"}
        }
    }
}
/// What the menu calls a track kind.
fn kind_said(kind: track::TrackKind) -> &'static str {
    match kind {
        track::TrackKind::Audio => "Audio",
        track::TrackKind::Midi => "MIDI",
        track::TrackKind::Lighting => "Lighting",
        track::TrackKind::Video => "Video",
        track::TrackKind::Folder => "Folder",
        track::TrackKind::Bus => "Bus",
        track::TrackKind::Mixed => "Mixed",
    }
}

const ROW_FIELD: &str = "padding:5px 8px;box-sizing:border-box;width:100%;background:#141519;border:1px solid #44464f;border-radius:4px;color:inherit;font:inherit;";

#[component]
fn RowSearch(names: Vec<(track::TrackId, String)>, initial: String, done: EventHandler<Edit>) -> Element {
    let mut pattern = use_signal(|| initial);
    let typed = pattern();
    let ids: Vec<_> = names
        .iter()
        .filter(|(_, name)| mixer_view_model::matches_track_name(name, &typed))
        .map(|(id, _)| *id)
        .collect();
    let count = ids.len();
    let select = move || {
        done.call(
            timeline::TimelineAction::SelectTracks {
                tracks: ids.clone(),
                how: timeline::Pick::Only,
            }
            .into(),
        )
    };
    let enter = select.clone();
    rsx! {
        div{style:"display:flex;flex-direction:column;gap:5px;padding:5px 9px;",
            label{"Track name · {count} matches"
                input{"data-track-pattern":"name",style:ROW_FIELD,placeholder:"Name, * for any text, ? for one letter",autofocus:true,value:typed,
                    oninput:move |e|pattern.set(e.value()),onkeydown:move |e|{
                        if e.key().to_string()!="Escape"{e.stop_propagation()}
                        if e.key().to_string()=="Enter" && count>0{enter()}
                    }}
            }
            div{style:"display:flex;",
                button{"data-track-pattern":"select",class:"fts-track-menu-item",style:BUTTON,disabled:count==0,onclick:move |_|select(),"Select matches"}
                button{"data-track-pattern":"filter",class:"fts-track-menu-item",style:BUTTON,onclick:move |_|done.call(timeline::TimelineAction::SetTrackFilter{pattern:pattern()}.into()),"Filter rows"}
            }
        }
    }
}

#[component]
fn RowDetails(
    id: track::TrackId,
    look: mixer::Look,
    kind: Option<track::TrackKind>,
    held: track::TrackKind,
    done: EventHandler<Option<Edit>>,
) -> Element {
    use mixer::MixerAction as M;
    let mut notes = use_signal(|| look.notes.clone().unwrap_or_default());
    let mut icon = use_signal(|| look.icon.clone().unwrap_or_default());
    let mut colour = use_signal(|| look.color);
    let mut sort = use_signal(|| kind);
    let sorted = sort().map_or_else(|| format!("Automatic ({})", kind_said(held)), |kind| kind_said(kind).to_owned());
    let hint = if icon().is_empty() { "Automatic".to_owned() } else { icon() };
    let limit = mixer::MAX_NOTES;
    rsx! {
        div {style:"display:flex;flex-direction:column;gap:7px;padding:6px 9px;",onkeydown:move |e|{
            e.stop_propagation();if e.key().to_string()=="Escape"{done.call(None)}
        },
            label{"Track notes"
                textarea {"data-row-notes":"text",style:ROW_FIELD,rows:"2",maxlength:"{limit}",value:notes(),oninput:move |e|notes.set(e.value())}
            }
            div {"Colour"}
            div {style:"display:flex;align-items:center;gap:4px;",
                for rgb in timeline_view_model::clip_menu::COLOURS{
                    button {"data-row-colour":format!("{rgb:06x}"),title:format!("Colour #{rgb:06x}"),style:format!("height:24px;width:24px;border-radius:4px;background:#{rgb:06x};border:2px solid {};",if colour()==Some(rgb){"white"}else{"transparent"}),onclick:move |_|colour.set(Some(rgb))}
                }
                button {class:"fts-track-menu-item",style:BUTTON,onclick:move |_|colour.set(None),"Reset"}
            }
            div {"Icon · {hint}"}
            div {style:"display:flex;flex-wrap:wrap;",
                for label in ["Automatic","Vocals","Drums","Guitar","Keys"]{
                    button {"data-row-icon":label,class:"fts-track-menu-item",style:BUTTON,onclick:move |_|icon.set(if label=="Automatic"{String::new()}else{label.into()}),"{label}"}
                }
            }
            div {"Type · {sorted}"}
            div {style:"display:flex;flex-wrap:wrap;",
                button {"data-row-kind":"automatic",class:"fts-track-menu-item",style:BUTTON,onclick:move |_|sort.set(None),"Automatic"}
                for kind in track::TrackKind::ALL{
                    button {"data-row-kind":kind.word(),class:"fts-track-menu-item",style:BUTTON,onclick:move |_|sort.set(Some(kind)),"{kind_said(kind)}"}
                }
            }
            div {style:"display:flex;justify-content:flex-end;",
                button {class:"fts-track-menu-item",style:BUTTON,onclick:move |_|done.call(None),"Cancel"}
                button {"data-row-notes":"apply",class:"fts-track-menu-item",style:BUTTON,onclick:move |_|{
                    let mut changes=Vec::new();
                    let text=(!notes().is_empty()).then(||notes());
                    let choice=(!icon().is_empty()).then(||icon());
                    if look.notes!=text{changes.push(M::SetNotes{id,notes:text}.into());}
                    if look.icon!=choice{changes.push(M::SetIcon{id,icon:choice}.into());}
                    if look.color!=colour(){changes.push(M::SetColor{id,color:colour()}.into());}
                    if kind!=sort(){changes.push(track::TrackAction::SetTrackType{id,kind:sort()}.into());}
                    done.call((!changes.is_empty()).then_some(Edit::Together(changes)));
                },"Apply"}
            }
        }
    }
}
