//! Shared phone and desktop panel, opened from Align Tracks.
use super::*;
use dioxus::prelude::*;
use serde_json::json;
use std::path::PathBuf;

const BUTTON: &str =
    "background:#333c4b;color:#eef3fb;padding:10px 13px;border-radius:6px;border:0;min-height:44px;min-width:44px;overflow-wrap:anywhere;";
const BLUE: &str = "min-height:44px;background:#276acb;color:white;padding:10px 16px;border-radius:6px;border:0;font-weight:600;";
const FLAT: &str = "min-width:44px;min-height:44px;padding:6px;border:0;background:transparent;color:#b8d7ff;font-size:15px;";
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Preview,
    Listen,
    Add,
}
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
    let mut drums = use_signal(Vec::<review::Drum>::new);
    let mut details = use_signal(|| false);
    let mut sounds = use_signal(|| None::<usize>);
    let mut routing = use_signal(|| false);
    let host = screen.platform.hub.as_ref().map(|h| h.borrow().engine().clone());
    let stop = host.clone();
    use_drop(move || {
        if let Some(engine) = stop {
            engine.audition.stop();
        }
    });
    let before = song.clone();
    let find_screen = screen.clone();
    let find_song = song.clone();
    let run = use_callback(move |mode: Mode| {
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
        let host = host.clone();
        let gen_rate = host.as_ref().map(|e| (e.audition.stop(), e.audition.rate));
        let path = preset();
        let rows = drums();
        let id = selected();
        let measured = measure();
        let saved = screen.platform.hub.as_ref().and_then(|h| h.borrow().session_folder());
        busy.set(true);
        message.set(String::new());
        let work = move || -> Result<_, String> {
            let mut plan = build(&copy, &args, &folder)?;
            let group = group(&copy, id)?;
            if mode == Mode::Preview || old.as_ref() != Some(&plan.token) {
                let pads = review::rows(&copy, group, &path, &plan, measured)?;
                return Ok((plan, Some(pads), None));
            }
            // A different recording has its own attack and polarity. Measure
            // the new choice at unity before the fader trims the match.
            let selected_kit = tempfile::tempdir().map_err(|e| e.to_string())?;
            if measured && rows.iter().any(|d| d.choice != 0) {
                let mut choices = rows.clone();
                for drum in &mut choices {
                    drum.on = true;
                    drum.db = 0.;
                }
                let file = selected_kit.path().join("Selected.signalpreset");
                std::fs::write(&file, review::customized(&path, &choices)?).map_err(|e| e.to_string())?;
                let mut updated = args.clone();
                updated["preset"] = json!(file);
                plan = build(&copy, &updated, &folder)?;
            }
            if mode == Mode::Listen {
                let (_, rate) = gen_rate.ok_or("Listen on the computer running the song.")?;
                let temp = tempfile::tempdir().map_err(|e| e.to_string())?;
                review::apply_sound(&mut plan, &path, &rows, temp.path())?;
                let clip = review::listen(&copy, group, &folder, &plan, rate)?;
                return Ok((plan, None, Some(clip)));
            }
            if rows.iter().any(|d| !d.on || d.db != 0. || d.choice != 0) {
                review::apply_sound(&mut plan, &path, &rows, &saved.ok_or("Save the song before adding a custom kit.")?)?;
            }
            Ok((plan, None, None))
        };
        std::thread::spawn(move || drop(tx.send(work())));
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
                Ok((mut plan, Some(pads), _)) => {
                    if mode != Mode::Preview {
                        message.set("The preview changed. Check it again.".into());
                    }
                    for line in &mut plan.lines {
                        *line = line.replace(
                            &preset().display().to_string(),
                            &preset().file_name().unwrap_or_default().to_string_lossy(),
                        );
                    }
                    drums.set(pads);
                    preview.set(Some((plan.token, plan.lines)));
                }
                Ok((_, _, Some(clip))) => {
                    if let (Some(engine), Some((gen_id, _))) = (host, gen_rate) {
                        if let Err(reason) = engine.audition.play(gen_id, clip) {
                            message.set(reason)
                        } else {
                            message.set("Live drums first, then the same part with the kit.".into())
                        }
                    }
                }
                Ok((plan, _, _)) => {
                    let mut refused = screen.refused;
                    refused.set(None);
                    screen.run_actions(plan.actions);
                    if let Some(reason) = refused.peek().clone() {
                        message.set(reason);
                    } else {
                        applied.set(true);
                    }
                }
            }
        });
    });
    rsx! {
        div{"data-kit-panel":"yes",style:"width:704px;max-width:96%;max-height:94%;box-sizing:border-box;overflow:auto;background:#1c222d;border:1px solid #3c475a;border-radius:12px;color:#eef3fb;padding:18px;font:14px sans-serif;line-height:1.45;",
            div{style:"{ROW} justify-content:space-between;",
                strong{style:"font-size:19px;","Kit on the hits"}
                button{"data-kit-applied":"{applied}",style:FLAT,onclick:move |_|open.set(false),if applied(){"Done"}else{"Cancel"}}
            }
            div{style:"color:#9fc6fa;margin:10px 0;","{label}"}
            if busy(){div{"Checking samples and close mics…"}}
            else if let Some((_,lines))=preview(){
                div{"data-kit-preview":"yes",style:"max-height:55vh;overflow:auto;",
                    for (i,drum) in drums().into_iter().enumerate(){
                        div{"data-kit-drum":"{i}",style:"padding:8px 0;border-top:1px solid #3a4351;",
                            div{style:"{ROW}",
                                div{style:"width:102px;",
                                    strong{style:"font-size:16px;","{drum.name}"}
                                    div{style:"color:#a4b1c4;","{drum.hits} hits"}
                                }
                                div{style:"display:flex;align-items:center;flex:1;min-width:195px;",
                                    button{style:"{FLAT} font-size:24px;",disabled:applied()||drum.sounds.len()<2,onclick:move |_|drums.write()[i].step(-1),"‹"}
                                    button{style:"{FLAT} flex:1;overflow-wrap:anywhere;",disabled:applied(),onclick:move |_|sounds.set(if sounds()==Some(i){None}else{Some(i)}),"{drum.sounds[drum.choice].name}"}
                                    button{"data-kit-next":"{i}",style:"{FLAT} font-size:24px;",disabled:applied()||drum.sounds.len()<2,onclick:move |_|drums.write()[i].step(1),"›"}
                                }
                                div{style:"display:flex;align-items:center;gap:8px;flex:1;justify-content:space-between;min-width:284px;",
                                    Level{db:drum.db,active:drum.on&&!applied(),changed:move|value|drums.write()[i].db=value}
                                    span{style:"color:#bfd0e6;min-width:64px;text-align:center;",if drum.db==0.{if measure()&&drum.matched{"Matched"}else{"Default"}}else{{format!("{:+.1} dB",drum.db)}}}
                                    button{"data-kit-toggle":"{i}",style:FLAT,disabled:applied(),onclick:move |_|{let mut rows=drums.write();rows[i].on=!rows[i].on;},if drum.on{span{style:"color:#89e0b4;","On"}}else{"Off"}}
                                }
                            }
                            if sounds()==Some(i){
                                for (index,sound) in drum.sounds.iter().enumerate(){
                                    button{style:BUTTON,onclick:move |_|{drums.write()[i].choice=index;sounds.set(None);},"{sound.name}"}
                                }
                            }
                            if !drum.attention.is_empty(){div{style:"color:#ffcf8d;","{drum.attention}"}}
                        }
                    }
                    if details(){div{"data-kit-details":"yes",style:"color:#aebacf;font-size:13px;",
                        for line in lines{div{style:"border-top:1px solid #364050;padding:7px 0;overflow-wrap:anywhere;","{line}"}}
                    }}
                }
                div{style:"{ROW} border-top:1px solid #3a4351;padding-top:8px;",
                    button{style:FLAT,onclick:move |_|details.toggle(),if details(){"Hide details"}else{"Details"}}
                    if !applied(){
                        button{style:FLAT,onclick:move |_|{preview.set(None);details.set(false);sounds.set(None);},"Back"}
                        div{style:"flex:1;"}
                        button{"data-kit-listen":"yes",style:BUTTON,onclick:move |_|run.call(Mode::Listen),"Listen"}
                        button{"data-kit-apply":"yes",style:BLUE,disabled:!drums().iter().any(|d|d.on),onclick:move |_|run.call(Mode::Add),"Add kit"}
                    }else{span{"Kit added. Undo restores the song."}}
                }
            }else if let Err(reason)=chosen{
                div{"{reason}"}
                if groups.is_empty(){button{"data-find-hits":"yes",style:BLUE,onclick:move |_|match review::find(&find_song){
                    Ok(steps)=>{open.set(false);find_screen.run_actions(steps)}
                    Err(e)=>message.set(e)
                },"Find the hits"}}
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
                button{style:FLAT,onclick:move |_|routing.toggle(),"Details"}
                if routing() || routes().iter().any(|r|r.track==0){
                div{style:"margin:14px 0 6px;color:#a8b8cf;","Stereo outputs"}
                for (i,r) in routes().iter().enumerate(){
                    div{style:"{ROW} margin:5px 0;",
                        span{style:"min-width:86px;","Output {r.output}  →"}
                        button{style:BUTTON,onclick:move |_|picking.set(Some(i)),{song.tracks.get(TrackId(r.track)).map(|t|t.name.clone()).unwrap_or_else(||"Choose track…".into())}}
                    }
                }
                }
                div{style:"{ROW} margin:14px 0;",
                    button{style:BUTTON,onclick:move |_|measure.toggle(),if measure(){"✓ "} "Match the live drums"}
                    button{style:BUTTON,onclick:move |_|repair.toggle(),if repair(){"✓ "} "Repair late kick markers"}
                }
                for t in song.tracks.all().iter().filter(|t|song.items.on(t.id).any(project::prints::printed)){
                    button{style:BUTTON,onclick:{let id=t.id.0;move |_|{if !mutes.write().remove(&id){mutes.write().insert(id);}}},if mutes().contains(&t.id.0){"✓ "}"Mute print · {t.name}"}
                }
                div{style:"margin-top:14px;",button{"data-kit-review":"yes",style:BLUE,onclick:move |_|run.call(Mode::Preview),"Preview kit"}}
            }
            if !message().is_empty(){div{style:"color:#ffbd8a;margin-top:10px;","{message}"}}
        }
    }
}

#[component]
fn Level(db: f32, active: bool, changed: EventHandler<f32>) -> Element {
    let mut dragging = use_signal(|| false);
    let left = (db + 30.) * 4.;
    let fill = if active { "#84bfff" } else { "#7e8995" };
    let set = move |x: f64| {
        if active {
            changed.call(((((x as f32 - 8.) / 4. - 30.) * 2.).round() / 2.).clamp(-30., 6.));
        }
    };
    rsx! {
        div{"data-kit-level":"{db}",role:"slider",aria_label:"Drum level",aria_valuenow:"{db}",aria_valuemin:"-30",aria_valuemax:"6",tabindex:0,
            style:"position:relative;flex:none;width:160px;height:44px;touch-action:none;cursor:ew-resize;",
            onpointerdown:move |e|{dragging.set(true);set(e.element_coordinates().x);},
            onpointermove:move |e|if dragging(){set(e.element_coordinates().x);},
            onpointerleave:move |_|dragging.set(false),
            onpointerup:move |_|dragging.set(false),
            onpointercancel:move |_|dragging.set(false),
            ondoubleclick:move |_|if active{changed.call(0.)},
            onkeydown:move |e|if active{match e.key().to_string().as_str(){
                "ArrowLeft"|"ArrowDown"=>changed.call((db-0.5).max(-30.)),
                "ArrowRight"|"ArrowUp"=>changed.call((db+0.5).min(6.)),
                "Home"=>changed.call(0.),
                _=>return,
            }e.stop_propagation();},
            div{style:"pointer-events:none;position:absolute;left:8px;right:8px;top:20px;height:4px;border-radius:2px;background:#465567;"}
            div{style:"pointer-events:none;position:absolute;left:8px;top:20px;height:4px;border-radius:2px;background:{fill};width:{left}px;"}
            div{style:"pointer-events:none;position:absolute;left:127px;top:11px;width:2px;height:22px;background:#8492a5;"}
            div{style:"pointer-events:none;position:absolute;left:{left}px;top:14px;width:16px;height:16px;border-radius:8px;background:{fill};"}
        }
    }
}
