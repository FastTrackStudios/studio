//! The album is a view of a set. Edits go to the store through the same
//! actions as the agent. Auditions use the engine's prepared audio.
use crate::screen::Screen;
use dioxus::prelude::*;
use render::{AlbumCommand, AlbumReport, ListenAction};
use render_view::Ask;
use setlist::{EntryId, Part, Piece, Setlist, SetlistAction, SetlistId, Setlists};

const STYLE: &str = r#"
.album {background:#151619;color:#ebedf2;font:13px system-ui;display:flex;flex-direction:column;gap:9px;height:100%;box-sizing:border-box;padding:18px}
.album header,.album footer,.album section {display:flex;gap:8px;align-items:center;flex-wrap:wrap}
.album button,.album input,.album select{box-sizing:border-box;background:#24262b;color:inherit;border:1px solid #393b42;padding:6px 9px;border-radius:5px;font:inherit}
.album button {cursor:pointer}
.album button:hover,.album button:focus-visible{border-color:#559cfc}
.album button:disabled{opacity:.5;cursor:default}
.album .primary:disabled{opacity:1;background:#203555}
.album .primary {background:#2167cd;border-color:#367ade}
.album input{width:89px;background:#111215;font-variant-numeric:tabular-nums}
.album label{display:grid;gap:4px;color:#bec3ce}
.album table{border-collapse:separate;border-spacing:0;width:100%;font-variant-numeric:tabular-nums}
.album th,.album td{padding:4px 5px;border:0;border-bottom:1px solid #303238;text-align:right;white-space:nowrap}
.album th{position:sticky;top:0;font-weight:500;color:#a1a9b7;background:#151619}
.album td:nth-child(2),.album th:nth-child(2){text-align:left}
.album tr[data-selected=true]{background:#203555}
.album td button{padding:4px 8px;margin-left:3px}
.album td:nth-child(2) button{background:transparent;border-color:transparent;font-weight:500;color:#eff3fa}
.album .wave{position:relative;flex:none;width:800px;height:62px;background:#0d1118;cursor:crosshair}
.album .wave svg{pointer-events:none}
.album small{display:block;color:#a1a9b7}
"#;

fn sets(screen: &Screen) -> Result<Setlists, String> {
    let value = screen
        .run_request(actions::Action::Read(actions::read::ReadAction::GetSetlists))
        .map_err(|e| e.to_string())?
        .ok_or("No setlists")?;
    serde_json::from_value(value).map_err(|e| e.to_string())
}

fn monitor(screen: &Screen, command: AlbumCommand) -> Result<AlbumReport, String> {
    let value = screen
        .run_request(actions::Action::Listen(ListenAction::Album { command }))
        .map_err(|e| e.to_string())?
        .ok_or("No album report")?;
    serde_json::from_value(value).map_err(|e| e.to_string())
}

#[derive(Clone, PartialEq)]
struct Edit {
    apply: SetlistAction,
    undo: SetlistAction,
}

impl Edit {
    fn reversed(self) -> Self {
        Self {
            apply: self.undo,
            undo: self.apply,
        }
    }
}

const LABELS: [&str; 10] = [
    "Start (s)",
    "End (s)",
    "Fade in (ms)",
    "Fade out (ms)",
    "Gap (ms)",
    "Drive (dB)",
    "Ceiling (dBTP)",
    "ISRC",
    "Crossfade (ms)",
    "Trim (dB)",
];
type Fields = [String; 10];

fn fields(part: Option<Part>, album: &setlist::AlbumTrack) -> Fields {
    let db = |value: Option<i16>| value.map(|v| format!("{:.1}", f64::from(v) / 10.0)).unwrap_or_default();
    [
        part.map(|p| p.start.to_string()).unwrap_or_default(),
        part.map(|p| p.end.to_string()).unwrap_or_default(),
        album.fade_in_ms.to_string(),
        album.fade_out_ms.to_string(),
        album.gap_ms.to_string(),
        db(album.drive_tenths_db),
        db(album.ceiling_tenths_db),
        album.isrc.clone(),
        album.crossfade_ms.to_string(),
        db(Some(album.trim_tenths_db)),
    ]
}

fn edit(set: &Setlist, id: EntryId, values: Fields) -> Result<Edit, String> {
    let Some(Piece::Song { part, plan, .. }) = set.entry(id).map(|e| &e.piece) else {
        return Err("Select a song".into());
    };
    let action = |part, album| SetlistAction::SetEntryMaster {
        setlist: set.id.clone(),
        entry: id,
        part,
        album,
    };
    let [start, end, head, tail, gap, drive, ceiling, isrc, crossfade, trim] = values;
    let bounds = if start.is_empty() && end.is_empty() {
        None
    } else {
        let p = Part {
            start: start.parse().map_err(|_| "Enter a start time")?,
            end: end.parse().map_err(|_| "Enter an end time")?,
        };
        if !p.is_valid() {
            return Err("End must follow start".into());
        }
        Some(p)
    };
    let db = |s: String| -> Result<Option<i16>, String> {
        if s.is_empty() {
            return Ok(None);
        }
        let n = s.parse::<f64>().map_err(|_| "Enter dB")?;
        if !n.is_finite() {
            return Err("Enter finite dB".into());
        }
        Ok(Some((n * 10.0).round() as i16))
    };
    let ms = |s: String| s.parse::<u32>().map_err(|_| "Enter whole milliseconds");
    let album = setlist::AlbumTrack {
        gap_ms: ms(gap)?,
        crossfade_ms: ms(crossfade)?,
        trim_tenths_db: db(trim)?.unwrap_or(0),
        fade_in_ms: ms(head)?,
        fade_out_ms: ms(tail)?,
        drive_tenths_db: db(drive)?,
        ceiling_tenths_db: db(ceiling)?,
        isrc: isrc.replace('-', "").to_ascii_uppercase(),
    };
    if album.crossfade_ms > 0 && album.gap_ms > 0 {
        return Err("Choose a gap or a crossfade".into());
    }
    if !(-960..=0).contains(&album.trim_tenths_db) {
        return Err("Trim: −96 to 0 dB".into());
    }
    if !album.valid() {
        return Err(setlist::SetlistError::InvalidMaster.to_string());
    }
    Ok(Edit {
        apply: action(bounds, album),
        undo: action(*part, plan.album.clone()),
    })
}

fn bound(mut fields: Fields, from: f64, to: f64, time: f64, end: bool) -> Fields {
    if fields[0].is_empty() {
        fields[0] = from.to_string();
    }
    if fields[1].is_empty() {
        fields[1] = to.to_string();
    }
    fields[usize::from(end)] = time.clamp(from, to).to_string();
    fields
}

#[component]
fn Editor(
    set: Setlist,
    id: EntryId,
    measurement: Option<render::AlbumMeasurement>,
    ready: bool,
    listen: EventHandler<AlbumCommand>,
    commit: EventHandler<Result<Edit, String>>,
) -> Element {
    let Some(Piece::Song { part, plan, title, .. }) = set.entry(id).map(|e| &e.piece) else {
        return rsx! {};
    };
    let mut draft = use_signal(|| fields(*part, &plan.album));
    let mut end = use_signal(|| true);
    let apply = use_callback({
        let set = set.clone();
        move |()| commit.call(edit(&set, id, draft()))
    });
    let (from, to, last) = measurement.as_ref().map_or((0., 0., None), |m| (m.from, m.to, m.last_sound));
    let pos = |i: usize, default: f64| ((draft.read()[i].parse::<f64>().unwrap_or(default) - from) / (to - from)).clamp(0., 1.) * 800.;
    let start_x = pos(0, from);
    let end_x = pos(1, to);
    let mut path = String::new();
    if let Some(m) = &measurement {
        use std::fmt::Write as _;
        for (i, level) in m.waveform.iter().enumerate() {
            let x = 800. * (i as f64 + 0.5) / m.waveform.len() as f64;
            let h = 30. * f64::from(*level) / 255.;
            let _ = write!(path, "M{x:.1} {:.1}v{:.1}", 31. - h, h * 2.);
        }
    }
    let preview = move |at: f64| {
        listen.call(AlbumCommand::Play {
            entry: Some(id.0),
            offset_s: (at - from).max(0.),
            matched: true,
        })
    };
    rsx! {
        section {
            strong {"{title}"}
            if let Some(t)=last.filter(|t|to-t>0.01) {
                span {style:"color:#efc075", "{to-t:.2} s silent tail"}
                button {onclick:move |_|{let next=bound(draft(),from,to,t,true);draft.set(next);},"End at last sound"}
                button {disabled:!ready,onclick:move |_|preview(t-4.),"Hear last sound"}
            }
            if measurement.is_some(){
                button {disabled:!ready,onclick:move |_|preview(draft.read()[0].parse().unwrap_or(from)),"Hear start"}
                button {disabled:!ready,onclick:move |_|preview(draft.read()[1].parse::<f64>().unwrap_or(to)-4.),"Hear end"}
                button {onclick:move |_|{let mut v=draft();v[0].clear();v[1].clear();draft.set(v);},"Whole song"}
            }
        }
        if measurement.is_some(){
            section {style:"flex-wrap:nowrap;overflow:auto",
                div {class:"wave",onclick:move|ev|{
                    let t=from+(to-from)*ev.element_coordinates().x/800.;
                    let next=bound(draft(),from,to,(t*1000.).round()/1000.,end());draft.set(next);
                },
                    svg {width:"800",height:"62",view_box:"0 0 800 62",
                        path {d:"M0 31H800",stroke:"#394659"}
                        path {d:"{path}",stroke:"#67afff",stroke_width:"1.4"}
                        path {d:"M{start_x} 0V62M{end_x} 0V62",stroke:"#ffca74",stroke_width:"3"}
                    }
                }
                button {class:if !end(){"primary"}else{""},onclick:move |_|end.set(false),"Start"}
                button {class:if end(){"primary"}else{""},onclick:move |_|end.set(true),"End"}
            }
        }
        div {style:"display:flex;gap:7px;align-items:end;flex-wrap:wrap;",
            onkeydown:move|e|if e.key()==Key::Named(NamedKey::Enter){e.prevent_default();apply.call(())},
            for i in [0usize,1,2,3,4,8,9,5,6,7] {
                label { "{LABELS[i]}"
                    input {style:if i==7 {"width:138px"}else{""},value:"{draft.read()[i]}",placeholder:if i<2 {"Song"}else if i<7 {"Default"}else{""},
                        oninput:move|ev|draft.write()[i]=ev.value(),
                        ondoubleclick:move|ev|if !ev.modifiers().alt(){draft.write()[i]=fields(None,&Default::default())[i].clone();}
                    }
                }
            }
            button {class:"primary",onclick:move |_|apply.call(()),"Apply"}
        }
    }
}

#[component]
pub(super) fn AlbumPage(on: EventHandler<Ask>) -> Element {
    let screen: Screen = use_context();
    let mut library = use_signal(|| sets(&screen));
    let mut status = use_signal(|| monitor(&screen, AlbumCommand::Read).unwrap_or_default());
    let mut chosen = use_signal(|| {
        let id = status.peek().setlist.clone();
        if id.is_empty() {
            screen.setlists.peek().iter().find(|s| s.shown).map(|s| s.id.clone())
        } else {
            Some(SetlistId(id))
        }
    });
    let open_mix = use_callback({
        let screen = screen.clone();
        move |(setlist, from): (SetlistId, EntryId)| {
            if screen
                .try_perform(setlist::PerformAction::OpenSetlist { setlist, from: Some(from) })
                .is_ok()
            {
                on.call(Ask::Close);
                screen.run_action(
                    workspace::WorkspaceAction::RecallScreenset {
                        screenset: workspace::ScreensetRef::Name("Mix".into()),
                    }
                    .into(),
                );
            }
        }
    });
    let mut selected = use_signal(|| None::<EntryId>);
    let mut past = use_signal(Vec::<Edit>::new);
    let mut future = use_signal(Vec::<Edit>::new);
    let mut reference = use_signal(String::new);
    let mut offset = use_signal(|| "0".to_owned());
    let mut error = use_signal(String::new);
    let mut revision = use_signal(|| 0u64);
    let audition = use_callback({
        let screen = screen.clone();
        move |command: AlbumCommand| match monitor(&screen, command.clone()) {
            Ok(report) => {
                if *status.peek() != report {
                    status.set(report);
                }
                if !matches!(command, AlbumCommand::Read) {
                    error.set(String::new());
                }
            }
            Err(why) => error.set(why),
        }
    });
    use_future(move || async move {
        let mut ticks = 0;
        loop {
            ticks += 1;
            futures_timer::Delay::new(std::time::Duration::from_millis(300)).await;
            let polling = status.peek().preparing || (ticks % 5 == 0 && !status.peek().stale && !status.peek().measured.is_empty());
            if polling {
                audition.call(AlbumCommand::Read);
            }
        }
    });
    use_drop({
        let screen = screen.clone();
        move || {
            let _ = monitor(&screen, AlbumCommand::Stop);
        }
    });
    let change = use_callback({
        let screen = screen.clone();
        move |(result, direction): (Result<Edit, String>, i8)| {
            let do_edit = || -> Result<Edit, String> {
                let e = result?;
                let before = sets(&screen)?;
                if library.peek().as_ref().ok() != Some(&before) {
                    return Err("Setlist changed. Reopen Album to refresh.".into());
                }
                screen
                    .run_request(actions::Action::Setlist(e.apply.clone()))
                    .map_err(|e| e.to_string())?;
                Ok(e)
            };
            match do_edit() {
                Err(why) => error.set(why),
                Ok(e) => {
                    if direction < 0 {
                        past.write().pop();
                        future.write().push(e.reversed());
                    } else {
                        if direction > 0 {
                            future.write().pop();
                        } else {
                            future.write().clear();
                        }
                        past.write().push(e.reversed());
                    }
                    library.set(sets(&screen));
                    audition.call(AlbumCommand::Stop);
                    status.write().stale = true;
                    *revision.write() += 1;
                }
            }
        }
    });
    let undo = move || {
        let edit = past.peek().last().cloned();
        if let Some(edit) = edit {
            change.call((Ok(edit), -1))
        }
    };
    let redo = move || {
        let edit = future.peek().last().cloned();
        if let Some(edit) = edit {
            change.call((Ok(edit), 1))
        }
    };
    let all = library();
    let list = all.as_ref().ok().into_iter().flat_map(|s| s.setlists()).collect::<Vec<_>>();
    let current = list
        .iter()
        .copied()
        .find(|s| Some(&s.id) == chosen().as_ref())
        .or_else(|| list.first().copied());
    let id = current.map(|s| s.id.0.clone()).unwrap_or_default();
    let without_reference = id.clone();
    let report = status();
    let busy = report.preparing;
    let ready = !report.stale && report.setlist == id && !busy && report.error.is_none() && !report.measured.is_empty();
    let mut play = move |entry, matched| match offset().parse::<f64>() {
        Ok(offset_s) => {
            if let Some(id) = entry {
                selected.set(Some(EntryId(id)));
            }
            audition.call(AlbumCommand::Play { entry, matched, offset_s });
        }
        Err(_) => error.set("Enter a start offset in seconds".into()),
    };
    let why = report
        .error
        .clone()
        .or_else(|| all.as_ref().err().cloned())
        .unwrap_or_else(|| error());
    let songs = current
        .into_iter()
        .flat_map(|s| s.entries.iter().enumerate())
        .filter(|(_, e)| e.song().is_some())
        .collect::<Vec<_>>();
    let focus = selected().or_else(|| songs.first().map(|(_, e)| e.id));
    rsx! {
        style { {STYLE} }
        div {class:"album", "data-album":"",onkeyup:move|e|e.stop_propagation(),onkeydown:move|e|{
            e.stop_propagation();
            match e.key(){
                Key::Named(NamedKey::Escape)=>on.call(Ask::Back),
                Key::Character(c) if (e.modifiers().ctrl()||e.modifiers().meta()) && c.eq_ignore_ascii_case("z")=>{
                    e.prevent_default();if e.modifiers().shift(){redo()}else{undo()}
                }
                _=>{}
            }
        },
        header {
            strong {style:"font-size:18px","Album"}
            div {style:"display:flex;gap:5px;overflow:auto;max-width:40%;",
                for set in list {
                    {
                        let next=set.id.clone();
                        rsx!{
                            button {key:"{next.0}",disabled:busy,class:if next.0==id {"primary"}else{""},
                                onclick:move |_|{
                                    chosen.set(Some(next.clone()));selected.set(None);past.write().clear();future.write().clear();
                                    audition.call(AlbumCommand::Stop);status.set(AlbumReport::default());*revision.write()+=1;
                                },"{set.name}"
                            }
                        }
                    }
                }
            }
            button {disabled:busy||past.read().is_empty(),onclick:move |_|undo(),"Undo"}
            button {disabled:busy||future.read().is_empty(),onclick:move |_|redo(),"Redo"}
            div {style:"flex:1"}
            if let (Some(set),Some(entry))=(current,focus) {
                {let set=set.id.clone();rsx!{button {disabled:busy,onclick:move |_|open_mix.call((set.clone(),entry)),"Open mix"}}}
            }
            button {onclick:move |_|on.call(Ask::Back),"Back"}
            button {onclick:move |_|on.call(Ask::Close),"Close"}
        }
        section {
            input {style:"flex:1",placeholder:"Reference WAV path",aria_label:"Reference WAV path",value:"{reference}",disabled:busy,
                oninput:move|e|{reference.set(e.value());status.set(AlbumReport::default());}}
            if !reference.read().is_empty() || report.measured.iter().any(|m|m.entry.is_none()) {
                button {disabled:busy,onclick:move |_|{reference.set(String::new());audition.call(AlbumCommand::Prepare{setlist:without_reference.clone(),reference:None});},"Clear reference"}
            }
            button {class:"primary",disabled:busy||songs.is_empty(),onclick:move |_|{
                let path=reference().trim().to_owned();
                audition.call(AlbumCommand::Prepare{setlist:id.clone(),reference:(!path.is_empty()).then_some(path)})
            },if busy {"Preparing {report.measured.len()}/{songs.len()}…"}else if report.stale {"Refresh album"}else{"Prepare album"}}
            label {"Offset (s)" input {value:"{offset}",oninput:move|e|offset.set(e.value())}}
            button {disabled:!ready||!report.measured.iter().any(|t|t.entry.is_none()),onclick:move |_|play(None,true),"Reference A/B"}
            button {onclick:move |_|audition.call(AlbumCommand::Stop),"Stop"}
        }
        if report.stale {small {style:"color:#ffca74","Out of date · Refresh album"}}
        if !why.is_empty(){div {role:"alert",style:"color:#ffad98","{why}"}}
        div {style:"overflow:auto;flex:1",
            table {
                thead {tr {for h in ["#","Song / master","Time","Transition","Trim dB","LUFS-I","LUFS-S max","dBTP","Compare","Order"]{ th {"{h}"} }}}
                tbody {
                    if let Some(track) = report.measured.iter().find(|track|track.entry.is_none()) {
                        tr {
                            td {"Ref"}
                            td {"{track.title}"}
                            td {"{track.to:.3}"} td {"—"} td {"—"}
                            td {"{track.loudness.integrated_lufs:.1}"}
                            td {"{track.loudness.short_term_max_lufs:.1}"}
                            td {"{track.loudness.true_peak_dbtp:.1}"}
                            td {colspan:"2"}
                        }
                    }
                    for (i,(at,entry)) in songs.iter().enumerate(){
                        {
                            let Piece::Song{title,plan,part,..}=&entry.piece else {unreachable!()};
                            let entry_id=entry.id;
                            let m=report.measured.iter().find(|m|m.entry==Some(entry_id.0));
                            let duration=m.map(|m|m.to-m.from).or_else(||part.map(|p|p.end-p.start));
                            let clock=duration.map_or_else(||"—".into(),|s|format!("{}:{:06.3}",(s/60.) as u32,s%60.));
                            let tail=m.and_then(|m|m.last_sound.map(|t|m.to-t)).filter(|s|*s>=1.);
                            let chain=m.map(|m|m.chain.join(" · ")).unwrap_or_default();
                            let trim=f64::from(plan.album.trim_tenths_db)/10.;
                            let transition=if plan.album.crossfade_ms!=0 {format!("× {} ms",plan.album.crossfade_ms)}else{format!("{} ms",plan.album.gap_ms)};
                            let position=*at;
                            let setlist=current.unwrap().id.clone();
                            let movement=move|to|SetlistAction::MoveEntry{setlist:setlist.clone(),entry:entry_id,to};
                            let up=i.checked_sub(1).map(|n|Edit{apply:movement(songs[n].0),undo:movement(position)});
                            let down=songs.get(i+1).map(|(n,_)|Edit{apply:movement(*n),undo:movement(position)});
                            let measure=|f:fn(&render::Loudness)->f64|m.map_or_else(||"—".into(),|m|format!("{:.1}",f(&m.loudness)));
                            rsx!{
                                tr {key:"{entry_id.0}","data-selected":if focus==Some(entry_id){"true"}else{"false"},
                                    td {"{i+1:02}"}
                                    td {button {onclick:move |_|selected.set(Some(entry_id)),"{title}"} small {"{chain}"}}
                                    td {"{clock}" if let Some(seconds)=tail { small {style:"color:#efc075","{seconds:.1} s silent"} }} td {"{transition}"} td {"{trim:.1}"}
                                    td {{measure(|l|l.integrated_lufs)}} td {{measure(|l|l.short_term_max_lufs)}} td {{measure(|l|l.true_peak_dbtp)}}
                                    td {
                                        button {disabled:!ready,onclick:move |_|play(Some(entry_id.0),false),"Play"}
                                        button {disabled:!ready,onclick:move |_|play(Some(entry_id.0),true),"A/B"}
                                    }
                                    td {
                                        button {aria_label:"Move {title} up",disabled:busy||up.is_none(),onclick:move |_|change.call((up.clone().ok_or("First song".into()),0)),"↑"}
                                        button {aria_label:"Move {title} down",disabled:busy||down.is_none(),onclick:move |_|change.call((down.clone().ok_or("Last song".into()),0)),"↓"}
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        if let (Some(set),Some(entry))=(current,focus) {
            if !busy {
                Editor {key:"{entry.0}-{revision}", set:set.clone(),id:entry,ready,measurement:report.measured.iter().find(|m|m.entry==Some(entry.0)).cloned(),listen:move|command|audition.call(command),commit:move|result|change.call((result,0))}
            }
        }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn album_apply_keeps_explicit_bounds_and_undo_restores_the_song_defaults() {
        let set: Setlist = serde_json::from_value(serde_json::json!({"id":"record","name":"Record","entries":[
            {"id":2,"piece":{"kind":"song","song":"intro","title":"Intro"}}
        ]}))
        .unwrap();
        let mut values = fields(None, &Default::default());
        values[0] = "1".into();
        assert!(edit(&set, EntryId(2), values.clone()).is_err());
        values[1] = "149.428".into();
        values[7] = "us-aaa-26-00001".into();
        let change = edit(&set, EntryId(2), values).unwrap();
        let SetlistAction::SetEntryMaster { part, album, .. } = &change.apply else {
            panic!("master")
        };
        assert_eq!(part.unwrap().end, 149.428);
        assert_eq!(album.isrc, "USAAA2600001");
        assert!(matches!(change.reversed().apply,SetlistAction::SetEntryMaster{part:None,album,..} if album.is_default()));
    }

    #[test]
    fn album_waveform_bounds_are_explicit_and_keep_the_other_edge() {
        let initial = fields(None, &Default::default());
        let end = bound(initial.clone(), 1., 400., 149.428, true);
        let both = bound(end, 1., 400., 3., false);
        assert_eq!(&both[..2], ["3", "149.428"]);
        assert_eq!(&initial[..2], ["", ""]);
    }
}
