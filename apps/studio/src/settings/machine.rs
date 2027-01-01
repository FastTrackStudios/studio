use super::*;
use crate::machines::{
    Do, Pairing,
    account::{self, Ask},
    machines, use_shown,
};
use crate::show_follow;
use device_settings::{DeviceAction, Display, Following};
use serde_json::{Value, json};
use studio_engine::Engine;

fn patch<T: serde::Serialize + serde::de::DeserializeOwned>(current: &T, changes: &Value) -> Result<T, String> {
    let mut updated = json!(current);
    for (key, value) in changes.as_object().ok_or("Expected preference fields")? {
        updated[key] = value.clone();
    }
    serde_json::from_value(updated).map_err(|e| e.to_string())
}

pub(crate) fn serve(engine: &Engine, args: &Value) -> Result<Value, String> {
    let fields = args.as_object().ok_or("Expected a settings object")?;
    if fields.len() > 1 {
        return Err("Change one setting at a time".into());
    }
    if let Some((name, value)) = fields.iter().next() {
        let boolean = || value.as_bool().ok_or("Expected true or false");
        match name.as_str() {
            "cancel_warning" => {
                if !engine.cancel_export_warning(value.as_u64().ok_or("Expected a warning number")?) {
                    return Err("Warning expired".into());
                }
            }
            "start_here" => {
                engine
                    .change_settings(DeviceAction::Started(!boolean()?))
                    .map_err(|e| e.to_string())?;
            }
            "open_home" => {
                engine
                    .change_settings(DeviceAction::OpenHome(boolean()?))
                    .map_err(|e| e.to_string())?;
            }
            "sample_rate" => {
                let hz = value
                    .as_u64()
                    .filter(|hz| *hz == 0 || (8000..=384000).contains(hz))
                    .ok_or("Expected a supported sample rate")?;
                engine
                    .change_settings(DeviceAction::Output(audio_device::OutputAction::ChooseOutput {
                        output_device: None,
                        sample_rate: Some(hz as u32),
                        buffer_size: None,
                    }))
                    .map_err(|e| e.to_string())?;
            }
            "plugin_folders" => {
                let folders: Vec<String> = serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
                if folders.iter().any(|f| !std::path::Path::new(f).is_absolute()) {
                    return Err("Choose absolute plug-in folders".into());
                }
                engine
                    .change_settings(DeviceAction::PluginFolders(folders))
                    .map_err(|e| e.to_string())?;
            }
            "effect_looks" => {
                // One effect at a time or several; null takes a choice away,
                // and on its own all of them.
                let mut looks = engine.device_settings().effect_looks;
                if value.is_null() {
                    looks.clear();
                } else {
                    let changes: std::collections::BTreeMap<String, Option<String>> =
                        serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
                    for (effect, look) in changes {
                        match look {
                            Some(look) => looks.insert(effect, look),
                            None => looks.remove(&effect),
                        };
                    }
                }
                engine
                    .change_settings(DeviceAction::EffectLooks(looks))
                    .map_err(|e| e.to_string())?;
            }
            "rescan" => {
                if boolean()? {
                    return engine
                        .rescan_plugins()
                        .map(|r| json!({"found":r.found.len(),"failed":r.failed,"blocked":r.blocked}));
                }
            }
            "machines" => {
                let action = serde_json::from_value(value.clone()).map_err(|why| why.to_string())?;
                machines().ok_or("Session alone has other computers")?.act(action);
            }
            "following" => show_follow::enable(engine, boolean()?)?,
            "new_pass" => {
                if boolean()? {
                    show_follow::renew()?;
                }
            }
            "export" => {
                if boolean()? {
                    return Ok(json!(engine.settings_text()));
                }
            }
            "import" => {
                let settings = engine.import_settings(value.as_str().ok_or("Expected Styx")?)?;
                if show_follow::status().is_some_and(|s| !s.forced) {
                    show_follow::enable(engine, settings.following == Following::Automatic)?;
                }
            }
            "recording" => {
                let mut settings = engine.device_settings();
                if let Some(alias) = value.get("input_name") {
                    let name = alias["channel"].as_str().ok_or("Missing input")?.to_owned();
                    let label = alias["label"].as_str().ok_or("Missing label")?;
                    if label.is_empty() {
                        settings.recording.inputs.remove(&name);
                    } else {
                        settings.recording.inputs.insert(name, label.into());
                    }
                } else {
                    let before = settings.recording.pattern.clone();
                    settings.recording = patch(&settings.recording, value)?;
                    // One kept from before still names takes, a slip in it and all.
                    if settings.recording.pattern != before
                        && let Some(slip) = settings.recording.unknown_token()
                    {
                        let known = device_settings::TAKE_TOKENS.join(", ");
                        return Err(format!("A take's name can say {known}; {slip} stands for nothing"));
                    }
                }
                settings.validate_defaults().map_err(str::to_owned)?;
                engine
                    .change_settings(DeviceAction::Recording(settings.recording))
                    .map_err(|e| e.to_string())?;
            }
            "export_defaults" => {
                let mut settings = engine.device_settings();
                settings.export_defaults = patch(&settings.export_defaults, value)?;
                settings.validate_defaults().map_err(str::to_owned)?;
                engine
                    .change_settings(DeviceAction::Export(settings.export_defaults))
                    .map_err(|e| e.to_string())?;
            }
            "export_presets" => {
                let mut settings = engine.device_settings();
                settings.export_presets = serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
                settings.validate_defaults().map_err(str::to_owned)?;
                engine
                    .change_settings(DeviceAction::ExportPresets(settings.export_presets))
                    .map_err(|e| e.to_string())?;
            }
            "editing" => {
                let mut settings = engine.device_settings();
                settings.editing = patch(&settings.editing, value)?;
                settings.validate_defaults().map_err(str::to_owned)?;
                engine
                    .change_settings(DeviceAction::Editing(settings.editing))
                    .map_err(|e| e.to_string())?;
            }
            "recovery" => {
                let mut settings = engine.device_settings();
                settings.recovery = patch(&settings.recovery, value)?;
                settings.validate_defaults().map_err(str::to_owned)?;
                engine
                    .change_settings(DeviceAction::Recovery(settings.recovery))
                    .map_err(|e| e.to_string())?;
            }
            "display" => {
                let mut current = json!(engine.device_settings().display);
                for (k, v) in value.as_object().ok_or("Expected display fields")? {
                    current[k] = v.clone();
                }
                let display = serde_json::from_value(current).map_err(|e| e.to_string())?;
                engine.change_settings(DeviceAction::Display(display)).map_err(|e| e.to_string())?;
            }
            "keep_playing" => {
                let on = serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
                engine
                    .change_settings(DeviceAction::Transport(transport::TransportPreferenceAction::SetKeepPlaying { on }))
                    .map_err(|e| e.to_string())?;
            }
            "stop" => {
                let behaviour = serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
                engine
                    .change_settings(DeviceAction::Transport(transport::TransportPreferenceAction::SetStopBehaviour {
                        behaviour,
                    }))
                    .map_err(|e| e.to_string())?;
            }
            "plugin_failure" => {
                let action = DeviceAction::PluginFailure(serde_json::from_value(value.clone()).map_err(|e| e.to_string())?);
                engine.change_settings(action).map_err(|e| e.to_string())?;
            }
            _ => return Err("Unknown setting".into()),
        }
    }
    Ok(
        json!({"machines":machines().map(|machines|machines.shown()),"export_warnings":engine.export_warnings(),"device":engine.device_settings(),"link":show_follow::status().map(|s|json!({"enabled":s.enabled,"forced":s.forced,"listening":s.listening,"peers":s.peers,"problem":s.problem}))}),
    )
}

pub(crate) fn zoom(display: Display) -> timeline_view_model::tools::Zooming {
    timeline_view_model::tools::Zooming {
        time: TIME_CENTERS[usize::from(display.time_anchor.min(2))].1,
        rows: ROWS_CENTERS[usize::from(display.row_anchor.min(2))].1,
        drag: timeline_view_model::edge::DragZoom {
            time: display.drag_time,
            rows: display.drag_rows,
        },
    }
}

#[derive(Clone, Copy)]
pub(super) struct Apply(pub Callback<Value>);

#[component]
pub(super) fn Sharing() -> Element {
    let apply = use_context::<Apply>().0;
    let mut status = use_signal(show_follow::status);
    let mut pass = use_signal(|| None::<String>);
    use_future(move || async move {
        loop {
            futures_timer::Delay::new(std::time::Duration::from_millis(250)).await;
            let next = show_follow::status();
            if *status.peek() != next {
                status.set(next);
            }
        }
    });
    let Some(s) = status() else {
        return rsx! {};
    };
    let shown = pass().unwrap_or_else(|| "••••-••••-••••".into());
    let label = if !s.enabled {
        "Off"
    } else if s.listening {
        "Listening"
    } else {
        "Starting…"
    };
    rsx! {
        Group {title:"Show link",
            Field {label:"Let other devices on this network follow",
                if s.forced {
                    span {"{label} · STUDIO_SHOW_LINK"}
                } else {
                    Toggle {mark:"following",on:s.enabled,ontoggle:move|on:bool|apply.call(json!({"following":on}))}
                    span {style:"margin-left:10px;color:{DIM};","{label} · On by default"}
                }
            }
            if let Some(problem)=s.problem { Note {"{problem}"} }
            if s.listening {
                Field {label:"Connected",
                    if s.peers.is_empty() {"No followers"}
                    for peer in s.peers { span {style:"margin-right:8px;","Peer {peer}"} }
                }
                Field {label:"Pass",
                    span {style:"font-family:monospace;letter-spacing:1px;", "{shown}"}
                    Press {style:BUTTON, onclick:move |_|{
                        pass.set(if pass().is_some(){None}else{show_follow::reveal().ok()});
                    }, if pass().is_some() {"Hide"} else {"Show"} }
                    Press {style:BUTTON,onclick:move |_|{pass.set(None);apply.call(json!({"new_pass":true}));},"New pass"}
                }
                Note {"A new pass disconnects all followers."}
            }
        }
    }
}

fn act(action: Do) {
    if let Some(machines) = machines() {
        machines.act(action);
    }
}

/// The person's other computers: whether they may open this one's projects,
/// and which they are.
#[component]
pub(super) fn Computers() -> Element {
    let shown = use_shown();
    let mut typed = use_signal(String::new);
    let Some(s) = shown() else {
        // Only a window that joined another Session's song has none.
        if crate::launch::product() != crate::launch::Product::Session {
            return rsx! {};
        }
        return rsx! {
            Group {title:"Your other computers",
                Note {"This window has only joined a song that another Session on this computer has open. Your devices and their switches are here once this window is closed and Session opened by itself."}
            }
        };
    };
    let on_account = account::devices(&s);
    let signed = s.home.account.clone();
    let mut home = s.home;
    home.known.retain(|machine| machine.by_account.is_none());
    let signed_in = signed.as_ref().is_some_and(|signed| signed.signed_in);
    let when_closed = s.when_closed.filter(|_| home.on);
    let mut pair = move || {
        act(Do::Pair {
            code: typed.peek().clone(),
        });
        typed.set(String::new());
    };
    let others = if signed.is_some() {
        "Other computers, with a code"
    } else {
        "Your other computers"
    };
    rsx! {
        if signed.is_some() { YourDevices {devices:on_account} }
        if signed_in { super::teams::Teams {} }
        {review_provider()}
        Group {title:others,
            if signed_in {
                Note {"A computer paired with a code comes in by the same switch as your devices."}
            } else {
                Offer {label:"Open this computer's projects from them",on:home.on,listening:home.listening,waits:home.waits}
                if let Some(on) = when_closed { WhenClosed {on} }
                Note {"Only computers paired here can reach it. They can open, play and change its projects, and hear them."}
            }
            if let Some(problem)=home.problem.or(s.problem) { Note {"{problem}"} }
            if home.on {
                Field {label:"Silent here while heard there",
                    Toggle {mark:"quiet-here",on:home.quiet_here,ontoggle:move|on|act(Do::QuietHere{on})}
                }
                Field {label:"Pair a computer",
                    if let Some((code,seconds))=home.code {
                        span {"data-testid":"pairing-code",style:"font-family:monospace;font-size:16px;letter-spacing:1px;margin-right:10px;","{code}"}
                        span {style:"color:{DIM};","{seconds/60}:{seconds%60:02}"}
                    } else {
                        Press {style:BUTTON,onclick:move|()|act(Do::ShowCode),"Show a code"}
                    }
                }
                Note {"Type the code in Session on the other computer, on this same page. It works once, for ten minutes."}
            }
            Field {label:"Code from another computer",
                input {"data-testid":"typed-code",style:"{INPUT}max-width:190px;",placeholder:"XXXX-XXXX-XXXX",value:"{typed}",
                    oninput:move|e|typed.set(e.value()),
                    onkeydown:move|e|{ e.stop_propagation(); if e.key().to_string()=="Enter" { pair() } }}
                Press {style:"{BUTTON}margin-left:8px;",onclick:move|()|pair(),"Pair"}
            }
            match s.pairing {
                Some(Pairing::Trying) => rsx!{ Note {"Looking for it…"} },
                Some(Pairing::Paired(name)) => rsx!{ Note {"Paired with {name}. Its projects are under Engine, at the bottom of the window."} },
                Some(Pairing::Failed(why)) => rsx!{ Note {"{why}"} },
                None => rsx!{},
            }
            for machine in home.known {
                Field {key:"{machine.key}",label:"{machine.name}",
                    span {style:"flex:1;color:{DIM};",
                        match (machine.offers, machine.may.edit) {
                            (true, true) => "Opens this one's projects, and this one its",
                            (true, false) => "Its projects open here",
                            (false, true) => "Opens this computer's projects",
                            (false, false) => "Listens to this computer",
                        }
                    }
                    Press {style:BUTTON,onclick:{let key=machine.key.clone();move|()|act(Do::Forget{key:key.clone()})},"Forget"}
                }
            }
            for guest in home.here_now {
                Note {
                    {format!("{} is here now{}{}", guest.name, match guest.direct {Some(true)=>", directly",Some(false)=>", through the relay",None=>""},
                        guest.delay.map_or_else(String::new,|delay|format!(", {} ms behind",delay.as_millis())))}
                }
            }
        }
    }
}

/// Whether others may open this computer's projects, and how that goes.
#[component]
fn Offer(label: String, on: bool, listening: bool, waits: bool) -> Element {
    let how = match (on, listening) {
        (false, _) => "Off",
        (true, true) => "On",
        (true, false) if waits => "On, in another Session on this computer",
        (true, false) => "Starting…",
    };
    rsx! {
        Field {label,
            Toggle {mark:"offer",on,ontoggle:move|on|act(Do::Offer{on})}
            span {style:"margin-left:10px;color:{DIM};","{how}"}
        }
    }
}

/// Whether they reach this computer while Session is closed on it, and what
/// quitting it means then.
#[component]
fn WhenClosed(on: bool) -> Element {
    rsx! {
        Field {label:REACHABLE,
            Toggle {mark:"when-closed",on,ontoggle:move|on|act(Do::WhenClosed{on})}
            span {style:"margin-left:10px;color:{DIM};",if on {"On"} else {"Off"}}
        }
        Note {
            if on {
                "Quitting Session closes this window only: a small part of it, without a window or sound, waits for your devices while you're logged in. Turn this off to end that too."
            } else {
                "Once Session is quit, nobody reaches this computer until it's opened here again."
            }
        }
    }
}

fn review_provider() -> Element {
    #[cfg(not(any(target_arch = "wasm32", target_os = "ios")))]
    return rsx! { ReviewProvider {} };
    #[cfg(any(target_arch = "wasm32", target_os = "ios"))]
    rsx! {}
}

#[cfg(not(any(target_arch = "wasm32", target_os = "ios")))]
#[component]
fn ReviewProvider() -> Element {
    use crate::review::agent;
    let mut path = use_signal(|| agent::descriptor().unwrap_or_default().display().to_string());
    let mut report = use_signal(String::new);
    rsx! {
        Group {title:"Mix reviews",
            Field {label:"Drive review agent",
                input {style:INPUT,value:"{path}",placeholder:"Full path to agent.json",oninput:move |e|path.set(e.value()),onkeydown:move |e|e.stop_propagation()}
                Press {style:BUTTON,onclick:move |_|{
                    report.set(if agent::choose(&path()).is_ok() {"Saved. Reopen the review panel."} else {"Choose the agent.json file from your Drive review agent."}.into());
                },"Save"}
            }
            Note {"Use the settings file for the Drive agent that shares your review folder. Your other Drive folders stay as they are."}
            if !report().is_empty() {Note {"{report}"}}
        }
    }
}

const REACHABLE: &str = "Reachable when Session is closed";

/// Logged in, but the account takes no devices until its address is
/// confirmed: what to do, and the buttons that do it.
#[component]
fn Unconfirmed(words: String, offer: bool, when_closed: bool) -> Element {
    rsx! {
        div {"data-testid":"account-unconfirmed",
            style:"margin:4px 14px 12px;padding:12px 14px;border:1px solid {WARN};border-radius:8px;display:flex;flex-direction:column;gap:10px;font-size:13px;line-height:19px;",
            div {style:"color:{WARN};font-weight:600;","{words}"}
            div {"1. Open your account page, press Send a code, and type in the code from the mail. Nothing else in your account changes."}
            div {"2. Come back here and connect this computer."}
            div {style:"display:flex;flex-wrap:wrap;",
                Press {"data-testid":"account-confirm",style:"{BUTTON}background:{ACCENT};border-color:{ACCENT};color:white;",onclick:move|()|account::ask(Ask::Confirm),"Confirm my address…"}
                Press {"data-testid":"account-confirmed",style:BUTTON,onclick:move|()|account::ask(Ask::SignIn{offer,when_closed}),"I've confirmed it: connect"}
                Press {"data-testid":"account-cancel",style:BUTTON,onclick:move|()|account::ask(Ask::SignOut),"Cancel"}
            }
        }
    }
}

/// Signed in with the account, or how to; and the devices that are.
#[component]
fn YourDevices(devices: Vec<home_machine::machines::Machine>) -> Element {
    let shown = use_shown();
    let mut offer = use_signal(|| true);
    // Asked here, and never on by itself.
    let mut when_closed = use_signal(|| false);
    account::use_looking();
    let Some(s) = shown() else { return rsx! {} };
    let Some(signed) = s.home.account.clone() else { return rsx! {} };
    let words = account::words(&signed);
    rsx! {
        Group {title:"Your devices",
            if signed.signed_in {
                Field {label:"FastTrackStudio account",
                    span {"data-testid":"account-address",style:"flex:1;min-width:0;overflow:hidden;text-overflow:ellipsis;",
                        {signed.address.clone().map_or_else(|| "Signed in".to_owned(), |address| format!("Signed in as {address}"))}}
                    Press {"data-testid":"account-out",style:BUTTON,onclick:move|()|account::ask(Ask::SignOut),"Sign out"}
                }
                if !words.is_empty() { Note {"{words}"} }
                Offer {label:"Let your devices open this computer's projects",on:s.home.on,listening:s.home.listening,waits:s.home.waits}
                if let Some(on) = s.when_closed.filter(|_| s.home.on) { WhenClosed {on} }
                for device in devices {
                    Field {key:"{device.key}",label:"{device.name}",
                        span {"data-testid":"account-device",style:"flex:1;color:{DIM};",
                            {[account::kind(&device), account::there(&s, &device)].iter().filter(|words| !words.is_empty()).copied().collect::<Vec<_>>().join(" · ")}}
                        Press {"data-testid":"account-remove",style:BUTTON,onclick:{let key=device.key.clone();move|()|account::ask(Ask::Remove{key:key.clone()})},"Remove this device"}
                    }
                }
                Note {"Every device signed in with your account is here by itself. One you remove, or sign out, is let in no more."}
            } else if signed.confirm_at.is_some() {
                Unconfirmed {words,offer:offer(),when_closed:when_closed()}
            } else {
                Field {label:"Let your devices open this computer's projects",
                    Toggle {mark:"offer-signed-in",on:offer(),ontoggle:move|on|offer.set(on)}
                }
                if offer() && s.when_closed.is_some() {
                    Field {label:REACHABLE,
                        Toggle {mark:"when-closed-signed-in",on:when_closed(),ontoggle:move|on|when_closed.set(on)}
                    }
                }
                Note {"Whoever is signed in with your account can then open, change and hear this computer's projects. Don't sign in on a computer you share."}
                Field {label:"FastTrackStudio account",
                    Press {"data-testid":"account-in",style:BUTTON,onclick:move|()|account::ask(Ask::SignIn{offer:offer(),when_closed:when_closed()}),"Sign in…"}
                }
                if !words.is_empty() { Note {"{words}"} }
            }
        }
    }
}

#[component]
pub(super) fn General(keep_playing: bool, stay: bool, home: bool) -> Element {
    let apply = use_context::<Apply>().0;
    let mut path = use_signal(String::new);
    let mut result = use_signal(String::new);
    let View { engine, command, .. } = use_context::<View>();
    let transfer = move |export: bool| -> Result<String, String> {
        let engine = engine.as_ref().ok_or("No engine")?;
        let file = std::path::PathBuf::from(path().trim());
        if !file.is_absolute() {
            return Err("Enter a full file path".into());
        }
        if export {
            use std::io::Write;
            let mut out = std::fs::File::create_new(&file).map_err(|e| e.to_string())?;
            out.write_all(engine.settings_text().as_bytes()).map_err(|e| e.to_string())?;
            Ok("Exported".into())
        } else {
            if !file.is_file() || file.metadata().map_err(|e| e.to_string())?.len() > 4_194_304 {
                return Err("Choose a settings file up to 4 MB".into());
            }
            let text = std::fs::read_to_string(file).map_err(|e| e.to_string())?;
            serve(engine, &json!({"import":text}))?;
            Ok("Imported".into())
        }
    };
    let run = use_callback(move |export| result.set(transfer(export).unwrap_or_else(|e| e)));
    rsx! {
        if crate::launch::product()==crate::launch::Product::Session {
            Group {title:"Startup",
                Field {label:"Open Session on",
                    Segments {values:vec![0,1],on:Some(u32::from(home)),mark:"home",words:|n:u32|if n==0{"Last song".to_owned()}else{"Home".to_owned()},
                        onpick:move |n|apply.call(json!({"open_home":n==1}))}
                }
                Field {label:"Start here",
                    Press {"data-settings-press":"start-here",style:BUTTON,onclick:move |()|command.set(Some(key_bindings::Command::ShowStartHere)),"Show again"}
                }
            }
        }
        Group {title:"Transport",
            Field {label:"At the end of the song",
                Segments {values:vec![0,1],on:Some(u32::from(keep_playing)),mark:"keep_playing",words:|n:u32|if n==0{"Stop".to_owned()}else{"Keep playing".to_owned()},
                    onpick:move|n|apply.call(json!({"keep_playing":n==1}))}
            }
            Field {label:"When playback stops",
                Segments {values:vec![0,1],on:Some(u32::from(stay)),mark:"stop",words:|n:u32|if n==0{"Return to start".to_owned()}else{"Stay in place".to_owned()},
                    onpick:move|n|apply.call(json!({"stop":if n==0{"return"}else{"stay"}}))}
            }
        }
        Group {title:"Device settings",
            Field {label:"Settings file",
                input {style:INPUT,placeholder:"Full path to a .styx file",value:"{path}",oninput:move|e|path.set(e.value()),onkeydown:move|e|e.stop_propagation()}
            }
            Field {label:"",
                Press {style:BUTTON,onclick:move|_|run.call(true),"Export"}
                Press {style:BUTTON,onclick:move|_|run.call(false),"Import"}
                span {"{result}"}
            }
            Note {"Import replaces device settings and may restart audio. Passes stay on this device."}
        }
    }
}

/// Poll only while the host window is present. No pass or plug-in names
/// cross the telemetry boundary.
#[component]
pub(crate) fn ExportWarning() -> Element {
    let screen = use_context::<crate::screen::Screen>();
    let engine = screen.platform.hub.as_ref().map(|hub| hub.borrow().engine().clone());
    let watch = engine.clone();
    let mut notices = use_signal(Vec::<(u64, String)>::new);
    use_future(move || {
        let watch = watch.clone();
        async move {
            let Some(engine) = watch else { return };
            loop {
                futures_timer::Delay::new(std::time::Duration::from_millis(80)).await;
                let next = engine.export_warnings();
                if *notices.peek() != next {
                    notices.set(next);
                }
            }
        }
    });
    let Some(engine) = engine else { return rsx! {} };
    rsx! {
        if !notices.read().is_empty(){
            div {style:"position:fixed;top:44px;left:12%;right:12%;z-index:30000;display:flex;flex-direction:column;gap:6px;",
                for (id,message) in notices() {
                    {
                        let engine=engine.clone();
                        rsx!{
                            div {key:"{id}", role:"alert",style:"display:flex;gap:14px;align-items:center;background:#292320;border:1px solid #cf9655;padding:14px 18px;border-radius:9px;color:#ffdbb4;",
                                div {style:"flex:1;white-space:pre-line;","{message} Export will continue automatically."}
                                Press {style:BUTTON,onclick:move|_|{engine.cancel_export_warning(id);},"Cancel"}
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub(super) fn Plugins(folders: Vec<String>) -> Element {
    let engine = use_context::<View>().engine;
    let apply = use_context::<Apply>().0;
    let mut path = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let mut report = use_signal(String::new);
    let standard = use_hook(|| {
        let config = studio_config::load(&|k| std::env::var(k).ok(), &crate::library::platform(), &crate::library::read_file);
        let mut all = config.map(|config| config.plugin_folders).unwrap_or_default();
        all.extend(studio_assembly::effects::vst3_folders());
        all.into_iter().map(|p| p.display().to_string()).collect::<Vec<_>>()
    });
    let add = folders.clone();
    let mut timeouts = use_signal(Vec::<String>::new);
    let startup = engine.clone();
    use_future(move || {
        let engine = startup.clone();
        async move {
            let Some(engine) = engine else { return };
            loop {
                if let Some(paths) = engine.plugin_timeouts() {
                    timeouts.set(paths);
                    break;
                }
                futures_timer::Delay::new(std::time::Duration::from_millis(250)).await;
            }
        }
    });
    let scan = use_callback(move |retry: Option<String>| {
        let Some(engine) = engine.clone() else { return };
        if busy() {
            return;
        }
        busy.set(true);
        report.set(String::new());
        let worker = engine.clone();
        let task = std::thread::spawn(move || match retry {
            Some(path) => worker.retry_plugin(path),
            None => worker.rescan_plugins(),
        });
        spawn(async move {
            while !task.is_finished() {
                futures_timer::Delay::new(std::time::Duration::from_millis(150)).await;
            }
            busy.set(false);
            report.set(match task.join() {
                Ok(Ok(found)) => {
                    let mut text = format!(
                        "{} found · {} failed · {} blocked",
                        found.found.len(),
                        found.failed.len(),
                        found.blocked.len()
                    );
                    let paths = engine.plugin_timeouts().unwrap_or_default();
                    timeouts.set(paths.clone());
                    for failure in found.failed {
                        if paths.contains(&failure.path) {
                            continue;
                        }
                        text.push_str(&format!("\n{} — {}", failure.path, failure.why));
                    }
                    for id in found.blocked {
                        text.push_str(&format!("\n{id} — blocked"));
                    }
                    text
                }
                Ok(Err(why)) => why,
                Err(_) => "Scan stopped unexpectedly".into(),
            });
        });
    });
    rsx! {
        Group {title:"CLAP and VST3",
            Field {label:"Standard folders",div {style:"line-height:20px;overflow-wrap:anywhere;",for folder in standard {div {"{folder}"}}}}
            for (i,folder) in folders.iter().enumerate(){
                {
                    let mut next=folders.clone();
                    next.remove(i);
                    rsx!{ Field {label:"Additional folder",
                        span {style:"flex:1;overflow-wrap:anywhere;","{folder}"}
                        Press {style:BUTTON,onclick:move |_|apply.call(json!({"plugin_folders":next})),"Remove"}
                    }}
                }
            }
            Field {label:"Add folder",
                input {style:INPUT,value:"{path}",placeholder:"Full path",oninput:move |e|path.set(e.value()),onkeydown:move|e|e.stop_propagation()}
                Press {style:BUTTON,onclick:move |_|{
                    let mut next=add.clone();
                    let folder=path().trim().to_string();
                    if !std::path::Path::new(&folder).is_dir(){report.set("Folder not found".into());return;}
                    if !next.contains(&folder){next.push(folder);apply.call(json!({"plugin_folders":next}));}
                    path.set(String::new());
                },"Add"}
            }
            Field {label:"Catalog",Press {style:BUTTON,disabled:busy(),onclick:move |_|scan.call(None),if busy(){"Scanning…"}else{"Rescan plug-ins"}}}
            for bundle in timeouts() {
                div {key:"{bundle}",style:"display:flex;align-items:center;gap:8px;padding:6px 14px;",
                    span {style:"flex:1;overflow-wrap:anywhere;","{bundle} — didn't answer while scanning"}
                    Press {style:BUTTON,disabled:busy(),onclick:move |_|scan.call(Some(bundle.clone())),"Try again"}
                }
            }
            Note {"Rescan to use changed folders now. Session also scans at startup."}
            div {style:"padding:6px 14px;white-space:pre-wrap;overflow-wrap:anywhere;color:{DIM};","{report}"}
        }
    }
}
