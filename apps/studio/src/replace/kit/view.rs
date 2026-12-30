//! Shared phone and desktop panel, opened from Align Tracks.
use super::*;
use dioxus::prelude::*;
use serde_json::json;
use std::path::PathBuf;

const BUTTON: &str =
    "background:#333c4b;color:#eef3fb;padding:10px 13px;border-radius:6px;border:0;min-height:38px;overflow-wrap:anywhere;";
const BLUE: &str = "background:#276acb;color:white;padding:10px 16px;border-radius:6px;border:0;font-weight:600;";
const ROW: &str = "display:flex;align-items:center;flex-wrap:wrap;gap:8px;";

fn files(at: &Path) -> Vec<PathBuf> {
    let mut paths: Vec<_> = std::fs::read_dir(at)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|p| {
            p.file_name().is_some_and(|s| !s.to_string_lossy().starts_with('.'))
                && (p.extension().is_some_and(|s| s == "signalpreset") || p.is_dir())
        })
        .collect();
    paths.sort_by_key(|p| (p.is_dir(), p.clone()));
    paths
}

#[component]
pub(crate) fn Panel() -> Element {
    crate::screen::use_dialog_keys();
    let screen: crate::screen::Screen = use_context();
    let mut open = screen.align;
    let song = use_hook(|| std::rc::Rc::new(screen.project.peek().clone()));
    let folder = use_hook(|| {
        screen
            .platform
            .hub
            .as_ref()
            .and_then(|h| h.borrow().session_folder())
            .unwrap_or_else(|| screen.folder_to_start_in())
    });
    let mut at = use_signal(|| folder.clone());
    let mut selected = use_signal(|| group(&song, None).ok().map(|g| g.id.0));
    let mut preset = use_signal(PathBuf::new);
    let mut routes = use_signal(Vec::<Route>::new);
    let mut picking = use_signal(|| None::<usize>);
    let mut mutes = use_signal(BTreeSet::<u64>::new);
    let mut repair = use_signal(|| true);
    let mut measure = use_signal(|| true);
    let mut busy = use_signal(|| false);
    let mut message = use_signal(String::new);
    let mut preview = use_signal(|| None::<(String, Vec<String>)>);
    let mut applied = use_signal(|| false);
    let groups = song.editing.groups().iter().filter(|g| !g.events.is_empty()).collect::<Vec<_>>();
    let chosen = group(&song, selected());
    let label = chosen
        .as_ref()
        .map(|g| format!("{}  ·  {} markers", g.name, g.events.len()))
        .unwrap_or_default();
    let args = json!({"group":selected(),"preset":preset(),"routes":routes(),"repair":repair(),"measure":measure(),"mute_prints":mutes()});
    let before = song.clone();
    let run = move |_| {
        if busy() {
            return;
        }
        let old = preview().map(|p| p.0);
        let (tx, rx) = std::sync::mpsc::channel();
        let copy = (*before).clone();
        let args = args.clone();
        let folder = folder.clone();
        let screen = screen.clone();
        let before = before.clone();
        busy.set(true);
        message.set(String::new());
        std::thread::spawn(move || drop(tx.send(build(&copy, &args, &folder))));
        spawn(async move {
            let result = loop {
                match rx.try_recv() {
                    Ok(v) => break v,
                    Err(std::sync::mpsc::TryRecvError::Empty) => futures_timer::Delay::new(std::time::Duration::from_millis(30)).await,
                    Err(_) => break Err("Measurement interrupted".into()),
                }
            };
            busy.set(false);
            if *screen.project.peek() != *before {
                message.set("The song changed. Close and reopen to measure again.".into());
                return;
            }
            match result {
                Err(e) => message.set(e),
                Ok(plan) if old.as_ref() == Some(&plan.token) => {
                    let mut refused = screen.refused;
                    refused.set(None);
                    screen.run_actions(plan.actions);
                    if let Some(reason) = refused.peek().clone() {
                        message.set(reason);
                    } else {
                        applied.set(true);
                    }
                }
                Ok(mut plan) => {
                    for line in &mut plan.lines {
                        *line = line.replace(
                            &preset().display().to_string(),
                            &preset().file_name().unwrap_or_default().to_string_lossy(),
                        );
                    }
                    if old.is_some() {
                        message.set("The preview changed. Check it again.".into());
                    }
                    preview.set(Some((plan.token, plan.lines)));
                }
            }
        });
    };
    let heading = if applied() {
        "Kit on the hits · Result"
    } else if preview().is_some() {
        "Kit on the hits · Preview"
    } else {
        "Kit on the hits"
    };
    rsx! {
        div{"data-kit-panel":"yes",style:"width:600px;max-width:94%;max-height:92%;box-sizing:border-box;overflow:auto;background:#1c222d;border:1px solid #3c475a;border-radius:12px;color:#eef3fb;padding:18px;font:14px sans-serif;line-height:1.45;",
            div{style:"{ROW} justify-content:space-between;",
                strong{style:"font-size:19px;","{heading}"}
                button{"data-kit-applied":"{applied}",style:BUTTON,onclick:move |_|open.set(false),if applied(){"Done"}else{"Cancel"}}
            }
            div{style:"color:#9fc6fa;margin:10px 0;","{label}"}
            if busy(){div{"Checking samples and close mics…"}}
            else if let Some((_,lines))=preview(){
                div{"data-kit-preview":"yes",style:"max-height:52vh;overflow:auto;",
                    for line in lines{div{style:"border-top:1px solid #364050;padding:7px 0;overflow-wrap:anywhere;","{line}"}}
                }
                if !applied(){div{style:"{ROW} margin-top:14px;",
                    button{style:BUTTON,onclick:move |_|preview.set(None),"Back"}
                    button{"data-kit-apply":"yes",style:BLUE,onclick:run,"Apply kit"}
                    span{style:"color:#afbbcb;","One undo restores the song."}
                }}
            }else if let Err(reason)=chosen{
                div{"{reason}"}
                for g in groups{button{style:BUTTON,onclick:{let id=g.id.0;move |_|selected.set(Some(id))},"{g.name}"}}
            }else if preset().as_os_str().is_empty(){
                div{style:"margin:10px 0;","Choose a kit preset"}
                div{style:"{ROW} overflow-wrap:anywhere;",
                    button{style:BUTTON,onclick:move |_|{at.write().pop();},"Up"}
                    {at().display().to_string()}
                }
                div{style:"display:flex;flex-direction:column;gap:5px;margin-top:8px;max-height:48vh;overflow:auto;",
                    for path in files(&at()){
                        {let dir=path.is_dir();let name=path.file_name().unwrap_or_default().to_string_lossy().to_string();let song=song.clone();
                        rsx!{button{style:"{BUTTON} text-align:left;", "data-kit-file":"{name}",onclick:move |_|{
                            if dir{at.set(path.clone());return}
                            match sampler_bank::PresetSpec::from_file(&path).map_err(|e|e.to_string()).and_then(|p|Ok(measure::suggest(&song,group(&song,selected())?,&p))){
                                Ok(suggestions)=>{routes.set(suggestions);preset.set(path.clone());message.set(String::new());}
                                Err(e)=>message.set(e)
                            }
                        },if dir{"{name}  /"}else{"{name}"}}}}
                    }
                }
            }else if let Some(i)=picking(){
                button{style:BUTTON,onclick:move |_|picking.set(None),"Back"}
                div{"Choose the destination for output {routes()[i].output}"}
                for t in song.tracks.all(){
                    button{style:"{BUTTON} display:block;margin-top:4px;width:100%;text-align:left;",onclick:{let id=t.id.0;move |_|{routes.write()[i].track=id;picking.set(None);}},"{t.name} · {t.id.0}"}
                }
            }else{
                button{style:BUTTON,onclick:move |_|preset.set(PathBuf::new()),{preset().file_name().unwrap_or_default().to_string_lossy().to_string()} " · Change"}
                div{style:"margin:14px 0 6px;color:#a8b8cf;","Stereo outputs"}
                for (i,r) in routes().iter().enumerate(){
                    div{style:"{ROW} margin:5px 0;",
                        span{style:"min-width:86px;","Output {r.output}  →"}
                        button{style:BUTTON,onclick:move |_|picking.set(Some(i)),{song.tracks.get(TrackId(r.track)).map(|t|t.name.clone()).unwrap_or_else(||"Choose track…".into())}}
                    }
                }
                div{style:"{ROW} margin:14px 0;",
                    button{style:BUTTON,onclick:move |_|measure.toggle(),if measure(){"✓ "} "Match timing, level and polarity"}
                    button{style:BUTTON,onclick:move |_|repair.toggle(),if repair(){"✓ "} "Repair late kick markers"}
                }
                for t in song.tracks.all().iter().filter(|t|song.items.on(t.id).any(project::prints::printed)){
                    button{style:BUTTON,onclick:{let id=t.id.0;move |_|{if !mutes.write().remove(&id){mutes.write().insert(id);}}},if mutes().contains(&t.id.0){"✓ "}"Mute print · {t.name}"}
                }
                div{style:"margin-top:14px;",button{"data-kit-review":"yes",style:BLUE,onclick:run,"Preview kit"}}
            }
            if !message().is_empty(){div{style:"color:#ffbd8a;margin-top:10px;","{message}"}}
        }
    }
}
