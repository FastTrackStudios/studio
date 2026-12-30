//! The album is a view of a set. Edits go to the store through the same
//! actions as the agent. Auditions use the engine's prepared audio.
use crate::screen::Screen;
use dioxus::html::HasFileData;
use dioxus::prelude::*;
use render::{AlbumCommand, AlbumReport, ListenAction};
use render_view::Ask;
use setlist::{EntryId, Part, Piece, Setlist, SetlistAction, SetlistId, Setlists};

mod desk;
mod rack;
const STYLE: &str = r#"
.album {position:relative;background:#131519;color:#ebedf2;font:14px system-ui;display:flex;flex-direction:column;gap:10px;height:100%;box-sizing:border-box;padding:18px 26px;user-select:none;font-variant-numeric:tabular-nums}
.album header,.album footer,.album section {display:flex;gap:10px;align-items:center;flex-wrap:wrap}
.album header {padding-bottom:12px;border-bottom:1px solid #323740}
.album button:not(.fx-host *):where(:not([class^="fts-w-"])),.album input:where(:not([class^="fts-w-"])) {box-sizing:border-box;background:#24282f;color:inherit;border:1px solid #373e48;padding:6px 11px;border-radius:5px;font:inherit}
.album button {cursor:pointer}
.album button:where(:not([class^="fts-w-"])):hover,.album button:where(:not([class^="fts-w-"])):focus-visible{border-color:#559cfc}
.album button:where(:not([class^="fts-w-"])):disabled{opacity:.46;cursor:default}
.album .primary:disabled{opacity:1;background:#203555}
.album .primary {background:#2167cd!important;border-color:#367ade}
.album input:not(.fx-host *):where(:not([class^="fts-w-"])){width:104px;background:#101216}
.album label{display:grid;gap:4px;color:#b4becd;font-size:13px}
.album input:not(.fx-host *):where(:not([class^="fts-w-"])){color:#eff3fa}
.album .fields{gap:8px;justify-content:space-between}
.album .metric {display:grid;gap:1px;font-size:18px;font-weight:600;min-width:105px}
.album small,.album .metric small{display:block;color:#a1adbf;font-size:12px;font-weight:400}
.album .sets{position:absolute;top:62px;left:26px;z-index:4;background:#1c2026;display:grid;min-width:235px;max-height:340px;overflow:auto;padding:6px;box-shadow:0 6px 20px #0008}
.album .sets button{text-align:left}
.album .picker{font-size:18px;font-weight:600;min-width:200px;text-align:left}
.album .timeline {height:10px;background:#323c4b;flex:1;cursor:pointer;position:relative}
.album .timeline div,.album .bar div{height:100%;background:#559cfc;pointer-events:none}
.album .bar{width:100%;height:8px;background:#303945}
.album .amber,.album small.amber {color:#efc075}
.album .alert {position:absolute;right:26px;top:69px;background:#49272a;color:#ffcebf;padding:10px;z-index:2}
.album table{border-collapse:separate;border-spacing:0;width:100%;table-layout:fixed}
.album th,.album td{box-sizing:border-box;height:42px;padding:3px 7px;border:0;border-bottom:1px solid #292e35;text-align:right;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.album th{height:32px;position:sticky;top:0;font-weight:500;color:#a1a9b7;background:#131519;z-index:1}
.album td:nth-child(2),.album th:nth-child(2){text-align:left}
.album tbody tr:hover{background:#1b2430}
.album tr[data-selected=true]{background:#203555}
.album td button{padding:4px 9px;margin-left:4px}
.album td:nth-child(2) {font-weight:500;color:#eff3fa;cursor:grab}
.album .editor{display:grid;gap:10px;border-top:1px solid #343b46;padding-top:11px}
.album .wave {position:relative;width:100%;height:clamp(90px,14vh,240px);background:#0b1018;cursor:crosshair;overflow:hidden}
.album .wave svg,.album .needle{pointer-events:none}
.album .handle{position:absolute;background:#efc075;color:#171a21;padding:3px 7px;font-size:12px;cursor:ew-resize}
.album .needle{position:absolute;top:0;bottom:0;width:2px;background:#fff}
.album .scrub {cursor:ew-resize;color:#a7ceff}
.album footer{padding-top:9px;border-top:1px solid #323740}
.album .songs{display:flex;flex-direction:column;gap:10px;width:min(560px,92%);height:80%;background:#1c2026;border:1px solid #373e48;border-radius:8px;padding:16px}
.album .songs .found{flex:1;min-height:0;overflow:auto;display:flex;flex-direction:column;gap:2px}
.album .songs .found button{display:flex;gap:10px;align-items:baseline;border-color:transparent;background:transparent}
.album .songs .found button:hover{background:#24282f}
.album .songs .found button.in{background:#203555}
.album .none{display:grid;gap:14px;justify-items:center;padding:12vh 20px;color:#b4becd;text-align:center}
.album .veil{position:absolute;inset:0;z-index:5;background:#0009;display:grid;place-items:center}
.album .veil.whole{display:flex;align-items:center;justify-content:center}
.album .chooser{background:#191c22;display:flex;flex-direction:column;gap:12px;width:600px;height:550px;padding:20px}
.album .chooser button{text-align:left}
@media(max-height:950px){
.album{gap:6px;padding:9px 22px}
.album header{padding-bottom:6px}
.album .sets{top:52px;left:22px}
.album .editor{gap:5px;padding-top:6px}
.album .wave{height:86px}
.album footer{padding-top:5px}
.album td{height:37px;padding:2px 6px}
.album td button{padding:3px 9px}
.album th{height:28px}
.album .fields label{gap:2px}
}
@media(min-height:1000px){.album{gap:18px;padding:24px 4%;font-size:16px}.album td{height:54px}.album .sets{left:4%;top:74px}.album .editor{gap:16px}.album .fields{justify-content:start;gap:20px}.album input:not(.fx-host *){width:120px}}

.album .desk{position:relative;display:flex;gap:14px;flex:1;min-height:0}
.album .list{overflow:auto;flex:1;min-height:0}
.album .processor{position:absolute;left:0;right:0;top:402px;bottom:0;display:flex;gap:14px;overflow:auto;border-top:1px solid #424a56}
.album .pinned{position:absolute;right:256px;bottom:0;width:min(850px,65vw);height:min(480px,60vh);overflow:auto;z-index:3;box-shadow:0 8px 30px #0009}
.album .panel{flex:1;min-width:0;overflow:auto;background:#141417}
.album .fx-host button.tool,.album button[data-fx-add]{background:#28303b!important;border:1px solid #475161!important;border-radius:5px;color:#f1f4fa;padding:5px 12px;font-size:14px!important;min-height:30px}
.album .fx-host [data-inserts]{margin-top:12px}
.album .fx-host [data-inserts]>div:first-child{top:-12px!important;height:32px!important}
.album .fx-host button.tool:hover{background:#345686!important}
.album .meter-bank{width:30%;min-width:335px;display:flex;flex-direction:column;gap:9px;padding:14px 10px;box-sizing:border-box;font-size:13px}
.album .meter-line,.album .lufs{display:flex;justify-content:space-between;align-items:center}
.album .meter-line span{width:66px}
.album .lufs{font-size:24px;padding-bottom:8px;border-bottom:1px solid #323a46}
.album .checklist{position:absolute;right:24px;bottom:62px;max-height:62%;width:min(760px,80vw);overflow:auto;padding:12px;background:#1b2028;z-index:8;box-shadow:0 5px 28px #0009}
.album .checklist button{width:100%;display:flex;text-align:left;gap:14px;margin:3px 0}
.album .checklist strong{min-width:176px}
.album .offline-detail{position:absolute;right:0;top:38px;width:380px;box-sizing:border-box;background:#212731;box-shadow:0 5px 24px #0009;z-index:7;padding:12px;max-height:260px;overflow:auto}
.album .offline-detail div{padding:5px;border-bottom:1px solid #373e48}
.album.editing .sidebar{max-height:395px}
.album.editing .spectrum{overflow:hidden}
/* The album matches the whole take at the transport. Its final
   limiter always prints at unity monitor gain. */
.album .panel[data-limit=true] [data-gate-control=match]{display:none}
.album.editing .processor{background:#131519;z-index:2}
.album .pinned .panel{height:100%}
.album .meter-line span{white-space:nowrap}
.album .meter-bank svg{flex:1;min-height:38px;max-height:116px}
.album .panel[data-limit=true] [data-gate-control=in_gain],.album .panel[data-limit=true] [data-gate-control=ceiling]{flex-basis:49%!important;background:#223044!important}
.album .panel[data-limit=true] [data-gate-control=in_gain] div,.album .panel[data-limit=true] [data-gate-control=ceiling] div{font-size:18px!important}
.album.editing .list{max-height:396px}
.album.editing td{height:36px}
.album.editing td small{display:inline;margin-left:6px}
@media(min-height:1100px){
.album.editing td{height:43px}
.album.editing .list,.album.editing .sidebar{max-height:466px}
.album .processor{top:475px}
.album.editing .wave{height:108px}
.album .meter-bank{gap:18px;font-size:16px;padding:24px}
.album .meter-line span{width:90px}
.album .lufs{font-size:32px}
}
@media(max-height:950px){
.album.editing .list,.album.editing .sidebar{max-height:322px}
.album.editing td{height:29px;padding:1px 5px;font-size:13px}
.album.editing td button{padding:2px 6px}
.album.editing .wave{height:32px}
.album.editing .processor{top:328px}
.album .meter-bank{gap:5px;padding:5px}
.album .lufs{font-size:19px;padding-bottom:3px}
.album.editing .editor button{padding:3px 8px}
.album.editing .editor input{padding:4px 7px}
.album.editing .sidebar{gap:4px!important}
.album.editing .spectrum svg{height:43px!important}
.album.editing .spectrum{font-size:11px!important}
.album.editing [data-limit=true] [data-effect-window]>div:last-child>div{padding:5px!important;gap:4px!important}
.album.editing [data-limit=true] [data-gate-control]{max-height:58px}
.album.editing .sidebar button{padding:4px 8px}
.album.editing .sidebar button.tool{padding:5px 12px}
}
"#;

fn sets(screen: &Screen) -> Result<Setlists, String> {
    let value = screen
        .run_request(actions::Action::Read(actions::read::ReadAction::GetSetlists))
        .map_err(|e| e.to_string())?
        .ok_or("No setlists")?;
    serde_json::from_value(value).map_err(|e| e.to_string())
}

/// The songs an album can be made of: the library's.
fn songs_there(screen: &Screen) -> Result<song::Library, String> {
    let read = actions::Action::Read(actions::read::ReadAction::GetLibrary { query: None });
    let answer = screen.run_request(read).map_err(|why| why.to_string())?;
    serde_json::from_value(answer.unwrap_or_default()).map_err(|why| why.to_string())
}

/// What pressing `song` in the list of songs does to the album: in at its
/// end, or, in already, out again.
fn pressed(set: &Setlist, song: &song::Song) -> SetlistAction {
    let there = set.songs().filter(|entry| entry.song() == Some(&song.id)).last();
    match there {
        Some(entry) => SetlistAction::RemoveEntry {
            setlist: set.id.clone(),
            entry: entry.id,
        },
        None => launcher_model::editing::add_song(set, song),
    }
}

/// The album called what's typed, if that's another name.
fn renamed(set: &Setlist, typed: &str) -> Option<SetlistAction> {
    let name = typed.trim();
    (!name.is_empty() && name != set.name).then(|| SetlistAction::RenameSetlist {
        setlist: set.id.clone(),
        name: name.to_owned(),
    })
}

/// What a new album is called: numbered, once there is a "New album".
fn new_name(there: &Setlists) -> String {
    let name = |n: usize| if n == 1 { "New album".to_owned() } else { format!("New album {n}") };
    (1..)
        .map(name)
        .find(|name| !there.setlists().any(|set| set.name == *name))
        .unwrap_or_default()
}

/// How loud a song still is where it ends (dB of full scale), when it stops
/// while it's playing: louder than −36 dB in its last fraction of a second,
/// with no fade to take it down.
fn stops_at(album: &setlist::AlbumTrack, measured: &render::AlbumMeasurement) -> Option<f64> {
    let end = measured.waveform.iter().rev().take(2).max()?;
    // The picture is drawn as the root of each peak.
    let db = 40. * (f64::from(*end) / 255.).log10();
    (album.fade_out_ms == 0 && db > -36.).then_some(db)
}

fn counted(songs: usize) -> String {
    format!("{songs} song{}", if songs == 1 { "" } else { "s" })
}

/// The album's songs chosen from the library, over the page: pressed in
/// the order they come.
#[component]
fn Songs(set: Setlist, there: Result<song::Library, String>, run: EventHandler<Vec<SetlistAction>>, on_close: EventHandler<()>) -> Element {
    let mut query = use_signal(String::new);
    let found = there.as_ref().map(|library| {
        let found = launcher_model::editing::search(library, &query(), usize::MAX, usize::MAX);
        found.into_iter().map(|placed| placed.song.clone()).collect::<Vec<_>>()
    });
    let place = |song: &song::Song| set.songs().position(|entry| entry.song() == Some(&song.id));
    // Its name as typed: it's the album's with whatever is pressed next.
    let mut typed = use_signal(|| set.name.clone());
    let named = use_callback({
        let set = set.clone();
        move |mut then: Vec<SetlistAction>| {
            then.splice(0..0, renamed(&set, &typed()));
            if !then.is_empty() {
                run.call(then);
            }
        }
    });
    let close = move || {
        named.call(vec![]);
        on_close.call(());
    };
    rsx! {
        div {class:"veil whole",onmousedown:move |e|e.stop_propagation(),onkeydown:move |e|{
            e.stop_propagation();
            if e.key()==Key::Named(NamedKey::Escape){close();}
        },
            div {class:"songs","data-album-songs":"",
                header {
                    label {style:"flex:1","Album"
                        input {style:"width:100%","data-album-name":"",value:"{typed}",oninput:move |e|typed.set(e.value())}
                    }
                    label {style:"flex:1","Find a song"
                        input {style:"width:100%",value:"{query}",onmounted:move |e|async move{let _=e.set_focus(true).await;},oninput:move |e|query.set(e.value())}
                    }
                }
                small {"Press the songs in the album's order. Press one again to take it out."}
                div {class:"found",
                    match &found {
                        Err(why)=>rsx!{span{class:"amber","{why}"}},
                        Ok(found) if found.is_empty()=>rsx!{span{"No songs found. A song is in the library once its folder is in your songs folder (Settings, Files)."}},
                        Ok(found)=>rsx!{for song in found.iter().cloned(){
                            {let (at,set)=(place(&song),set.clone());rsx!{
                                button {key:"{song.id.0}","data-song":"{song.id.0}",aria_pressed:at.is_some(),
                                    class:if at.is_some(){"in"}else{""},
                                    onclick:move |_|named.call(vec![pressed(&set,&song)]),
                                    span{style:"flex:0 0 26px;color:#a1adbf",if let Some(at)=at{"{at+1}"}}
                                    span{style:"flex:1;text-align:left","{song.title}"}
                                    small{{song.artist.clone().unwrap_or_default()}}
                                }
                            }}
                        }},
                    }
                }
                footer {span{style:"flex:1",{counted(set.songs().count())}} button {class:"primary","data-songs-done":"",onclick:move |_|close(),"Done"}}
            }
        }
    }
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
    "Start · m:ss",
    "End · m:ss",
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
        part.map(|p| clock(p.start)).unwrap_or_default(),
        part.map(|p| clock(p.end)).unwrap_or_default(),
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
            start: seconds(&start).ok_or("Enter a start time")?,
            end: seconds(&end).ok_or("Enter an end time")?,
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
    let mut album = setlist::AlbumTrack {
        masters: plan.album.masters.clone(),
        version_b: plan.album.version_b,
        other_drive: plan.album.other_drive,
        other_trim: plan.album.other_trim,
        other_ceiling: plan.album.other_ceiling,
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
    let slot = usize::from(album.version_b);
    if (album.drive_tenths_db != plan.album.drive_tenths_db || album.ceiling_tenths_db != plan.album.ceiling_tenths_db)
        && let Ok(mut chain) = serde_json::from_str(&album.masters[slot])
    {
        rack::output(&mut chain, &album, true);
        album.masters[slot] = serde_json::to_string(&chain).map_err(|e| e.to_string())?;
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

fn clock(t: f64) -> String {
    let ms = (t * 1000.).round() as u64;
    format!("{}:{:02}.{:03}", ms / 60000, (ms / 1000) % 60, ms % 1000)
}

fn seconds(text: &str) -> Option<f64> {
    let Some((minutes, rest)) = text.trim().split_once(':') else {
        return text.trim().parse().ok();
    };
    let sec = rest.parse::<f64>().ok()?;
    (0.0..60.)
        .contains(&sec)
        .then_some(f64::from(minutes.parse::<u32>().ok()?) * 60. + sec)
}

fn wave_path(levels: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut path = String::new();
    for (i, level) in levels.iter().enumerate() {
        let x = 1200. * (i as f64 + 0.5) / levels.len() as f64;
        let h = 48. * f64::from(*level) / 255.;
        let _ = write!(path, "M{x:.1} {:.1}v{:.1}", 50. - h, h * 2.);
    }
    path
}

#[component]
fn WavPicker(start: std::path::PathBuf, pick: EventHandler<Option<String>>) -> Element {
    crate::screen::use_dialog_keys();
    let mut folder = use_signal(|| start);
    let listing = use_memo(move || {
        let at = folder();
        let mut files = std::fs::read_dir(&at)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("wav")) && p.is_file())
            .collect::<Vec<_>>();
        files.sort();
        (crate::folder_pick::folders_in(&at), files)
    });
    let at = folder();
    let (dirs, files) = listing();
    rsx! {
        div {class:"veil",tabindex:"0",onmounted:move|e|async move{let _=e.set_focus(true).await;},
            onkeydown:move|e|{e.stop_propagation();if e.key()==Key::Named(NamedKey::Escape){pick.call(None)}},
            div {class:"chooser",
                section {strong {"Reference WAV"} div {style:"flex:1"} button {onclick:move |_|pick.call(None),"Cancel"}}
                section {
                    if let Some(up)=at.parent().map(std::path::Path::to_owned){button{onclick:move |_|folder.set(up.clone()),"↑"}}
                    "{at.display()}"
                }
                div {style:"display:grid;overflow:auto;",
                    for path in files {
                        button {onclick:move |_|pick.call(Some(path.display().to_string())),"{path.file_name().unwrap_or_default().to_string_lossy()}"}
                    }
                    for dir in dirs {
                        button {onclick:move |_|{let next=folder().join(&dir);folder.set(next);},"{dir}/"}
                    }
                }
            }
        }
    }
}

#[component]
fn Editor(
    set: Setlist,
    id: EntryId,
    measurement: Option<render::AlbumMeasurement>,
    ready: bool,
    playhead: Option<f64>,
    hold: EventHandler<bool>,
    listen: EventHandler<AlbumCommand>,
    commit: EventHandler<Result<Edit, String>>,
) -> Element {
    let Some(Piece::Song { part, plan, title, .. }) = set.entry(id).map(|e| &e.piece) else {
        return rsx! {};
    };
    let (from, to, last) = measurement.as_ref().map_or((0., 0., None), |m| (m.from, m.to, m.last_sound));
    let initial = fields(*part, &plan.album);
    let mut draft = use_signal(|| initial.clone());
    let mut typing = use_signal(|| false);
    let put_back = use_callback({
        let was = initial.clone();
        move |()| {
            draft.set(was.clone());
            typing.set(false);
        }
    });
    let saved = *part;
    let mut dragging = use_signal(|| None::<(usize, f64, f64)>);
    let mut width = use_signal(|| 1200.);
    let apply = use_callback({
        let set = set.clone();
        move |mut v: Fields| {
            typing.set(false);
            if v == initial {
                return;
            }
            // Display milliseconds, preserve untouched sub-millisecond bounds.
            if let Some(part) = saved {
                if v[0] == initial[0] {
                    v[0] = part.start.to_string();
                }
                if v[1] == initial[1] {
                    v[1] = part.end.to_string();
                }
            } else if to > from && v[0].is_empty() != v[1].is_empty() {
                if v[0].is_empty() {
                    v[0] = from.to_string();
                } else {
                    v[1] = to.to_string();
                }
            }
            let made = edit(&set, id, v);
            if made.is_err() {
                draft.set(initial.clone());
            }
            commit.call(made);
        }
    });

    let start = seconds(&draft.read()[0]).unwrap_or(from);
    let end = seconds(&draft.read()[1]).unwrap_or(to);
    let span = (to - from).max(0.001);
    let pos = |t: f64| ((t - from) / span).clamp(0., 1.) * 100.;
    let ms = |i: usize| draft.read()[i].parse::<f64>().unwrap_or(0.) / 1000.;
    let handles = [pos(start), pos(end), pos(start + ms(2)), pos(end - ms(3))];
    let preview = move |at: f64| {
        listen.call(AlbumCommand::Play {
            entry: Some(id.0),
            offset_s: (at - from).max(0.),
            matched: true,
        })
    };
    let mut update = move |x: f64| {
        if let Some((field, origin, value)) = dragging() {
            let delta = x - origin;
            let mut v = draft();
            if matches!(field, 5 | 6 | 9) {
                let (min, max) = match field {
                    5 => (-12., 24.),
                    6 => (-20., 0.),
                    _ => (-96., 0.),
                };
                let db = (value + delta / 8.).clamp(min, max);
                v[field] = format!("{db:.1}");
                if v != *draft.peek() {
                    apply.call(v.clone());
                }
            } else if field < 2 {
                let t = ((value + delta * span / width()) * 1000.).round() / 1000.;
                v = bound(v, from, to, t, field == 1);
            } else {
                let amount = if field == 4 {
                    delta * 10.
                } else {
                    delta * span / width() * if field == 2 { 1000. } else { -1000. }
                };
                v[field] = format!("{:.0}", (value + amount).clamp(0., if field == 4 { 600000. } else { span * 1000. }));
                if field == 4 {
                    v[8] = "0".into();
                }
            }
            draft.set(v);
        }
    };
    let title = setlist::song_name(title);
    rsx! {
        if typing(){
            crate::dialogs::Escape{close:move |_|put_back.call(())}
        }
        div {class:"editor",onmousemove:move|e|update(e.client_coordinates().x),
            onmouseup:move|e|{if dragging().is_some(){update(e.client_coordinates().x);dragging.set(None);apply.call(draft());hold.call(false);}},
            onmouseleave:move |_|{if dragging().is_some(){dragging.set(None);apply.call(draft());hold.call(false);}},
            section {
                strong {"{title}"}
                if let Some(db)=measurement.as_ref().and_then(|m|stops_at(&plan.album,m)){
                    span {class:"amber","Still playing where it ends ({db:.0} dB)"}
                }
                if let Some(t)=last.filter(|t|to-t>0.01){
                    span {class:"amber","{to-t:.2} s silent tail"}
                    button {onclick:move |_|apply.call(bound(draft(),from,to,t,true)),"End at last sound"}
                    button {disabled:!ready,onclick:move |_|preview(t-4.),"Hear last sound"}
                }
                div {style:"flex:1"}
                button {disabled:!ready,onclick:move |_|preview(start),"Hear start"}
                button {disabled:!ready,onclick:move |_|preview(end-4.),"Hear end"}
                button {onclick:move |_|{let mut v=draft();v[0].clear();v[1].clear();apply.call(v);},"Whole song"}
            }
            if let Some(m)=measurement{
                div {class:"wave",
                    onmounted:move|e|async move{if let Ok(r)=e.get_client_rect().await{width.set(r.size.width.max(1.));}},
                    onresize:move|e|if let Ok(r)=e.get_content_box_size(){width.set(r.width.max(1.));},
                    onmousedown:move|e|{if ready{listen.call(AlbumCommand::Play{entry:Some(id.0),offset_s:(e.element_coordinates().x/width()).clamp(0.,0.999999)*span,matched:false});}},
                    svg {width:"100%",height:"100%",view_box:"0 0 1200 100",preserve_aspect_ratio:"none",
                        path {d:"M0 50H1200",stroke:"#394659"}
                        path {d:wave_path(&m.waveform),stroke:"#67afff",stroke_width:"1.3"}
                        path {d:format!("M{} 100L{} 0M{} 0L{} 100",handles[0]*12.,handles[2]*12.,handles[3]*12.,handles[1]*12.),stroke:"#ffcf82",stroke_width:"1.5"}
                    }
                    for (i,label) in ["In","Out","Fade in","Fade out"].into_iter().enumerate(){
                        {
                            let value=match i{0=>start,1=>end,_=>ms(i)*1000.};
                            let x=handles[i];
                            let anchor=if i%2==0 {"left"}else{"right"};
                            let distance=if i%2==0{x}else{100.-x};
                            let side=if i<2{"bottom"}else{"top"};
                            rsx!{div {class:"handle",style:"{anchor}:{distance}%;{side}:0;",
                                onmousedown:move|e|{e.stop_propagation();e.prevent_default();dragging.set(Some((i,e.client_coordinates().x,value)));},"{label}"}}
                        }
                    }
                    if let Some(sec)=playhead{div {class:"needle",style:"left:{pos(from+sec)}%"}}
                }
            }
            section {class:"fields",
                for i in [0usize,1,2,3,4,8,9,5,6,7]{
                    {
                        let gap=ms(4)*1000.;
                        rsx!{
                            label {
                                if i==4 {span{class:"scrub",onmousedown:move|e|{e.prevent_default();dragging.set(Some((4,e.client_coordinates().x,gap)));},"↔ Gap (ms)"}}
                                else if matches!(i,5|6|9){
                                    span {class:"scrub",onmousedown:move|e|{
                                        e.prevent_default();
                                        let db=draft.peek()[i].parse().unwrap_or(if i==6{-1.}else{0.});
                                        hold.call(true);
                                        dragging.set(Some((i,e.client_coordinates().x,db)));
                                    },"↔ {LABELS[i]}"}
                                }
                                else {"{LABELS[i]}"}
                                input {style:if i==7 {"width:140px"}else{""},value:"{draft.read()[i]}",placeholder:if i<2{"Song"}else if i==5||i==6{"Default"}else{""},
                                    "data-album-field":"{i}","data-shows":"{draft.read()[i]}",
                                    oninput:move|e|{draft.write()[i]=e.value();typing.set(true);},
                                    onkeydown:move|e|match e.key(){
                                        Key::Named(NamedKey::Enter)=>{e.prevent_default();apply.call(draft());}
                                        // What was typed goes first, the page only after it.
                                        Key::Named(NamedKey::Escape) if typing()=>{e.prevent_default();e.stop_propagation();put_back.call(());}
                                        _=>{}
                                    },
                                    onblur:move |_|if dragging().is_none(){apply.call(draft());},
                                    ondoubleclick:move|e|if !e.modifiers().alt(){let mut v=draft();v[i]=fields(None,&Default::default())[i].clone();if i<2{v[0].clear();v[1].clear();}apply.call(v);}
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
fn median(mut levels: Vec<f64>) -> f64 {
    levels.retain(|v| v.is_finite() && *v > -100.);
    levels.sort_by(f64::total_cmp);
    let n = levels.len();
    if n == 0 { 0. } else { (levels[n / 2] + levels[(n - 1) / 2]) * 0.5 }
}

fn spectrum(report: &AlbumReport, selected: &render::AlbumMeasurement) -> Element {
    let songs = report
        .measured
        .iter()
        .filter(|m| m.entry.is_some_and(|id| !report.outdated.contains(&id)) && !m.spectrum.is_empty())
        .collect::<Vec<_>>();
    let reference = report.measured.iter().find(|m| m.entry.is_none());
    let average = (0..selected.spectrum.len())
        .map(|i| {
            let power = songs
                .iter()
                .filter_map(|m| m.spectrum.get(i))
                .map(|db| 10f64.powf(db / 10.))
                .sum::<f64>();
            10. * (power / songs.len().max(1) as f64).log10()
        })
        .collect::<Vec<_>>();
    let path = |v: &[f64]| {
        v.iter()
            .enumerate()
            .map(|(i, y)| format!("{},{} ", 2 + i * 25, (-y - 10.).clamp(1., 74.)))
            .collect::<String>()
    };
    rsx! {
        div{class:"spectrum",style:"width:236px;color:#a9b3c4;font-size:12px",
            span{style:"color:#69adff","Song"} "   /   Album"
            if reference.is_some(){span{style:"color:#eeba70","   /   Reference"}}
            svg {view_box:"0 0 230 76",width:"236",height:"76",style:"display:block;background:#101318;margin-top:5px",
                path{d:"M0 20H230M0 40H230M0 60H230M52 0V76M127 0V76M202 0V76",stroke:"#2b313a"}
                polyline{points:path(&average),stroke:"#a9b3c4",fill:"none"}
                if let Some(r)=reference{polyline{points:path(&r.spectrum),stroke:"#eeba70",fill:"none"}}
                polyline{points:path(&selected.spectrum),stroke:"#69adff",stroke_width:"2",fill:"none"}
            }
            div{style:"display:flex;justify-content:space-between",for f in ["31 Hz","125","1k","16k"]{span{"{f}"}}}
        }
    }
}

#[component]
pub(super) fn AlbumPage(on: EventHandler<Ask>, bounce: Option<render::BounceReport>) -> Element {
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
    let mut error = use_signal(String::new);
    let open_mix = use_callback({
        let screen = screen.clone();
        move |(setlist, from): (SetlistId, EntryId)| {
            // Apart from the window, which an album of ten songs held for
            // half a minute on a busy computer: the load is laid over it
            // meanwhile, and what's refused later is said there.
            screen.perform(setlist::PerformAction::OpenSetlist { setlist, from: Some(from) });
            if let Some(why) = screen.refused.peek().clone() {
                error.set(why);
                return;
            }
            on.call(Ask::Close);
            crate::launcher::recall(&screen, "Mix");
        }
    });
    let mut opened = use_signal(|| None::<u64>);
    let mut checking = use_signal(|| false);
    let clipboard = use_signal(|| None::<rack::CopyFx>);
    let mut selected = use_signal(|| None::<EntryId>);
    let mut gesture = use_signal(|| None::<usize>);
    let mut past = use_signal(Vec::<Edit>::new);
    let mut future = use_signal(Vec::<Edit>::new);
    let mut reference = use_signal(String::new);
    let mut offset = use_signal(|| 0.0f64);
    let mut sliding = use_signal(|| false);
    let mut timeline_width = use_signal(|| 1.);
    let mut ref_width = use_signal(|| 1.);
    let mut menu = use_signal(|| false);
    let mut picking = use_signal(|| false);
    let mut choosing = use_signal(|| None::<Result<song::Library, String>>);
    let mut compare = use_signal(|| false);
    let mut drag = use_signal(|| None::<(EntryId, usize, f64)>);
    let mut paused = use_signal(|| None::<(Option<u64>, f64, bool)>);
    let mut revision = use_signal(|| 0u64);
    let mut stored = use_signal(|| None::<AlbumReport>);
    let mut generation = use_signal(|| 0u64);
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
            futures_timer::Delay::new(std::time::Duration::from_millis(100)).await;
            let polling = status.peek().measuring
                || status.peek().cursor.is_some_and(|c| c.2)
                || (ticks % 3 == 0 && status.peek().preparing)
                || (ticks % 15 == 0 && !status.peek().measured.is_empty());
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
                        // A held parameter can have many live values,
                        // but its undo takes it back to the grab point.
                        let mut steps = past.write();
                        if let Some(n) = *gesture.peek()
                            && steps.len() > n
                        {
                            steps[n].undo = e.apply;
                        } else {
                            steps.push(e.reversed());
                        }
                    }
                    *generation.write() += 1;
                    stored.set(None);
                    library.set(sets(&screen));
                    audition.call(AlbumCommand::Read);
                    if gesture.peek().is_none() {
                        *revision.write() += 1;
                    }
                }
            }
        }
    });
    // The album itself: made, named, its songs put in and taken out.
    let make = use_callback({
        let screen = screen.clone();
        move |actions: Vec<SetlistAction>| {
            for action in actions {
                if let Err(why) = screen.run_request(actions::Action::Setlist(action)) {
                    error.set(why.to_string());
                    break;
                }
            }
            *generation.write() += 1;
            stored.set(None);
            library.set(sets(&screen));
            audition.call(AlbumCommand::Read);
            *revision.write() += 1;
        }
    });
    let choose_songs = use_callback({
        let screen = screen.clone();
        move |()| choosing.set(Some(songs_there(&screen)))
    });
    let new_album = use_callback(move |()| {
        let name = library.peek().as_ref().map_or_else(|_| "New album".into(), new_name);
        let new = launcher_model::editing::NewSet {
            name,
            kind: setlist::Kind::Studio,
            ..Default::default()
        };
        let made = library
            .peek()
            .as_ref()
            .ok()
            .and_then(|sets| launcher_model::editing::make(sets, &new));
        let Some((id, actions)) = made else { return };
        menu.set(false);
        make.call(actions);
        chosen.set(Some(id));
        selected.set(None);
        paused.set(None);
        past.write().clear();
        future.write().clear();
        status.set(AlbumReport::default());
        choose_songs.call(());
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
    let songs = current
        .into_iter()
        .flat_map(|s| s.entries.iter().enumerate())
        .filter(|(_, e)| e.song().is_some())
        .collect::<Vec<_>>();

    let planned_limit = songs
        .iter()
        .filter_map(|(_, e)| match &e.piece {
            Piece::Song { plan, .. } => plan.album.ceiling_tenths_db,
            _ => None,
        })
        .min()
        .map(|db| f64::from(db) / 10.);
    let lookup = screen.clone();
    let requested = id.clone();
    let edited = revision();
    use_effect(use_reactive!(|(requested, edited)| {
        let _ = edited;
        *generation.write() += 1;
        let ticket = *generation.peek();
        stored.set(None);
        if !requested.is_empty()
            && status.peek().measured.is_empty()
            && let Some(hub) = &lookup.platform.hub
        {
            let engine = hub.borrow().engine().clone();
            let job = std::thread::spawn(move || engine.previous_album(&requested));
            spawn(async move {
                while !job.is_finished() {
                    futures_timer::Delay::new(std::time::Duration::from_millis(75)).await;
                }
                if *generation.peek() == ticket {
                    stored.set(job.join().ok().flatten());
                }
            });
        }
    }));
    let mut report = status();
    let recalled = !report.preparing && report.measured.is_empty() && stored.read().as_ref().is_some_and(|saved| saved.setlist == id);
    if recalled && let Some(saved) = stored() {
        report = saved;
    }
    let center = median(
        report
            .measured
            .iter()
            .filter(|m| m.entry.is_some_and(|id| !report.outdated.contains(&id)))
            .map(|m| m.loudness.integrated_lufs)
            .collect(),
    );
    let busy = report.preparing;
    let ready = !recalled && !report.stale && report.setlist == id && !busy && report.error.is_none() && !report.measured.is_empty();
    let playback = report.cursor.filter(|(_, _, playing)| *playing);
    let active = playback.and_then(|(entry, _, _)| entry.map(EntryId));
    let focus = active.or(selected()).or_else(|| songs.first().map(|(_, e)| e.id));
    let index = songs.iter().position(|(_, e)| Some(e.id) == focus).unwrap_or(0);
    let focused = focus
        .filter(|_| report.setlist == id)
        .and_then(|id| report.measured.iter().find(|m| m.entry == Some(id.0)));
    let can_play = !recalled && focus.is_some_and(|id| !report.outdated.contains(&id.0)) && focused.is_some();
    let mut pos = 0.;
    let mut timeline = Vec::new();
    for (_, e) in &songs {
        if let Piece::Song { plan, .. } = &e.piece
            && let Some(m) = report.measured.iter().find(|m| m.entry == Some(e.id.0))
        {
            timeline.push((e.id, pos, m.to - m.from));
            pos += m.to - m.from + (f64::from(plan.album.gap_ms) - f64::from(plan.album.crossfade_ms)) / 1000.;
        }
    }
    let cursor = playback.or(paused());
    let head = cursor
        .and_then(|(id, t, _)| timeline.iter().find(|(e, _, _)| Some(e.0) == id).map(|(_, p, _)| p + t))
        .unwrap_or_default();
    let elapsed = clock(head);
    let has_levels = ready || recalled;
    let length = if has_levels { clock(report.duration) } else { "—".into() };
    let percent = if ready { head / report.duration.max(0.001) * 100. } else { 0. };
    let level = report
        .album
        .as_ref()
        .filter(|_| has_levels)
        .map_or_else(|| "—".into(), |l| format!("{:.1}", l.integrated_lufs));
    let peak = report
        .album
        .as_ref()
        .filter(|_| has_levels)
        .map_or_else(|| "—".into(), |l| format!("{:.1}", l.true_peak_dbtp));
    let mut play = move |entry: Option<u64>, offset_s: f64, matched: bool| {
        paused.set(None);
        compare.set(matched);
        if let Some(id) = entry {
            selected.set(Some(EntryId(id)));
        }
        audition.call(AlbumCommand::Play { entry, matched, offset_s });
    };
    let mut toggle = move || {
        if playback.is_some() {
            paused.set(playback);
            audition.call(AlbumCommand::Stop);
        } else if let Some((id, t, _)) = paused() {
            play(id, t, compare());
        } else if let Some(e) = focus {
            play(Some(e.0), 0., compare());
        }
    };
    let sheet = screen.render_sheet;
    let mut seen = use_signal(|| sheet.peek().album_key.0);
    let invoke = use_callback(move |key| match key {
        super::AlbumKey::Play => toggle(),
        // As its buttons: not while the album is prepared.
        super::AlbumKey::Undo if !busy => undo(),
        super::AlbumKey::Redo if !busy => redo(),
        super::AlbumKey::Undo | super::AlbumKey::Redo => {}
    });
    use_effect(move || {
        let (sequence, key) = sheet.read().album_key;
        if sequence != *seen.peek() {
            seen.set(sequence);
            invoke.call(key);
        }
    });
    let previous = index.checked_sub(1).map(|n| songs[n].1.id);
    let next = songs.get(index + 1).map(|(_, e)| e.id);
    let transition = focused.map_or(0., |m| (m.to - m.from - 5.).max(0.));
    let title = current.map_or("No album yet", |s| s.name.as_str());
    let why = report
        .error
        .clone()
        .or_else(|| all.as_ref().err().cloned())
        .unwrap_or_else(|| error.read().clone());
    let rack_set = id.clone();
    let refresh = use_callback(move |path: Option<String>| {
        *generation.write() += 1;
        stored.set(None);
        paused.set(None);
        audition.call(AlbumCommand::Prepare {
            setlist: id.clone(),
            reference: path,
        });
    });
    let reload = move || refresh.call((!reference().is_empty()).then_some(reference()));
    let mut choose = move |path: Option<String>| {
        picking.set(false);
        if let Some(path) = path {
            reference.set(path);
            offset.set(0.);
            reload();
        }
    };
    let reference_track = report.measured.iter().find(|m| m.entry.is_none());
    let mut ref_seek = move |x: f64, duration: f64| offset.set((x / ref_width()).clamp(0., 0.99999) * duration);
    let issues = current.map(|set| desk::warnings(set, &report)).unwrap_or_default();
    let start = screen.folder_to_start_in();
    let dialog = if choosing.read().is_some() {
        "choosing"
    } else if picking() {
        "picking"
    } else if checking() {
        "checking"
    } else if opened().is_some() {
        "opened"
    } else if menu() {
        "menu"
    } else {
        "page"
    };
    // After a move the arrow under the pointer may be disabled. Leave
    // the keyboard with the page so the next undo still reaches it.
    let mut page = use_signal(|| None::<std::rc::Rc<MountedData>>);
    let move_song = use_callback(move |(entry, edit)| {
        change.call((edit, 0));
        selected.set(Some(entry));
        if let Some(body) = page.peek().clone() {
            spawn(async move {
                let _ = body.set_focus(true).await;
            });
        }
    });
    let mut dismiss = move |()| match dialog {
        "choosing" => choosing.set(None),
        "picking" => picking.set(false),
        "checking" => checking.set(false),
        "opened" => opened.set(None),
        "menu" => menu.set(false),
        _ => on.call(Ask::Close),
    };
    rsx! {
        style {{STYLE}}
        // A new stack entry per layer, so releasing Escape after a list
        // goes away cannot dismiss the page underneath.
        for layer in [dialog] {
            crate::dialogs::Escape{key:"{layer}",close:dismiss}
        }
        div {class:if opened().is_some(){"album editing"}else{"album"},"data-album":"",tabindex:"0",
            onmounted:move|e|async move{page.set(Some(e.data()));let _=e.set_focus(true).await;},
            onmouseup:move |_|drag.set(None),
            onkeyup:move|e|e.stop_propagation(),onkeydown:move|e|{
                e.stop_propagation();
                if let Some(key)=super::AlbumKey::of(&e){
                    e.prevent_default();
                    if key!=super::AlbumKey::Play||!e.is_auto_repeating(){invoke.call(key);}
                }else if e.key()==Key::Named(NamedKey::Escape)&&!e.is_auto_repeating(){
                    dismiss(())
                }
            },
            header {
                button {class:"picker","data-albums":"",disabled:busy,onclick:move |_|menu.toggle(),"{title}   ▾"}
                if menu(){
                    div {class:"sets",
                        for set in list {
                            {let next=set.id.clone();rsx!{
                                button {onclick:move |_|{
                                    menu.set(false);chosen.set(Some(next.clone()));selected.set(None);paused.set(None);
                                    past.write().clear();future.write().clear();audition.call(AlbumCommand::Stop);
                                    status.set(AlbumReport::default());*revision.write()+=1;
                                },"{set.name}"}
                            }}
                        }
                        button {"data-new-album":"",onclick:move |_|new_album.call(()),"+ New album"}
                    }
                }
                if current.is_some(){button {disabled:busy,onclick:move |_|choose_songs.call(()),"Songs…"}}
                button {disabled:busy||past.read().is_empty(),onclick:move |_|undo(),"Undo"}
                button {disabled:busy||future.read().is_empty(),onclick:move |_|redo(),"Redo"}
                div {style:"flex:1"}
                div {class:"metric",small{"Duration"} "{length}"}
                div {class:"metric",small{"LUFS-I"} "{level}"}
                div {class:"metric",small{"Peak · dBTP"} "{peak}"}
                div {style:"flex:1"}
                span {class:"amber",style:"width:92px",if recalled{"Saved levels"}else if report.stale{"Out of date"}else if report.measuring{"Measuring…"}}
                button {class:"primary",style:"width:158px;white-space:nowrap",disabled:busy||songs.is_empty(),onclick:move |_|reload(),
                    if busy && report.progress.is_empty() {"Checking media…"}else if busy {"Preparing {report.measured.len()}/{songs.len()}"}else if report.stale||!report.measured.is_empty(){"Refresh"}else{"Prepare album"}}
                button {onclick:move |_|on.call(Ask::Back),"Back"}
                button {onclick:move |_|on.call(Ask::Close),"Close"}
            }
            if !why.is_empty(){button {class:"alert",role:"alert",onclick:move |_|{error.set(String::new());status.write().error=None;},"{why}   ×"}}
            section {
                button {disabled:previous.is_none(),onclick:move |_|if let Some(e)=previous{play(Some(e.0),0.,false);},"Previous"}
                button {style:"width:80px",class:"primary",disabled:songs.is_empty()||!can_play&&playback.is_none()&&paused().is_none(),onclick:move |_|toggle(),if playback.is_some(){"Pause"}else{"Play"}}
                button {disabled:next.is_none(),onclick:move |_|if let Some(e)=next{play(Some(e.0),0.,false);},"Next"}
                span {style:"width:92px;text-align:center","{elapsed}"}
                div {class:"timeline",
                    onmounted:move|e|async move{if let Ok(r)=e.get_client_rect().await{timeline_width.set(r.size.width.max(1.));}},
                    onresize:move|e|if let Ok(r)=e.get_content_box_size(){timeline_width.set(r.width.max(1.));},
                    onclick:move|e|if ready{
                        let at=(e.element_coordinates().x/timeline_width()).clamp(0.,0.999999)*pos;
                        if let Some((entry,start,_))=timeline.iter().rev().find(|(_,t,_)|at>=*t){play(Some(entry.0),at-start,false);}
                    },
                    div {style:"width:{percent}%"}
                }
                if let Some(level)=report.matched_lufs.filter(|_|playback.is_some()){span{"Matched {level:.1} LUFS"}}
                button {disabled:!ready||next.is_none(),onclick:move |_|if let Some(e)=focus{play(Some(e.0),transition,false);},"Last 5 s → Next"}
            }
            div {class:"desk",
            div {class:"list",
                if songs.is_empty(){
                    div {class:"none",
                        "An album is its songs in order: levelled against each other, with the gaps between them, exported as masters."
                        if current.is_some(){
                            button {class:"primary",onclick:move |_|choose_songs.call(()),"Choose its songs"}
                        }else{
                            button {class:"primary","data-album-start":"",onclick:move |_|new_album.call(()),"New album"}
                        }
                    }
                }
                table {
                    thead {tr {for (h,w) in [("#","4%"),("Song / master","21%"),("Time","10%"),("Transition","9%"),("Trim dB","7%"),("Δ median LU","10%"),("LUFS-I","6%"),("LUFS-S max","8%"),("dBTP","6%"),("Compare","12%"),("Order","7%")]{th {style:"width:{w}","{h}"}}}}
                    tbody {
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
                            let outdated=report.outdated.contains(&entry_id.0);
                            let available=m.is_some()&&!outdated;
                            let progress=report.progress.iter().find(|p|p.0==entry_id.0).map(|p|p.1);
                            let level=m.map_or(0.,|m|m.loudness.integrated_lufs-center);
                            let title=setlist::song_name(title);
                            let set=current.unwrap().id.clone();
                            rsx!{
                                tr {key:"{entry_id.0}","data-selected":if focus==Some(entry_id){"true"}else{"false"},
                                    onmousedown:move|e|if !busy{drag.set(Some((entry_id,position,e.client_coordinates().y)));},
                                    onmouseup:move|e|{
                                        if let Some((from,was,y))=drag() && was!=position && (e.client_coordinates().y-y).abs()>8. {
                                            let movement=|to|SetlistAction::MoveEntry{setlist:set.clone(),entry:from,to};
                                            change.call((Ok(Edit{apply:movement(position),undo:movement(was)}),0));selected.set(Some(from));
                                        }
                                    },
                                    td {if active==Some(entry_id) {"▶"}else{"{i+1:02}"}}
                                    td {onclick:move |_|{selected.set(Some(entry_id));paused.set(None);},"{title}"
                                        if opened().is_some(){
                                            if outdated{small{class:"amber"," · Out of date"}}
                                            else if let Some(seconds)=tail{small{class:"amber"," · {seconds:.1} s silent"}}
                                            else if let Some(m)=m.filter(|m|!m.unavailable.is_empty()){small{class:"amber"," · {m.unavailable.len()} offline"}}
                                        }
                                        else if outdated{small {class:"amber","Out of date"}}
                                        else if let Some(m)=m.filter(|m|!m.unavailable.is_empty()){small{class:"amber","{m.unavailable.len()} offline"}}
                                        else if !chain.is_empty(){small {"{chain}"}}
                                    }
                                    td {"{clock}" if let Some(seconds)=tail.filter(|_|opened().is_none()) {small {class:"amber","{seconds:.1} s silent"}}}
                                    td {if plan.album.crossfade_ms!=0||plan.album.gap_ms!=0{"{transition}"}}
                                    td {if trim!=0.{"{trim:.1}"}}
                                    td {
                                        if available {
                                            "{level:+.1}"
                                            div {class:"bar",style:"background:linear-gradient(90deg,#303945 49%,#adb9c9 49%,#adb9c9 51%,#303945 51%)",
                                                div {style:"margin-left:{50.+(level*6.).clamp(-50.,0.)}%;width:{(level.abs()*6.).min(50.)}%"}
                                            }
                                        }
                                        else if let Some(p)=progress{small {"{p}%"}div {class:"bar",div {style:"width:{p}%"}}}
                                    }
                                    td {{measure(|l|l.integrated_lufs)}} td {{measure(|l|l.short_term_max_lufs)}} td {{measure(|l|l.true_peak_dbtp)}}
                                    td {
                                        if outdated {button {disabled:busy,onclick:move |_|reload(),"Refresh"}}
                                        else {
                                            button {disabled:!available,onclick:move |_|play(Some(entry_id.0),0.,false),"Play"}
                                            button {disabled:!available,onclick:move |_|play(Some(entry_id.0),0.,true),"A/B"}
                                        }
                                    }
                                    td {
                                        button {aria_label:"Move {title} up","data-album-up":"{entry_id.0}",disabled:busy||up.is_none(),onclick:move |_|{move_song.call((entry_id,up.clone().ok_or("First song".into())));},"↑"}
                                        button {aria_label:"Move {title} down","data-album-down":"{entry_id.0}",disabled:busy||down.is_none(),onclick:move |_|{move_song.call((entry_id,down.clone().ok_or("Last song".into())));},"↓"}
                                    }
                                }
                            }
                        }
                    }
                    }
                }
            }
            if let (Some(set),Some(entry),Some(m))=(current,focus,focused){
                div {class:"sidebar",style:"display:flex;flex-direction:column;gap:12px;width:236px",
                    if !busy{
                        rack::Rack{key:"{rack_set}-{entry.0}",set:set.clone(),id:entry,original:m.rack.clone(),offline:m.unavailable.clone(),clipboard,opened,meters:desk::meters(&report),hold:move |held:bool|{gesture.set(held.then(||past.peek().len()));if !held{*revision.write()+=1;}},compare:move |_|{
                            if let Some((Some(id),time,_))=playback && id==entry.0 && !compare(){play(Some(id),time,true);}
                            else {compare.set(true);}
                        },commit:move|result|change.call((result,0))}
                    }
                    if !m.unavailable.is_empty(){desk::Offline{key:"{rack_set}-{entry.0}",slots:m.unavailable.clone()}}
                    if let Some(reason)=&m.printed{small{class:"amber","Printed · {reason}"}}
                    {spectrum(&report,m)}
                }
            }
            }
            if let (Some(set),Some(entry))=(current,focus){
                if !busy{
                    Editor {key:"{rack_set}-{entry.0}-{revision}",hold:move |held:bool|gesture.set(held.then(||past.peek().len())),set:set.clone(),id:entry,ready:can_play,measurement:focused.cloned(),
                        playhead:cursor.filter(|(id,_,_)|*id==Some(entry.0)).map(|(_,t,_)|t),
                        listen:move|command|if let AlbumCommand::Play{entry,offset_s,matched}=command{play(entry,offset_s,matched);},
                        commit:move|result|change.call((result,0))}
                }
            }
            footer {
                section {style:"flex:1",ondragover:move|e|e.prevent_default(),ondrop:move|e|{
                    e.prevent_default();e.stop_propagation();
                    if !busy && let Some(f)=e.files().first(){choose(Some(f.path().display().to_string()));}
                },
                    button {disabled:busy,onclick:move |_|picking.set(true),"Reference WAV…"}
                    if let Some(m)=reference_track{
                        {let duration=m.to;
                        let pos=100.*offset()/duration.max(0.001);
                        rsx!{
                            "{m.title}"
                            div {class:"wave",style:"height:39px;flex:1;max-width:620px;cursor:ew-resize",
                                onmounted:move|e|async move{if let Ok(r)=e.get_client_rect().await{ref_width.set(r.size.width.max(1.));}},
                                onresize:move|e|if let Ok(r)=e.get_content_box_size(){ref_width.set(r.width.max(1.));},
                                onmousedown:move|e|{sliding.set(true);ref_seek(e.element_coordinates().x,duration);},
                                onmousemove:move|e|if sliding(){ref_seek(e.element_coordinates().x,duration);},
                                onmouseup:move |_|sliding.set(false),onmouseleave:move |_|sliding.set(false),
                                svg {width:"100%",height:"100%",view_box:"0 0 1200 100",preserve_aspect_ratio:"none",path {d:wave_path(&m.waveform),stroke:"#74c9b0",stroke_width:"2"}}
                                div {class:"needle",style:"left:{pos}%"}
                            }
                            {clock(offset())}
                            button {disabled:!ready,onclick:move |_|play(None,offset(),true),"A/B"}
                        }}
                    }
                    if !reference().is_empty()||reference_track.is_some(){
                        button {disabled:busy,onclick:move |_|choose(Some(String::new())),"Clear"}
                    }
                }
                if let (Some(set),Some(entry))=(current,focus) {
                    {let set=set.id.clone();rsx!{button {"data-open-mix":"",disabled:busy,onclick:move |_|open_mix.call((set.clone(),entry)),"Open mix"}}}
                }
                button {"data-preflight":"",onclick:move |_|checking.toggle(),"Preflight · {issues.len()}"}
                if checking(){
                    div{class:"checklist","data-checklist":"",
                        if issues.is_empty(){"No warnings"}
                        for (entry,title,warnings) in issues{
                            button {onclick:move |_|{
                                if playback.is_some(){audition.call(AlbumCommand::Stop);}
                                selected.set(Some(entry));paused.set(None);checking.set(false);opened.set(None);
                            },strong{"{title}"} span{class:"amber","{warnings}"}}
                        }
                    }
                }
                div {class:"deliver", crate::delivery::Masters {bounce,album_page:true,album:current.map(|set|set.name.clone()).unwrap_or_default(),planned_limit,album_ready:ready}}
            }
            if picking(){WavPicker{start,pick:choose}}
            if let (Some(there),Some(set))=(choosing(),current){
                Songs {set:set.clone(),there,run:move |actions|make.call(actions),on_close:move |()|choosing.set(None)}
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

    #[test]
    fn album_clock_and_titles() {
        assert_eq!(seconds("2:29.428"), Some(149.428));
        assert_eq!(seconds("1:60"), None);
        assert_eq!(clock(119.9999), "2:00.000");
    }
}
