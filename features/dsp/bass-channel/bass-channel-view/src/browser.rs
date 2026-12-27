//! Folder choices stay in this editor. Only the applied controls reach the project.
use super::*;
use std::path::PathBuf;

#[derive(Clone, PartialEq, Debug)]
pub struct BassPreset {
    pub name: String,
    pub values: Values,
}
#[derive(Clone, Copy)]
pub struct Library {
    pub open: Callback<EventHandler<PathBuf>>,
    pub scan: fn(PathBuf, EventHandler<Result<Vec<BassPreset>, String>>),
    pub balance: fn(Values, Values, Option<&str>) -> Result<Values, String>,
}
#[derive(Clone, Copy)]
pub struct Save(pub Callback<String, Result<(), String>>);

fn step(active: Option<usize>, count: usize, next: bool) -> Option<usize> {
    if count == 0 {
        return None;
    }
    Some(match active {
        None if next => 0,
        None => count - 1,
        Some(i) if next => (i + 1) % count,
        Some(i) => (i + count - 1) % count,
    })
}

const BUTTON: &str = "background:#252e39;border:0;padding:6px 10px;border-radius:4px;color:#cbd3df;cursor:pointer;";
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Closed,
    File,
    List,
    Save,
}

#[component]
pub(super) fn Browser(face: FaceProps) -> Element {
    let Some(library) = try_use_context::<Library>() else {
        return rsx! {};
    };
    let Some(Save(save)) = try_use_context::<Save>() else {
        return rsx! {};
    };
    let mut entries = use_signal(Vec::<BassPreset>::new);
    let mut cursor = use_signal(|| None::<usize>);
    let mut active = use_signal(|| None::<usize>);
    let mut mode = use_signal(|| Mode::Closed);
    let mut status = use_signal(String::new);
    let mut name = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let mut trim = use_signal(|| 0.0_f64);
    let count = entries.read().len();
    let cut = trim();
    let title = active()
        .and_then(|i| entries.read().get(i).map(|p| p.name.clone()))
        .unwrap_or_else(|| if count > 0 { format!("{count} presets") } else { "Presets".into() });
    let label = title.rsplit(" / ").next().unwrap_or(&title);
    let loaded = use_callback(move |answer: Result<Vec<BassPreset>, String>| {
        busy.set(false);
        match answer {
            Ok(list) => {
                entries.set(list);
                cursor.set(None);
                active.set(None);
                trim.set(0.);
                mode.set(Mode::List);
                status.set(String::new());
            }
            Err(e) => status.set(e),
        }
    });
    let folder = use_callback(move |path: PathBuf| {
        busy.set(true);
        status.set("Reading presets…".into());
        (library.scan)(path, loaded);
    });
    let select = use_callback(move |i: usize| {
        let Some(p) = entries.peek().get(i).cloned() else { return };
        cursor.set(Some(i));
        let current = std::array::from_fn(|i| face.values.get(i).copied().unwrap_or(DEFAULTS[i]));
        let mut next = p.values;
        let key = bass_channel_dsp::pack::name(face.session.as_ref().and_then(|s| s.state.as_deref()));
        if key.is_none() {
            next[24] = 0.;
            next[25..39].copy_from_slice(&current[25..39]);
        }
        match (library.balance)(current, next, key) {
            Ok(v) => {
                trim.set(v[1] - next[1]);
                apply(
                    &face,
                    v.into_iter()
                        .enumerate()
                        .filter(|(i, _)| key.is_some() || *i <= 24 || *i >= 39)
                        .collect(),
                    None,
                );
                active.set(Some(i));
                name.set(p.name.rsplit(" / ").next().unwrap_or(&p.name).to_owned());
                status.set(String::new());
            }
            Err(e) => status.set(e),
        }
    });
    let advance = move |forward: bool| {
        let index = step(*cursor.peek(), entries.peek().len(), forward);
        if let Some(i) = index {
            select.call(i)
        }
    };
    let first = cursor().unwrap_or(0).saturating_sub(3).min(count.saturating_sub(8));
    let number = cursor().map_or(0, |i| i + 1);
    let mut commit = move || {
        let n = name.peek().trim().to_owned();
        if n.is_empty() {
            status.set("Enter a preset name".into());
            return;
        }
        match save.call(n) {
            Ok(()) => {
                status.set("Block preset saved".into());
                mode.set(Mode::Closed);
            }
            Err(e) => status.set(e),
        }
    };
    rsx! {
        div { style:"position:relative;display:flex;align-items:center;gap:4px;",tabindex:"0",
            onkeydown:move |e:KeyboardEvent|{
                if mode()==Mode::Save {return}
                match e.key(){
                    Key::Named(NamedKey::ArrowDown|NamedKey::ArrowRight)=>advance(true),
                    Key::Named(NamedKey::ArrowUp|NamedKey::ArrowLeft)=>advance(false),
                    Key::Named(NamedKey::Escape)=>mode.set(Mode::Closed),
                    Key::Named(NamedKey::Enter) if mode()==Mode::List=>mode.set(Mode::Closed),
                    _=>return
                }
                e.stop_propagation();e.prevent_default();
            },
            button {style:BUTTON,onclick:move |_|mode.set(if mode()==Mode::File{Mode::Closed}else{Mode::File}), "File ▾"}
            if count>0{
                button {style:BUTTON,title:"Previous preset",onclick:move |_|advance(false),"‹"}
                button {style:"{BUTTON}width:192px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;",title:"{title}",
                    onclick:move |_|mode.set(if mode()==Mode::List{Mode::Closed}else{Mode::List}),"{label}"}
                button {style:BUTTON,title:"Next preset",onclick:move |_|advance(true),"›"}
                if trim() < -0.01 { span{style:"color:#a5ddcd;font-size:11px;",title:"Audition trim included in Output","{cut:.1} dB"} }
            }
            if mode()!=Mode::Closed || !status.read().is_empty(){
                div{style:"position:absolute;left:0;top:32px;z-index:12;width:344px;display:flex;flex-direction:column;gap:4px;padding:8px;background:#141b24;border:1px solid #374453;border-radius:6px;",
                    match mode(){
                        Mode::Closed=>rsx!{},
                        Mode::File=>rsx!{
                            button{style:"{BUTTON}text-align:left;",disabled:busy(),onclick:move |_|{mode.set(Mode::Closed);status.set(String::new());library.open.call(folder)},"Open folder…"}
                            button{style:"{BUTTON}text-align:left;",onclick:move |_|{status.set(String::new());mode.set(Mode::Save)},"Save as block preset…"}
                        },
                        Mode::Save=>rsx!{
                            div{style:"display:flex;gap:6px;",
                                input{style:"flex:1;min-width:0;background:#202b36;color:white;padding:5px;",value:name(),placeholder:"Preset name",
                                    onmounted:move|e|async move{let _=e.set_focus(true).await;},
                                    oninput:move|e|name.set(e.value()),
                                    onkeydown:move|e:KeyboardEvent|{e.stop_propagation();match e.key(){Key::Named(NamedKey::Enter)=>commit(),Key::Named(NamedKey::Escape)=>mode.set(Mode::Closed),_=>{}}}
                                }
                                button{style:BUTTON,onclick:move |_|commit(),"Save"}
                            }
                        },
                        Mode::List=>rsx!{
                            div{tabindex:"0",onmounted:move|e|async move{let _=e.set_focus(true).await;},style:"display:flex;flex-direction:column;gap:2px;",
                                for i in first..(first+8).min(count){
                                    button{key:"{i}",style:"{BUTTON}text-align:left;",background:if active()==Some(i){"#28547e"}else{"#202933"},onclick:move |_|{select.call(i);mode.set(Mode::Closed)},
                                        "{entries.read()[i].name}"
                                    }
                                }
                                div{style:"display:flex;align-items:center;justify-content:space-between;",
                                    button{style:BUTTON,onclick:move |_|advance(false),"↑"}
                                    span{style:"color:#99afc8;","{number} / {count}  ·  Cab off"}
                                    button{style:BUTTON,onclick:move |_|advance(true),"↓"}
                                }
                            }
                        },
                    }
                    if !status.read().is_empty(){
                        button{style:BUTTON,onclick:move |_|status.set(String::new()),"{status}  ×"}
                    }
                }
            }
        }
    }
}

#[test]
fn stepping_wraps_in_both_directions_and_handles_empty_folders() {
    assert_eq!(step(None, 0, true), None);
    assert_eq!(step(None, 4, false), Some(3));
    assert_eq!(step(Some(0), 4, false), Some(3));
    assert_eq!(step(Some(3), 4, true), Some(0));
}
