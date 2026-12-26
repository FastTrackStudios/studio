//! The album is a view of a set. Edits go to the store through the same
//! actions as the agent. Auditions use the engine's prepared audio.
use crate::screen::Screen;
use dioxus::prelude::*;
use render::{AlbumCommand, AlbumReport, ListenAction};
use render_view::Ask;
use setlist::{EntryId, Part, Piece, Setlist, SetlistAction, SetlistId, Setlists};

const STYLE: &str = r#"
.album {background:#151619;color:#ebedf2;font:13px system-ui;display:flex;flex-direction:column;gap:12px;height:100%;box-sizing:border-box;padding:18px}
.album header,.album footer,.album section {display:flex;gap:8px;align-items:center;flex-wrap:wrap}
.album button,.album input,.album select{box-sizing:border-box;background:#24262b;color:inherit;border:1px solid #393b42;padding:6px 9px;border-radius:5px;font:inherit}
.album button {cursor:pointer}
.album button:hover,.album button:focus-visible{border-color:#559cfc}
.album button:disabled{opacity:.42;cursor:default}
.album .primary {background:#2167cd;border-color:#367ade}
.album input{width:84px;background:#111215;font-variant-numeric:tabular-nums}
.album label{display:grid;gap:4px;color:#bec3ce}
.album table{border-collapse:collapse;width:100%;font-variant-numeric:tabular-nums}
.album th,.album td{padding:7px 5px;border-bottom:1px solid #303238;text-align:right;white-space:nowrap}
.album th{position:sticky;top:0;font-weight:500;color:#a1a9b7;background:#151619}
.album td:nth-child(2),.album th:nth-child(2){text-align:left}
.album tr[data-selected=true]{background:#203555}
.album td button{padding:4px 8px}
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

const LABELS: [&str; 8] = [
    "Start (s)",
    "End (s)",
    "Fade in (ms)",
    "Fade out (ms)",
    "Gap (ms)",
    "Drive (dB)",
    "Ceiling (dBTP)",
    "ISRC",
];
type Fields = [String; 8];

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
    let [start, end, head, tail, gap, drive, ceiling, isrc] = values;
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
        fade_in_ms: ms(head)?,
        fade_out_ms: ms(tail)?,
        drive_tenths_db: db(drive)?,
        ceiling_tenths_db: db(ceiling)?,
        isrc: isrc.replace('-', "").to_ascii_uppercase(),
    };
    if !album.valid() {
        return Err(setlist::SetlistError::InvalidMaster.to_string());
    }
    Ok(Edit {
        apply: action(bounds, album),
        undo: action(*part, plan.album.clone()),
    })
}

#[component]
fn Editor(set: Setlist, id: EntryId, commit: EventHandler<Result<Edit, String>>) -> Element {
    let Some(Piece::Song { part, plan, .. }) = set.entry(id).map(|e| &e.piece) else {
        return rsx! {};
    };
    let mut draft = use_signal(|| fields(*part, &plan.album));
    rsx! {
        form { style:"display:flex;gap:6px;align-items:end;flex-wrap:wrap;",
            onsubmit:move|event| {event.prevent_default();commit.call(edit(&set,id,draft()));},
            for (i,label) in LABELS.iter().enumerate(){
                label { "{label}"
                    input { style:if i==7 {"width:126px"}else{""}, value:"{draft.read()[i]}", placeholder:if i<2 {"Song"}else if i<7 {"Default"}else{""},
                        oninput:move|ev|draft.write()[i]=ev.value(),
                        ondoubleclick:move|ev|{
                            if !ev.modifiers().alt(){draft.write()[i]=fields(None,&Default::default())[i].clone();}
                        }
                    }
                }
            }
            button {r#type:"submit",class:"primary","Apply"}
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
    let mut selected = use_signal(|| None::<EntryId>);
    let mut past = use_signal(Vec::<Edit>::new);
    let mut future = use_signal(Vec::<Edit>::new);
    let mut reference = use_signal(String::new);
    let mut offset = use_signal(|| "0".to_owned());
    let mut error = use_signal(String::new);
    let mut revision = use_signal(|| 0u64);
    let audition = use_callback({
        let screen = screen.clone();
        move |command: AlbumCommand| match monitor(&screen, command) {
            Ok(report) => {
                status.set(report);
                error.set(String::new());
            }
            Err(why) => error.set(why),
        }
    });
    use_future(move || async move {
        loop {
            futures_timer::Delay::new(std::time::Duration::from_millis(300)).await;
            if status.peek().preparing {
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
                    status.set(AlbumReport::default());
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
    let report = status();
    let busy = report.preparing;
    let ready = report.setlist == id && !busy && report.error.is_none() && !report.measured.is_empty();
    let mut play = move |entry, matched| match offset().parse::<f64>() {
        Ok(offset_s) => audition.call(AlbumCommand::Play { entry, matched, offset_s }),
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
            select {aria_label:"Setlist",value:"{id}",disabled:busy,onchange:move|ev|{
                chosen.set(Some(SetlistId(ev.value())));selected.set(None);past.write().clear();future.write().clear();
                audition.call(AlbumCommand::Stop);status.set(AlbumReport::default());*revision.write()+=1;
            },
                for set in list {option {value:"{set.id.0}","{set.name}"}}
            }
            button {disabled:busy||past.read().is_empty(),onclick:move |_|undo(),"Undo"}
            button {disabled:busy||future.read().is_empty(),onclick:move |_|redo(),"Redo"}
            div {style:"flex:1"}
            button {onclick:move |_|on.call(Ask::Back),"Back"}
            button {onclick:move |_|on.call(Ask::Close),"Close"}
        }
        section {
            input {style:"flex:1",placeholder:"Reference WAV path",aria_label:"Reference WAV path",value:"{reference}",disabled:busy,
                oninput:move|e|{reference.set(e.value());status.set(AlbumReport::default());}}
            button {class:"primary",disabled:busy||songs.is_empty(),onclick:move |_|{
                let path=reference().trim().to_owned();
                audition.call(AlbumCommand::Prepare{setlist:id.clone(),reference:(!path.is_empty()).then_some(path)})
            },if busy {"Preparing…"}else{"Prepare album"}}
            label {"Offset (s)" input {value:"{offset}",oninput:move|e|offset.set(e.value())}}
            button {disabled:!ready||!report.measured.iter().any(|t|t.entry.is_none()),onclick:move |_|play(None,true),"Reference A/B"}
            button {onclick:move |_|audition.call(AlbumCommand::Stop),"Stop"}
        }
        if !why.is_empty(){div {role:"alert",style:"color:#ffad98","{why}"}}
        div {style:"overflow:auto;flex:1",
            table {
                thead {tr {for h in ["#","Song / master","Time","Gap ms","LUFS-I","LUFS-S max","dBTP","Compare","Order"]{ th {"{h}"} }}}
                tbody {
                    if let Some(track) = report.measured.iter().find(|track|track.entry.is_none()) {
                        tr {
                            td {"Ref"}
                            td {"{track.title}"}
                            td {"{track.to:.3}"} td {"—"}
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
                            let clock=duration.map_or_else(||"—".into(),|s|format!("{:.3}",s));
                            let chain=m.map(|m|m.chain.join(" · ")).unwrap_or_default();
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
                                    td {"{clock}"} td {"{plan.album.gap_ms}"}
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
                Editor {key:"{entry.0}-{revision}", set:set.clone(),id:entry,commit:move|result|change.call((result,0))}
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
}
