use super::*;
use std::rc::Rc;

struct Preview {
    title: String,
    program: ffp::Program,
}
type Staged = Option<Result<Rc<Preview>, String>>;

fn stage(name: &str, bytes: &[u8], params: &[Parameter]) -> Result<Rc<Preview>, String> {
    let program = ffp::decode(bytes, params)?;
    let title = name.strip_suffix(".ffp").unwrap_or(name).trim().chars().take(100).collect();
    Ok(Rc::new(Preview { title, program }))
}

#[cfg(not(target_arch = "wasm32"))]
fn library() -> Vec<(String, std::path::PathBuf)> {
    let Some(home) = std::env::home_dir() else { return vec![] };
    let mut paths = Vec::new();
    for root in ["Documents/FabFilter/Presets/Saturn 2", "Library/Audio/Presets/FabFilter/Saturn 2"] {
        let root = home.join(root);
        let mut dirs = vec![root.clone()];
        while let Some(dir) = dirs.pop() {
            let Ok(entries) = std::fs::read_dir(dir) else { continue };
            for entry in entries.flatten() {
                let Ok(kind) = entry.file_type() else { continue };
                let path = entry.path();
                if kind.is_dir() {
                    dirs.push(path);
                } else if kind.is_file() && path.extension().is_some_and(|s| s == "ffp") {
                    let label = path.strip_prefix(&root).unwrap_or(&path).with_extension("").display().to_string();
                    paths.push((label, path));
                }
            }
        }
    }
    paths.sort();
    paths
}

#[cfg(not(target_arch = "wasm32"))]
fn from_disk(path: &std::path::Path, params: &[Parameter]) -> Result<Rc<Preview>, String> {
    use std::io::Read;
    if !path.extension().is_some_and(|s| s.eq_ignore_ascii_case("ffp")) || !path.is_file() {
        return Err("Choose a .ffp file".into());
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|file| file.take(ffp::LIMIT as u64 + 1).read_to_end(&mut bytes))
        .map_err(|_| "Could not read preset")?;
    stage(path.file_name().and_then(|s| s.to_str()).unwrap_or("Imported"), &bytes, params)
}

#[component]
pub(super) fn Import(face: Rc<FaceProps>, apply: EventHandler<(String, gestures::Edits)>) -> Element {
    let mut staged = use_signal(|| None::<Result<Rc<Preview>, String>>);
    let mut open = use_signal(|| false);
    let select = picker(face, staged, open());
    rsx! {
        button{class:if open(){"lit"}else{""},onclick:move |_|{open.toggle();staged.set(None);},"Import .ffp"}
        if open(){
            div{class:"sat-import",
                {select}
                match staged(){
                    Some(Err(message))=>rsx!{span{role:"alert","{message}"}},
                    Some(Ok(preview))=>{
                        let p=&preview.program;
                        let routes=p.routes;
                        let skipped=p.skipped;
                        let limited=p.limited;
                        let format=if p.legacy{"Legacy Saturn"}else{"Saturn 2"};
                        let name=preview.title.clone();
                        rsx!{
                            span{"{format} · {name} · {routes} routes · approximate styles"}
                            if skipped+limited>0{strong{"{skipped} routes skipped · {limited} values limited"}}
                            button{class:"lit",onclick:move |_|{
                                apply.call((preview.title.clone(),preview.program.edits.clone()));
                                staged.set(None);open.set(false);
                            },"Load into current side"}
                        }
                    },
                    None=>rsx!{span{"Review the conversion before loading."}}
                }
            }
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn picker(face: Rc<FaceProps>, mut staged: Signal<Staged>, open: bool) -> Element {
    let mut path = use_signal(String::new);
    let mut chosen = use_signal(|| None::<usize>);
    let mut library_files = use_signal(|| Rc::new(Vec::new()));
    use_effect(use_reactive((&open,), move |(visible,)| {
        if visible {
            library_files.set(Rc::new(library()));
        }
    }));
    let files = library_files();
    let other = face.clone();
    rsx! {
        if !files.is_empty(){
            components::Dropdown{class:"sat-choice",aria_label:"Installed Saturn presets",
                shown:chosen().and_then(|i|files.get(i)).map_or_else(||"Installed Saturn presets…".to_owned(),|(name,_)|name.to_string()),
                rows:components::choices(files.iter().map(|(name,_)|name),chosen()),
                onpick:move |i|if let Some((_,file))=library_files().get::<usize>(i){
                    chosen.set(Some(i));
                    staged.set(Some(from_disk(file,&other.parameters)));
                }}
        }
        input{r#type:"text",placeholder:"Path to a Saturn .ffp file",value:path(),oninput:move |e|{path.set(e.value());chosen.set(None);staged.set(None);}}
        button{disabled:path().trim().is_empty(),onclick:move |_|staged.set(Some(from_disk(std::path::Path::new(path().trim()),&face.parameters))),"Read file"}
    }
}

#[cfg(target_arch = "wasm32")]
fn picker(face: Rc<FaceProps>, mut staged: Signal<Staged>, _open: bool) -> Element {
    rsx! {input{r#type:"file",accept:".ffp",onchange:move |e|{
        let face=face.clone();
        async move{
            let Some(file)=e.files().into_iter().next() else{return};
            let result=if file.size()>ffp::LIMIT as u64{Err("Preset too large".into())}
                else if let Ok(bytes)=file.read_bytes().await{stage(&file.name(),&bytes,&face.parameters)}
                else{Err("Could not read preset".into())};
            staged.set(Some(result));
        }
    }}}
}
