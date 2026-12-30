use crate::fake::{DAY, Home};
use dioxus::prelude::*;
use review_view::album::{Action, AlbumReview, Page, Screen};

fn sound(s: &Screen) {
    let p = &s.player;
    let song = &s.data.songs[p.song];
    let version = &song.versions[p.version];
    let gain = if p.matched && song.versions.len() == 2 {
        version.timing().matched_gain(&song.versions[1 - p.version].timing()).unwrap_or(1.)
    } else {
        1.
    };
    let args = (
        p.playing && version.online,
        p.seconds,
        p.version,
        gain,
        p.lossless,
        version.length as f64 / f64::from(version.rate),
    );
    let script = document::eval(include_str!("tone.js"));
    let _ = script.send(args);
}

pub fn app() -> Element {
    let mut home = use_signal(Home::new);
    let mut screen = use_signal(|| home.peek().screen());
    let mut guest = use_signal(|| false);
    let mut locked = use_signal(|| false);
    let mut password = use_signal(String::new);
    let mut error = use_signal(String::new);
    let mut auth = use_signal(String::new);
    use_future(move || async move {
        let mut timer = document::eval("for (;;) {await new Promise(ok=>setTimeout(ok,200)); dioxus.send(window.reviewTime?.() ?? -1);}");
        while let Ok(t) = timer.recv::<f64>().await {
            if t < 0. || !screen.peek().player.playing {
                continue;
            }
            let mut s = screen.write();
            let p = &s.player;
            let v = &s.data.songs[p.song].versions[p.version];
            if t >= v.length as f64 / f64::from(v.rate) {
                if p.song + 1 < s.data.songs.len() {
                    s.player = s.choose(p.song + 1, 0);
                } else {
                    s.player.playing = false;
                    s.player.seconds = 0.;
                }
                sound(&s);
            } else {
                s.player.seconds = t;
            }
        }
    });
    let mut stop = move || {
        let mut s = screen.write();
        s.player.playing = false;
        sound(&s);
    };
    let mut enter = move |key: String| {
        let h = home.peek();
        match h.open(&key) {
            Ok(data) => {
                let mut s = h.screen();
                s.data = data;
                s.owner = false;
                s.page = Page::Album;
                s.player.song = 0;
                s.player.seconds = 0.;
                s.mark = "studio-transparent.svg".into();
                s.alias = h.alias.clone();
                screen.set(s);
                locked.set(false);
                auth.set(key);
                error.set(String::new());
            }
            Err(code) => {
                locked.set(true);
                error.set(if code == 401 { "Password required" } else { "This link has ended" }.into());
            }
        }
    };
    let send = move |action: Action| {
        let mut h = home.write();
        let mut s = screen.write();
        s.notice.clear();
        match action {
            Action::Play(next) => {
                s.player = next;
                sound(&s);
            }
            Action::Publish { label, note, .. } if s.owner => {
                h.publish(s.player.song, label, note);
                s.player.version = 0;
                s.player.playing = false;
                s.player.seconds = 0.;
                s.player.alignment = None;
                sound(&s);
                s.page = Page::Versions;
                s.notice = "Published in this fixture".into();
            }
            Action::Share { rights, password } if s.owner => {
                h.all.threads.clear();
                h.alias.clear();
                h.rights = Some(rights);
                h.password = password;
                s.active_link = true;
                s.notice = "Local preview ready".into();
            }
            Action::End if s.owner => {
                h.rights = None;
                h.password.clear();
                s.active_link = false;
                s.notice = "Link ended".into();
            }
            Action::Post(post) => {
                let key = auth();
                let result = h.record((!s.owner).then_some(key.as_str()), post);
                if result.is_ok() {
                    s.draft = None;
                } else {
                    s.notice = "Comment unavailable".into();
                }
                if !s.owner {
                    s.alias = h.alias.clone();
                }
            }
            Action::Resolve(id, done) if s.owner => {
                if let Some(n) = h.all.threads.iter_mut().find(|n| n.id == id) {
                    n.done = done;
                }
            }
            _ => return,
        }
        if s.owner {
            s.data = h.all.clone();
        } else if let Ok(m) = h.open(&auth()) {
            s.data = m;
        } else {
            s.player.playing = false;
            sound(&s);
            locked.set(true);
        }
    };
    rsx! {
        style {"body{{margin:0;background:black;color:white;font:15px Archivo,system-ui}} #main{{height:100dvh;display:flex;flex-direction:column}} nav{{padding:6px;display:flex;gap:6px;background:#15151a}} nav button{{background:#2e3037;color:white;border:none;border-radius:8px;padding:7px}}"}
        nav {
            button {onclick:move |_|{stop();guest.set(false);locked.set(false);auth.set(String::new());screen.set(home.peek().screen());},"Session"}
            button {onclick:move |_|{stop();guest.set(true);enter(String::new());},"Guest"}
            if guest() && !locked() {
                button {onclick:move |_|{
                    let online=!home.peek().online;
                    home.write().online=online;
                    let mut s=screen.write();s.data=home.peek().open(&auth()).unwrap();sound(&s);
                },if home.read().online {"Go offline"}else{"Reconnect"}}
                button {onclick:move |_|{stop();home.write().rights=None;enter(String::new());},"End"}
                button {onclick:move |_|{stop();home.write().now+=366*DAY;enter(String::new());},"Expire"}
            }
        }
        if locked(){
            p{"{error}"}
            if home.read().rights.as_ref().is_some_and(|r|r.expires>home.read().now){
                input{r#type:"password",aria_label:"Password",value:"{password}",oninput:move |e|password.set(e.value())}
                button{onclick:move |_|{enter(password());password.set(String::new());},"Continue"}
            }
        }else{AlbumReview{screen,send}}
    }
}
