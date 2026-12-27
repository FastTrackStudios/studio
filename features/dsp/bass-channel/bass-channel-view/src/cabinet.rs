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
    let grab = use_signal(|| None::<hardware::Grab>);
    let advance = use_callback(move |(_, value): (ParameterId, f64)| {
        if let Some(key) = pack::name(session.state.as_deref()) {
            let frames = value.round() as u32;
            if frames != alignment {
                session.apply.call((vec![], Some(pack::aligned(key, frames))));
            }
        }
    });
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
            if key.is_some(){
                hardware::KnobSurface {
                    grab,
                    on_change:advance,
                    style:"width:115px;",
                    Control{
                        parameter:Parameter::new("advance","Advance (samples)",Unit::Number{decimals:0},0.,64.,0.).with_steps(65),
                        value:f64::from(alignment),
                        grab,
                        change:advance
                    }
                }
                button{style:BUTTON,onclick:move |_|{error.set(String::new());apply(&face,vec![],Some("[null,null]".into()))},"Built-in"}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use headless_window::Headless;

    fn panel_with_missing_pack() -> Element {
        // An invalid key is always missing, even on a developer machine.
        let mut state = use_signal(|| pack::aligned("../absent", 5));
        let apply = use_callback(move |(_, next): face::PanelChange| {
            if let Some(key) = next {
                state.set(key);
            }
        });
        let face = FaceProps {
            session: Some(face::PanelSession {
                slot: "1".into(),
                state: Some(state()),
                apply,
            }),
            parameters: bass_channel::parameters(),
            values: DEFAULTS.to_vec(),
            form: FormFactor::Panel,
            name: "Bass Channel".into(),
            processor: "fts:bass-channel".into(),
            bypassed: false,
            on_change: use_callback(|_| {}),
            on_bypass: None,
        };
        rsx! { Packs { face, values:DEFAULTS } }
    }

    #[test]
    fn missing_pack_keeps_alignment_editable() {
        let mut window = Headless::new(VirtualDom::new(panel_with_missing_pack), (870, 120), 0.);
        let start = window.middle("[data-knob=advance][data-value=5]").unwrap();
        window.down(start, 20.);
        let end = (start.0, start.1 - 20.);
        window.move_to(end, true, 40.);
        window.up(end, 60.);
        assert!(window.middle("[data-knob=advance]").is_some());
        assert!(window.middle("[data-knob=advance][data-value=5]").is_none());
    }
}
