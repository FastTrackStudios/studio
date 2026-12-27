//! Library selections are names. No recordings are serialized in an effect.
use super::*;
use bass_channel_dsp::pack;
use std::path::PathBuf;

const BUTTON: &str = "border:1px solid #3b4755;border-radius:4px;background:#212b36;color:#d2e6fc;padding:5px 9px;font-size:11px;";

#[component]
pub(super) fn Packs(face: FaceProps, values: Values) -> Element {
    let Some(session) = face.session.clone() else { return rsx! {} };
    let library = try_use_context::<Library>();
    let mut error = use_signal(String::new);
    let key = pack::name(session.state.as_deref()).map(str::to_owned);
    let alignment = pack::alignment(session.state.as_deref());
    let name = key.clone().unwrap_or_else(|| "Built-in".into());
    let available = use_memo(use_reactive((&key,), |(key,)| {
        key.as_deref().map(|s| pack::load(s).map(|grid| (grid.models(), grid.rate())))
    }));
    let selected = face.clone();
    let choose = use_callback(move |key: String| {
        let Ok(grid) = pack::load(&key) else {
            error.set(format!("{key} unavailable"));
            return;
        };
        error.set(String::new());
        let mut changes = vec![(24, 1.)];
        for i in [26, 33] {
            if values[i] as usize >= grid.models() {
                changes.push((i, 0.));
            }
        }
        apply(&selected, changes, Some(pack::state(&key)));
    });
    let folder = use_callback(move |path: PathBuf| match pack::import(&path) {
        Ok(key) => choose.call(key),
        Err(e) => error.set(e),
    });
    let message = match available() {
        Some(Ok((count, _))) if [25, 32].into_iter().any(|i| values[i] >= 0.5 && values[i + 1] as usize >= count) => {
            format!("Mic unavailable · {count} in pack · cabinet off")
        }
        Some(Ok((count, rate))) => format!("{count} mics · {} kHz", rate as f64 / 1000.),
        Some(Err(_)) => "Pack missing or invalid · cabinet off".into(),
        None => String::new(),
    };
    let preferred = use_hook(pack::preferred);
    rsx! {
        div{style:"display:flex;align-items:center;gap:8px;padding:8px 12px;background:#171e26;font-size:12px;flex-wrap:wrap;",
            strong{style:"color:#85c3ff;","{name}"}
            span{style:"color:#c4ced7;flex:1;","{message}"}
            if !error().is_empty(){span{style:"color:#ffb582;","{error}"}}
            if let Some(k)=preferred.filter(|k|key.as_ref()!=Some(k)){
                button{style:BUTTON,onclick:move |_|choose.call(k.clone()),"Use {k}"}
            }
            if let Some(lib)=library{
                button{style:BUTTON,onclick:move |_|lib.open.call(folder),"Load pack…"}
            }
            if let Some(k)=key{
                label{style:"color:#abbaca;","Advance "
                    input{r#type:"number",min:0,max:64,style:"width:48px;background:#11171e;border:1px solid #384453;color:#deedfc;",value:"{alignment}",
                        onchange:move |event|if let Ok(frames)=event.value().parse::<u32>(){session.apply.call((vec![],Some(pack::aligned(&k,frames))))}}
                    " samples"
                }
                button{style:BUTTON,onclick:move |_|{error.set(String::new());apply(&face,vec![],Some("[null,null]".into()))},"Built-in"}
            }
        }
    }
}
