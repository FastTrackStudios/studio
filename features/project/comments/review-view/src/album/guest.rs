//! A guest link starts outside the signed-in shell.
use super::{Action, AlbumReview, Manifest, Page, Player, Screen};
use dioxus::prelude::*;
use serde_json::{Value, json};

use wasm_bindgen::prelude::*;

#[wasm_bindgen(module = "/src/album/guest.js")]
extern "C" {
    fn start();
    fn command(text: &str);
    async fn receive() -> JsValue;
}

fn send_command(value: Value) {
    command(&value.to_string());
}

fn sound(s: &Screen, seek: bool) {
    let p = &s.player;
    let song = &s.data.songs[p.song];
    let v = &song.versions[p.version];
    let gain = if p.matched && song.versions.len() == 2 {
        v.timing().matched_gain(&song.versions[1 - p.version].timing()).unwrap_or(1.)
    } else {
        1.
    };
    let online = if p.lossless {
        v.lossless.as_ref().is_some_and(|m| m.online || m.changed)
    } else {
        v.online || v.changed
    };
    send_command(json!({"play":p.playing, "online":online, "song":song.id,"version":v.id,
        "lossless":p.lossless,"seconds":p.seconds,"seek":seek,"gain":gain}));
}

fn refresh(s: &mut Screen, data: Manifest) {
    let p = &mut s.player;
    let old = s.data.songs.get(p.song);
    let song = data.songs.iter().position(|song| old.is_some_and(|x| x.id == song.id));
    let version = song.and_then(|i| {
        data.songs[i]
            .versions
            .iter()
            .position(|v| old.is_some_and(|x| x.versions[p.version].id == v.id))
    });
    if version.is_none() {
        if old.is_some() {
            s.notice = "This mix has been replaced.".into();
        }
        p.playing = false;
        p.seconds = 0.;
        p.alignment = None;
        p.lossless = false;
    }
    p.song = song.unwrap_or_default();
    p.version = version.unwrap_or_default();
    s.artist = data.artist.clone().unwrap_or_default();
    s.cover = data
        .artwork
        .clone()
        .filter(|a| a.starts_with("data:image/png;base64,") || a.starts_with("data:image/jpeg;base64,"))
        .unwrap_or_else(|| s.mark.clone());
    s.data = data;
}

#[component]
pub fn Guest() -> Element {
    use_hook(start);
    let mut screen = use_signal(|| Screen {
        data: Manifest {
            artist: None,
            artwork: None,
            title: String::new(),
            songs: vec![],
            comments: false,
            expires: 0,
            threads: vec![],
        },
        player: Player {
            song: 0,
            version: 0,
            seconds: 0.,
            playing: false,
            lossless: false,
            matched: false,
            alignment: None,
        },
        artist: String::new(),
        cover: String::new(),
        mark: "/_site/studio.svg".into(),
        owner: false,
        page: Page::Album,
        active_link: false,
        notice: String::new(),
        alias: String::new(),
        draft: None,
        sending: false,
        now: 0,
    });
    let mut status = use_signal(|| "Opening review…".to_string());
    let mut password = use_signal(String::new);
    use_drop(move || {
        send_command(json!({"close":true}));
    });
    use_future(move || async move {
        while let Some(text) = receive().await.as_string() {
            let Ok(msg) = serde_json::from_str::<Value>(&text) else { break };
            let mut s = screen.write();
            if let Some(text) = msg["status"].as_str() {
                status.set(text.into());
                s.data.songs.clear();
                s.data.threads.clear();
                s.player.playing = false;
            } else if msg["posted"] == true {
                s.sending = false;
                if let Some(post) = s.draft.take() {
                    s.alias = post.by;
                }
                s.notice.clear();
            } else if let Some(why) = msg["rejected"].as_str() {
                s.sending = false;
                s.notice = why.into();
            } else if msg["resume"] == true && !s.data.songs.is_empty() {
                sound(&s, false);
            } else if let Some(text) = msg["notice"].as_str() {
                s.notice = text.into();
                if msg["paused"] == true {
                    s.player.playing = false;
                }
            } else if msg.get("songs").is_some() {
                let Ok(data) = serde_json::from_value::<Manifest>(msg) else {
                    send_command(json!({"close":true}));
                    status.set("Review unavailable".into());
                    break;
                };
                if data.songs.is_empty()
                    || data
                        .songs
                        .iter()
                        .any(|song| !(1..=2).contains(&song.versions.len()) || song.versions.iter().any(|v| v.rate == 0 || v.length == 0))
                {
                    send_command(json!({"close":true}));
                    status.set("No mixes available".into());
                    break;
                }
                refresh(&mut s, data);
                status.set(String::new());
                sound(&s, false);
            } else if s.player.playing {
                if let Some(t) = msg["time"].as_f64() {
                    s.player.seconds = t;
                } else if msg["ended"] == true {
                    if s.player.song + 1 < s.data.songs.len() {
                        s.player = s.choose(s.player.song + 1, 0);
                    } else {
                        s.player.playing = false;
                        s.player.seconds = 0.;
                    }
                    sound(&s, true);
                } else if msg["paused"] == true {
                    s.player.playing = false;
                }
            }
        }
    });
    let send = move |action: Action| {
        let mut s = screen.write();
        match action {
            Action::Play(next) => {
                if next.playing {
                    send_command(json!({"manual":true}));
                }
                let seek = s.player.seconds != next.seconds;
                s.player = next;
                sound(&s, seek);
            }
            Action::Post(post) => {
                s.sending = true;
                send_command(json!({"post":post}));
            }
            _ => {}
        }
    };
    rsx! {
        style{"body{{margin:0;background:black;color:white;font:15px Archivo,system-ui}} #main{{height:100dvh;display:flex;flex-direction:column}} .gate{{margin:auto}} .gate input,.gate button{{background:#24252a;color:white;border:none;padding:14px;border-radius:10px}}"}
        if status.read().is_empty(){AlbumReview{screen,send}}else{
            div{class:"gate",p{role:"status","{status}"}
                if let Some(d)=&screen.read().draft{textarea{readonly:true,value:"{d.body}"}}
                if matches!(status().as_str(),"Password required"|"That is not the password."|"Too many tries. Wait a minute.") {
                    input{r#type:"password",aria_label:"Password",value:"{password}",oninput:move |e|password.set(e.value())}
                    button{onclick:move |_|{send_command(json!({"password":password()}));password.set(String::new());},"Continue"}
                }
            }
        }
    }
}
