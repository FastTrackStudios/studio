//! One transfer planner shared by the preview window and the agent.
pub(crate) mod items;
mod mix;
use architect_surface::{Class, Effect, Fault, Op, Surface};
use dioxus::prelude::*;
use mixer_view_model::transfer::{self, Mapping, PARTS};
use project::ProjectState;
use serde_json::{Value, json};
use std::{path::Path, sync::Arc};
use track::TrackId;

pub(crate) fn load(path: &str) -> Result<ProjectState, String> {
    let file = Path::new(path.trim());
    if file.extension().and_then(|x| x.to_str()) != Some("session") || !file.is_file() {
        return Err("Choose a saved .session file".into());
    }
    session_text::from_text(&std::fs::read_to_string(file).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}

fn title(song: &ProjectState, id: TrackId) -> String {
    format!("#{}  {}", id.0, transfer::label(song, id))
}

const SCOPE: &str = "Replace selected settings on matched strips. Effects include input chains. Sends include hardware and parent routing. Items and automation stay local. Folders move only when selected.";

// The local undo stack belongs to this window. A mark in the song's own
// history survives reopening. Offer it here only while the complete result
// still matches, so a later edit won't be taken back with the mix.
fn result_key(state: &ProjectState) -> Result<String, String> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hash = DefaultHasher::new();
    serde_json::to_vec(state).map_err(|e| e.to_string())?.hash(&mut hash);
    Ok(format!("Before mix copy {:016x} ", hash.finish()))
}

fn checkpoint(before: &ProjectState, plan: &transfer::Plan) -> Result<String, String> {
    let after = before.apply_all(&plan.actions).map_err(|e| e.to_string())?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| e.to_string())?;
    Ok(format!("{}{}", result_key(&after)?, now.as_nanos()))
}

fn recovery(screen: &crate::screen::Screen) -> Option<String> {
    let value = screen
        .run_request(actions::Action::ProjectHistoryRead(history::HistoryQuery::ListHistory {
            offset: 0,
            limit: Some(100),
        }))
        .ok()??;
    let key = result_key(&screen.project.peek()).ok()?;
    value["history"]["moments"]
        .as_array()?
        .iter()
        .filter_map(|m| m["name"].as_str())
        .find(|name| name.starts_with(&key))
        .map(str::to_owned)
}

fn checked_history(screen: &crate::screen::Screen, action: history::HistoryAction) -> Result<(), String> {
    use project::Project;
    let engine = screen.platform.hub.as_ref().ok_or("No local history")?.borrow().engine().clone();
    if engine.project.state() != *screen.project.peek() {
        return Err("Song changed. Wait for the mix to sync.".into());
    }
    screen
        .run_request(actions::Action::ProjectHistory(action))
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[component]
pub(crate) fn Dialog(mut open: Signal<bool>) -> Element {
    crate::screen::use_dialog_keys();
    let screen: crate::screen::Screen = use_context();
    let mut path = use_signal(String::new);
    let mut source = use_signal(|| None::<Arc<ProjectState>>);
    let mut problem = use_signal(String::new);
    let mut mapping = use_signal(Mapping::new);
    let mut performances = use_signal(|| false);
    let mut archive = use_signal(Vec::<TrackId>::new);
    let mut parts = use_signal(|| [true, true, false, false, true, true, false]);
    let mut entries = use_signal(std::collections::BTreeMap::<TrackId, [String; 2]>::new);
    let mut options = use_signal(mix::Options::default);
    let mut choosing = use_signal(|| None::<TrackId>);
    let mut search = use_signal(String::new);
    let current = screen.project;
    let recover = screen.clone();
    let available = use_hook(|| recovery(&recover));
    let read = move |_| match load(&path.peek()) {
        Ok(song) => {
            entries.write().clear();
            archive.set(Vec::new());
            mapping.set(if performances() {
                Mapping::new()
            } else {
                let map = mix::suggest(&song, &current.peek());
                options.set(mix::Options {
                    groups: Some(mix::defaults(&song, &current.peek(), &map)),
                    ..Default::default()
                });
                map
            });
            source.set(Some(Arc::new(song)));
            problem.set(String::new());
            choosing.set(None);
        }
        Err(why) => {
            source.set(None);
            problem.set(why);
        }
    };
    let target = current.read();
    let song = source();
    let planned = song.as_ref().map(|song| {
        if performances() {
            items::plan(song, &target, &path.read(), &mapping.read(), &archive.read())
        } else {
            let mut opts = options();
            let map = mix::selected(song, &mapping.read(), &opts.groups.clone().unwrap_or_default());
            opts.levels = entries
                .read()
                .iter()
                .filter(|(id, _)| map.contains_key(id))
                .map(|(&id, pair)| (id, pair.each_ref().map(|v| v.trim().parse().ok())))
                .collect();
            mix::plan(song, &target, &map, &parts(), &opts)
        }
    });
    let mut rows = Vec::new();
    if let Some(song) = &song {
        for t in song.tracks.all() {
            let id = t.id;
            let to = mapping.read().get(&id).copied();
            let left = title(song, id);
            let on = options.read().groups.as_ref().is_some_and(|g| g.contains(&mix::group(song, id)));
            let levels = entries.read().get(&id).cloned();
            let right = if archive.read().contains(&id) {
                "Muted copy".into()
            } else {
                to.map_or_else(
                    || if performances() { "Skip".into() } else { "Unmatched".into() },
                    |id| title(&target, id),
                )
            };
            rows.push(rsx!{
                div {key:"{id.0}",style:"display:flex;align-items:center;gap:12px;border-bottom:1px solid #30343b;padding:4px;",
                    span {style:"flex:1;", "{left}"}
                    if !performances() && on && to.is_some(){
                        button {style:if levels.is_some(){"background:#255db7;"}else{""},onclick:move |_|entries.with_mut(|v|{if v.remove(&id).is_none(){v.insert(id,Default::default());}}),"Match input level"}
                        if let Some(ref pair)=levels {
                            for (i,label) in ["Source input RMS dBFS","Target raw RMS dBFS"].into_iter().enumerate(){
                                span {if i==0{"From"}else{"To"}}
                                input {style:"width:78px;height:32px;",title:"{label}",placeholder:"dBFS",value:"{pair[i]}",oninput:move |e|entries.with_mut(|v|v.entry(id).or_default()[i]=e.value())}
                            }
                            if let [Ok(from),Ok(to)]=pair.each_ref().map(|v|v.trim().parse::<f64>()){span { {format!("{:+.2} dB",from-to)} }}
                        }
                    }
                    button {style:"width:33%;text-align:left;",onclick:move |_|{search.set(String::new());choosing.set(Some(id));},"{right}"}
                }
            });
        }
    }
    rsx! {
        div {style:"position:fixed;inset:0;background:#0009;z-index:9999;display:flex;align-items:center;justify-content:center;color:#eee;font-size:13px;",
            onkeydown:move |e|{e.stop_propagation();if e.key().to_string()=="Escape"{if choosing.peek().is_some(){choosing.set(None);}else{open.set(false);}}},
            components::OnTop {on_close:move |()|if choosing.peek().is_some(){choosing.set(None);}else{open.set(false);}}
            div {class:"mix-transfer",style:"background:#181a20;border:1px solid #414651;border-radius:10px;padding:18px;width:840px;max-width:92%;max-height:90%;overflow:auto;display:flex;flex-direction:column;gap:10px;",
                style {" .mix-transfer button,.mix-transfer input {{background:#282c34;color:#e2e6ec;border:1px solid #454c59;border-radius:4px;padding:6px 10px;}} .mix-transfer button:hover {{background:#394864;}} "}
                div {style:"display:flex;align-items:center;justify-content:space-between;font-weight:600;font-size:16px;",
                    if performances(){"Copy track items"}else{"Bring in a mix from another song"}
                    button {onclick:move |_|{
                        performances.toggle();entries.write().clear();archive.set(Vec::new());choosing.set(None);
                        mapping.set(if performances(){Mapping::new()}else{source.peek().as_ref().map(|s|{let map=mix::suggest(s,&current.peek());options.set(mix::Options{groups:Some(mix::defaults(s,&current.peek(),&map)),..Default::default()});map}).unwrap_or_default()});
                    },if performances(){"Switch to mix"}else{"Copy track items…"}}
                    if let Some(name)=available {
                        button { onclick:move |_|{
                            if recovery(&recover).as_ref()!=Some(&name){problem.set("Song changed since the copy".into());return;}
                            match checked_history(&recover, history::HistoryAction::RestoreHistory{to:history::RestoreTo::Mark{name:name.clone()}}) {
                                Ok(())=>open.set(false),Err(e)=>problem.set(e)
                            }
                        },"Undo last mix copy"}
                    }
                    button {onclick:move |_|open.set(false),"Cancel"}
                }
                div {style:"display:flex;gap:8px;",
                    input {style:"flex:1;",placeholder:"Source .session path",value:"{path}",oninput:move |e|{path.set(e.value());source.set(None);choosing.set(None);}}
                    button {onclick:read,"Preview"}
                }
                if !problem.read().is_empty(){div {style:"color:#ffb087;","{problem}"}}
                if let Some(from)=choosing(){
                    if let Some(song)=&song{ strong {"Match {title(song,from)}"} }
                    div {style:"display:flex;gap:8px;",
                        input {placeholder:"Find destination",value:"{search}",oninput:move|e|search.set(e.value())}
                        button {onclick:move |_|{mapping.write().remove(&from);entries.write().remove(&from);archive.write().retain(|t|*t!=from);choosing.set(None);},"Skip"}
                        if performances(){button {onclick:move |_|{mapping.write().remove(&from);if !archive.peek().contains(&from){archive.write().push(from);}choosing.set(None);},"Muted copy"}}
                        button {onclick:move |_|choosing.set(None),"Back"}
                    }
                    div {style:"overflow-y:auto;max-height:48vh;display:flex;flex-direction:column;",
                        for t in target.tracks.all().iter().filter(|t|title(&target,t.id).to_lowercase().contains(&search.read().to_lowercase())){
                            {let to=t.id;rsx!{button {key:"{to.0}",style:"text-align:left;flex-shrink:0;",onclick:move |_|{archive.write().retain(|t|*t!=from);entries.write().remove(&from);mapping.write().insert(from,to);choosing.set(None);},"{title(&target,to)}"}}}
                        }
                    }
                } else if let Some(plan)=planned {
                    if !performances(){
                        if let Some(song)=&song{
                            div {style:"display:flex;gap:6px;flex-wrap:wrap;max-height:10vh;overflow:auto;",
                                for name in mix::groups(song){
                                    button {key:"{name}",style:if options.read().groups.as_ref().is_some_and(|g|g.contains(&name)){"background:#255db7;"}else{""},onclick:move |_|options.with_mut(|o|{
                                        let groups=o.groups.get_or_insert_with(Default::default);
                                        if !groups.remove(&name){groups.insert(name.clone());}
                                    }),"{name}"}
                                }
                            }
                        }
                    }
                    div {style:"display:flex;gap:5px;flex-wrap:wrap;",
                        if !performances(){
                            button {style:if options.read().folders{"background:#255db7;"}else{""},onclick:move |_|options.with_mut(|o|o.folders = !o.folders),"Folders / buses"}
                            button {style:if options.read().colours{"background:#255db7;"}else{""},onclick:move |_|options.with_mut(|o|o.colours = !o.colours),"Colours"}
                            for (mode,name) in ["As saved","Session effects","Original plug-ins"].into_iter().enumerate(){
                                button {style:if mode==if options.read().native{1}else if options.read().originals{2}else{0}{"background:#255db7;"}else{""},onclick:move |_|options.with_mut(|o|{o.native=mode==1;o.originals=mode==2;}),"{name}"}
                            }
                        }
                        if !performances(){for (i,name) in PARTS.iter().enumerate(){
                            button {key:"{i}",style:if parts()[i]{"background:#255db7;"}else{""},onclick:move |_|parts.with_mut(|p|p[i] = !p[i]),"{name}"}
                        }}
                    }
                    span {style:"color:#b7bfca;",if performances(){"Replace items, lanes, takes, fades and rides on matched tracks. Media stays in the source folder. Muted copies go in a new folder."}else{"{SCOPE}"}}
                    div {style:"display:flex;justify-content:space-between;",
                        strong {"Source · {mapping.read().len()} of {rows.len()} matched"}
                        button {onclick:move |_|{entries.write().clear();mapping.set(Mapping::new());archive.set(Vec::new());},"Skip all"}
                        strong {"Destination"}
                    }
                    div {style:"height:36vh;min-height:120px;overflow-y:auto;", for row in rows { {row} }}
                    match plan {
                        Err(why)=>rsx!{div {style:"color:#ffb087;","{why}"}},
                        Ok(plan)=>rsx!{
                            if !plan.notices.is_empty(){div {style:"max-height:14vh;overflow-y:auto;color:#f1c489;",for note in &plan.notices {div {"{note}"}}}}
                            button {style:"background:#2563cf;",disabled:plan.actions.is_empty(),onclick:move |_|{
                                let Some(actions)=plan.actions.clone().into_iter().map(crate::studio::named).collect::<Option<Vec<_>>>() else {
                                    problem.set("Unsupported mix change".into());return
                                };
                                let saved=checkpoint(&current.peek(),&plan).and_then(|name|checked_history(&screen,history::HistoryAction::MarkHistory{name}));
                                if let Err(e)=saved {problem.set(e);return}
                                screen.run_actions(actions);
                                open.set(false);
                            },if plan.actions.len()==1{"Apply 1 change"}else{"Apply {plan.actions.len()} changes"}}
                        }
                    }
                }
            }
        }
    }
}

pub(crate) struct Tools {
    inner: Arc<dyn Surface>,
    ops: Vec<Op>,
}

impl Tools {
    pub fn new(inner: Arc<dyn Surface>) -> Self {
        let args = json!({"type":"object","required":["path"],"additionalProperties":false,"properties":{
            "path":{"type":"string"},"mapping":{"type":"object","additionalProperties":{"type":"integer"}},
            "groups":{"type":"array","items":{"type":"string"}},"folders":{"type":"boolean"},"colours":{"type":"boolean"},"native":{"type":"boolean"},"originals":{"type":"boolean","description":"Restore saved originals from replacement pairs"},"levels":{"type":"object","description":"Source track ID to [source RMS dBFS, destination RMS dBFS] before inserts, excluding destination trim","additionalProperties":{"type":"array","items":{"type":"number"},"minItems":2,"maxItems":2}},
            "parts":{"type":"array","items":{"type":"string","enum":PARTS}},"confirm":{"type":"string"}
        }});
        Self {
            inner,
            ops: vec![
                Op::new(
                    "mix.preview_transfer",
                    Effect::Reads,
                    format!(
                        "Preview from a saved .session path. Optional mapping is the complete source ID to destination ID map. Omit unmatched IDs. Default groups protect mixed tracks. Explicit mapping selects those tracks. Default parts are Levels, Pan and width, Sends and Effects. Set native for Session translations. {SCOPE}"
                    ),
                    args.clone(),
                ),
                Op::new(
                    "mix.apply_transfer",
                    Effect::Changes,
                    "Apply exactly the previewed mix as one undo step. Repeat the preview arguments plus confirm from the preview. Returns before_mark for project_history.restore_history after reopening (restores the whole song).",
                    args,
                ),
            ],
        }
    }
}

impl Surface for Tools {
    fn ops(&self) -> &[Op] {
        &self.ops
    }
    fn call(&self, op: &str, args: Value) -> Result<Value, Fault> {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let bad = |why: String| Fault::bad_arguments(op, why);
        let source = load(args["path"].as_str().unwrap_or_default()).map_err(bad)?;
        let target: ProjectState =
            serde_json::from_value(self.inner.call("read.get_project", json!({}))?).map_err(|e| bad(e.to_string()))?;
        let map = match args.get("mapping") {
            Some(v) => serde_json::from_value(v.clone()).map_err(|e| bad(e.to_string()))?,
            None => mix::suggest(&source, &target),
        };
        let opts: mix::Options = serde_json::from_value(args.clone()).map_err(|e| bad(e.to_string()))?;
        let defaults = mix::defaults(&source, &target, &map);
        let groups = opts.groups.clone().unwrap_or_else(|| {
            if args.get("mapping").is_some() {
                mix::groups(&source)
            } else {
                defaults.clone()
            }
        });
        let matches = map;
        let map = mix::selected(&source, &matches, &groups);
        let mut parts = [true, true, false, false, true, true, false];
        if let Some(v) = args.get("parts") {
            parts.fill(false);
            for p in v.as_array().ok_or_else(|| bad("Expected parts array".into()))? {
                let i = PARTS.iter().position(|s| p == s).ok_or_else(|| bad(format!("Unknown part {p}")))?;
                parts[i] = true;
            }
        }
        let plan = mix::plan(&source, &target, &map, &parts, &opts).map_err(bad)?;
        let mut hash = DefaultHasher::new();
        for song in [&source, &target] {
            serde_json::to_vec(song).map_err(|e| bad(e.to_string()))?.hash(&mut hash);
        }
        map.hash(&mut hash);
        parts.hash(&mut hash);
        serde_json::to_vec(&opts).map_err(|e| bad(e.to_string()))?.hash(&mut hash);
        let confirm = format!("{:016x}", hash.finish());
        let count = plan.actions.len();
        if op == "mix.preview_transfer" {
            let rows: Vec<_> = source
                .tracks
                .all()
                .iter()
                .map(|t| json!({"source":title(&source,t.id),"group":mix::group(&source,t.id),"selected":map.contains_key(&t.id),"destination":matches.get(&t.id).map(|id|title(&target,*id))}))
                .collect();
            let destinations: Vec<_> = target.tracks.all().iter().map(|t| title(&target, t.id)).collect();
            return Ok(
                json!({"confirm":confirm,"changes":count,"groups":mix::groups(&source),"selected_groups":groups,"default_groups":defaults,"scope":SCOPE,"mapping":map,"tracks":rows,"destinations":destinations,"notices":plan.notices}),
            );
        }
        if op != "mix.apply_transfer" || args["confirm"] != confirm {
            return Err(Fault::new(Class::Conflict, "Preview this mapping and both songs again"));
        }
        if count == 0 {
            return Ok(json!({"changes":0}));
        }
        let mark = checkpoint(&target, &plan).map_err(bad)?;
        self.inner.call("project_history.mark_history", json!({"name":mark}))?;
        let label = "Copy mix from song";
        self.inner.begin_group(label)?;
        let done = plan.actions.into_iter().try_for_each(|edit| {
            let action = crate::studio::named(edit).ok_or_else(|| bad("Unnamed edit".into()))?;
            let mut fields = agent_socket::action_json(&action);
            fields.as_object_mut().unwrap().remove("action");
            self.inner.call(&action.name().to_string(), fields).map(|_| ())
        });
        self.inner.end_group(label, done.is_ok())?;
        done?;
        Ok(json!({"changes":count,"before_mark":mark}))
    }
}

pub(crate) fn mapped_mix(source: &ProjectState, target: &ProjectState, map: &Mapping, options: Value) -> Result<transfer::Plan, String> {
    let mut parts = [false; 7];
    for name in options["parts"].as_array().ok_or("Select mix parts")? {
        let i = PARTS.iter().position(|p| name == p).ok_or("Unknown mix part")?;
        parts[i] = true;
    }
    let opts: mix::Options = serde_json::from_value(options).map_err(|e| e.to_string())?;
    let selected = opts.groups.as_ref().map(|g| mix::selected(source, map, g));
    mix::plan(source, target, selected.as_ref().unwrap_or(map), &parts, &opts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mixer::MixerAction;
    use track::{Track, TrackId};
    #[test]
    fn mix_transfer_recovery_matches_only_the_applied_state() {
        let id = TrackId(1);
        let before = ProjectState::from_parts([Track::new(id, "Bass")], []);
        let gain = |value| {
            MixerAction::SetVolume {
                id: id.into(),
                gain: value,
            }
            .into()
        };
        let mut plan = transfer::Plan::default();
        plan.actions.push(gain(0.5));
        let name = checkpoint(&before, &plan).unwrap();
        let copied = before.apply_all(&plan.actions).unwrap();
        assert!(name.starts_with(&result_key(&copied).unwrap()));
        assert!(!name.starts_with(&result_key(&before).unwrap()));
        assert!(!name.starts_with(&result_key(&copied.apply(&gain(0.4)).unwrap()).unwrap()));
    }
}
