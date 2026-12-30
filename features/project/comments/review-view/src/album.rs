//! The same review in Session and on the guest page. Only the host holds
//! a credential or can start playback, publish, or change a link.
use dioxus::prelude::*;
use mix_review::album::{
    Alignment,
    drive::{Manifest, Post, Rights, Version},
};

const STYLE: &str = include_str!("../assets/album.css");

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Page {
    Album,
    Versions,
    Comments,
    Publish,
    Share,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Player {
    pub song: usize,
    pub version: usize,
    pub seconds: f64,
    pub playing: bool,
    pub matched: bool,
    pub lossless: bool,
    pub alignment: Option<Alignment>,
}

#[derive(Clone, PartialEq)]
pub struct Screen {
    pub data: Manifest,
    pub player: Player,
    pub artist: String,
    pub cover: String,
    pub mark: String,
    pub owner: bool,
    pub page: Page,
    pub active_link: bool,
    pub notice: String,
    pub alias: String,
    pub now: u64,
}

pub enum Action {
    Play(Player),
    Publish { label: String, note: String },
    Share { rights: Rights, password: String },
    End,
    Post(Post),
    Resolve(String, bool),
}

fn clock(at: f64) -> String {
    let s = at as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

impl Screen {
    pub fn choose(&self, song: usize, version: usize) -> Player {
        let mut p = self.player.clone();
        let versions = &self.data.songs[song].versions;
        if song == p.song && version != p.version {
            let switch = versions[p.version].timing().switch_to(&versions[version].timing(), p.seconds);
            p.seconds = switch.seconds;
            p.alignment = Some(switch.alignment);
        } else if song != p.song {
            p.seconds = 0.;
            p.alignment = None;
        }
        p.song = song;
        p.version = version;
        p.lossless &= versions[version].lossless.is_some();
        p
    }
}

#[component]
pub fn AlbumReview(mut screen: Signal<Screen>, send: EventHandler<Action>) -> Element {
    let state = screen.read();
    let p = &state.player;
    let Some(song) = state.data.songs.get(p.song) else {
        return rsx! {"No mixes published yet."};
    };
    let Some(v) = song.versions.get(p.version) else {
        return rsx! {"This version is no longer shared."};
    };
    let owner = state.owner;
    let page = state.page;
    let album = page == Page::Album;
    let title = if album { &state.data.title } else { &song.title };
    let subtitle = if album {
        format!("{} songs", state.data.songs.len())
    } else {
        state.data.title.clone()
    };
    let playing = p.playing;
    let online = if p.lossless {
        v.lossless.as_ref().is_some_and(|m| m.online)
    } else {
        v.online
    };
    let size = state.data.songs.len();
    let index = p.song;
    let duration = v.length as f64 / f64::from(v.rate);
    let move_to = move |song: usize| {
        let mut next = screen.peek().choose(song, 0);
        next.playing = true;
        send.call(Action::Play(next));
    };
    let play = move |_| {
        let mut next = screen.peek().player.clone();
        next.playing = !next.playing;
        send.call(Action::Play(next));
    };
    let label = if playing { "Ⅱ" } else { "▶" };
    let back = if album { "Track list" } else { "‹　Album" };
    rsx! {
        style { {STYLE} }
        div { class:"album-review",
            section { class:if owner {"own"}else{""},
                header {
                    img { src:"{state.mark}",alt:"" }
                    b { if owner {"Session"} else {"FastTrackStudio"} }
                    span { "Album review" }
                    if !album {button {class:"push",onclick:move |_|screen.write().page=Page::Album,"{back}"}}
                }
                main {
                    aside {
                        div {class:if album {"summary"}else{"summary compact"},
                            img {class:"art",src:"{state.cover}",alt:""}
                            div { h1 {"{title}"} p {"{state.artist} · {subtitle}"} }
                        }
                        if album {
                            div {class:"actions",button {class:"primary",onclick:move |_|move_to(0),"▶　Play album"}}
                        } else {
                            Wave { version:v.clone(), position:p.seconds,
                                pins:state.data.threads.iter().filter(|n|n.post.song==song.id && n.post.version==v.id && n.post.parent.is_none()).map(|n|(n.post.at,n.post.until)).collect::<Vec<_>>(), seek:move |seconds| {
                                let mut next=screen.peek().player.clone();
                                next.seconds=seconds;
                                send.call(Action::Play(next))
                            }}
                            div {class:"spread",time {"{clock(p.seconds)}"} time {"{clock(duration)}"}}
                            if !online {p {role:"status","Home is offline" if playing {" · Waiting to play"}}}
                            if matches!(page,Page::Versions|Page::Comments) {
                                div {class:"transport",button {disabled:index==0,onclick:move |_|move_to(index-1),"◀Ⅰ"}
                                    button { class:"play",onclick:play,"{label}" }
                                    button { disabled:index+1==size,onclick:move |_|move_to(index+1),"Ⅰ▶" }
                                }
                            }
                        }
                        if !state.notice.is_empty() {p {role:"status","{state.notice}"}}
                    }
                    article {
                        match page {
                            Page::Album=>rsx!{
                                div {class:"spread", h3 {"Track list"} small {"Current mixes"}}
                                div {class:"list",for (i,s) in state.data.songs.iter().enumerate() {
                                    if let Some(current)=s.versions.first() {
                                        button {class:"item",onclick:move |_|{
                                            if index!=i {move_to(i);}
                                            screen.write().page=Page::Versions;
                                        },
                                        time {"{i+1:02}"}
                                        div {b {class:if index==i {"blue"} else {""},"{s.title}"} small {"{current.label}" if !current.online {" · Home is offline"}}}
                                        time {class:"push","{clock(current.length as f64/f64::from(current.rate))}"}
                                        }
                                    }
                                }}
                            },
                            Page::Versions=>rsx!{
                                div {class:"spread",h2 { if owner {"Versions"} else {"Compare"} }
                                    if owner {button {onclick:move |_|screen.write().page=Page::Publish,"+ Publish"}}
                                    else if let Some(alignment)=p.alignment {
                                        small {match alignment {Alignment::Time=>"Aligned by time",Alignment::Bar(_)=>"Aligned by bar"}}
                                    }
                                }
                                for (i,mix) in song.versions.iter().enumerate() {
                                    button {class:"item",onclick:move |_|{
                                        let next=screen.peek().choose(index,i);
                                        send.call(Action::Play(next))
                                    },
                                        div {b {class:if p.version==i {"blue"}else{""},"{mix.label}" if p.version==i {"　✓"}}
                                            small {if i==0 {"Current · "} if let Some(db)=mix.lufs {"{db:.1} LUFS"} else {"Loudness unknown"}}
                                        }
                                        time {class:"push","{clock(mix.length as f64/f64::from(mix.rate))}"}
                                    }
                                }
                                if song.versions.len()==2 && song.versions.iter().all(|v|v.lufs.is_some()) {
                                    Switch {name:"Match loudness",on:p.matched,change:move |on|{
                                        let mut next=screen.peek().player.clone();next.matched=on;send.call(Action::Play(next))
                                    }}
                                }
                                if v.lossless.is_some() { Switch {name:"Lossless",on:p.lossless,change:move |on|{
                                    let mut next=screen.peek().player.clone();next.lossless=on;send.call(Action::Play(next))
                                }}
                                }
                                if !v.note.is_empty() {p {"{v.note}"}}
                                div {class:"actions",
                                    if state.data.comments {button {onclick:move |_|screen.write().page=Page::Comments,"Comments"}}
                                    if owner {button {class:"primary",onclick:move |_|screen.write().page=Page::Share,"Share review"}}
                                }
                            },
                            Page::Comments if state.data.comments=>rsx!{Conversation {screen,send}},
                            Page::Publish if owner=>rsx!{Publish {screen,send}},
                            Page::Share if owner=>rsx!{Share {screen,send}},
                            _=>rsx!{"Access ended."}
                        }
                    }
                }
                if album {
                    footer {div {class:"row",img{class:"art",src:"{state.cover}",alt:""} div {b{"{song.title}"}small{"{v.label} · {clock(p.seconds)}"}}}
                    button {onclick:play,"{label}"}}
                } else if page!=Page::Versions {
                    footer {button {onclick:move |_|screen.write().page=Page::Versions,"‹　Versions"}}
                }
            }
        }
    }
}

#[component]
fn Switch(name: String, on: bool, change: EventHandler<bool>) -> Element {
    rsx! {button {class:"item",role:"switch",aria_checked:on,onclick:move |_|change.call(!on),
        b{"{name}"} span{class:if on {"push toggle on"}else{"push toggle"}}
    }}
}

#[component]
fn Wave(version: Version, position: f64, pins: Vec<(u64, Option<u64>)>, seek: EventHandler<f64>) -> Element {
    let duration = version.length as f64 / f64::from(version.rate);
    let x = position / duration * 100.;
    rsx! {
        div {class:"wave",
            svg {width:"100%",height:"96",view_box:"0 0 360 96",preserve_aspect_ratio:"none",
                for part in &version.sections {
                    {
                        let [r,g,b]=part.rgb.unwrap_or([110,180,240]);
                        rsx!{text {x:"{part.at as f64/version.length as f64*360.}",y:"14",fill:"rgb({r},{g},{b})","{part.name}"}}
                    }
                }
                for (i,peak) in version.waveform.chunks_exact(2).enumerate() {
                    {
                        let t=2.*i as f64/version.waveform.len() as f64;
                        let [r,g,b]=version.sections.iter().rev().find(|s|s.at as f64<=t*version.length as f64).and_then(|s|s.rgb).unwrap_or([110,180,240]);
                        let top=56.-peak[1].clamp(-1.,1.)*36.;let height=(peak[1]-peak[0]).clamp(0.,2.)*36.;
                        rsx!{rect {x:"{360.*t}",y:"{top}",width:"{600./version.waveform.len() as f64}",height:"{height}",fill:"rgb({r},{g},{b})"}}
                    }
                }
                for (start,end) in pins {
                    {
                        let unit=360./version.length as f64;
                        let left=start as f64*unit;
                        let width=end.unwrap_or(start).saturating_sub(start) as f64*unit;
                        rsx!{
                            rect{x:"{left}",y:"22",width:"{width}",height:"70",fill:"white",opacity:"0.16"}
                            circle{cx:"{left}",cy:"24",r:"4",fill:"white"}
                        }
                    }
                }
                rect {x:"{x}%",y:"18",width:"2",height:"78",fill:"white"}
            }
            input {r#type:"range",aria_label:"Seek",min:"0",max:"{duration}",step:"0.01",value:"{position}",
                oninput:move |e|if let Ok(at)=e.value().parse(){seek.call(at)}}
        }
    }
}

#[component]
fn Conversation(screen: Signal<Screen>, send: EventHandler<Action>) -> Element {
    let state = screen.read();
    let p = &state.player;
    let song = &state.data.songs[p.song];
    let version = &song.versions[p.version];
    let rate = f64::from(version.rate);
    let mut body = use_signal(String::new);
    let mut name = use_signal(|| state.alias.clone());
    let mut parent = use_signal(|| None::<String>);
    let mut at = use_signal(|| p.seconds);
    let mut until = use_signal(String::new);
    let post = Post {
        song: song.id.clone(),
        version: version.id.clone(),
        at: (at() * rate).round() as u64,
        until: until().parse::<f64>().ok().map(|s| (s * rate).round() as u64),
        by: name(),
        body: body(),
        parent: parent(),
    };
    let valid = state.data.accepts(&post) && (until().is_empty() || post.until.is_some());
    rsx! {
        div {class:"spread",h2{"Comments"}small{"{version.label}"}}
        for n in state.data.threads.iter().filter(|n|n.post.song==song.id && n.post.version==version.id) {
            {
                let id=n.id.clone();
                let key=id.clone();
                let done=n.done;
                let start=n.post.at as f64/rate;
                let end=n.post.until.map(|s|(s as f64/rate).to_string()).unwrap_or_default();
                rsx!{div {class:"note",key:"{n.id}",
                    div {class:"spread", b{if n.post.parent.is_some() {"↳ "}"{n.post.by}"}
                        button {onclick:move |_|{let mut next=screen.peek().player.clone();next.seconds=start;send.call(Action::Play(next))},
                            "{clock(start)}" if let Some(stop)=n.post.until {" – {clock(stop as f64/rate)}"}
                        }
                    }
                    p{"{n.post.body}"}
                    if n.post.parent.is_none() {
                        div {class:"actions",
                            button{onclick:move |_|{parent.set(Some(id.clone()));at.set(start);until.set(end.clone());},"Reply"}
                            if state.owner {button {onclick:move |_|send.call(Action::Resolve(key.clone(),!done)),if done {"Reopen"}else{"Resolve"}}}
                            else if done {small{"Resolved"}}
                        }
                    }
                }}
            }
        }
        if state.alias.is_empty() {
            label {"Your name" input {maxlength:"60",value:"{name}",oninput:move |e|name.set(e.value())}}
        }
        if parent().is_none() {
            div {class:"row",
                label {"From (s)" input {r#type:"number",min:"0",step:"0.01",value:"{at}",oninput:move |e|if let Ok(t)=e.value().parse(){at.set(t)}}}
                label {"To (optional)" input {r#type:"number",min:"0",step:"0.01",value:"{until}",oninput:move |e|until.set(e.value())}}
            }
        } else {button {onclick:move |_|parent.set(None),"Cancel reply"}}
        textarea {placeholder:"What did you hear?",maxlength:"2000",value:"{body}",oninput:move |e|body.set(e.value())}
        button {class:"primary",disabled:!valid,onclick:move |_|{send.call(Action::Post(post.clone()));body.set(String::new());parent.set(None);},
            if parent().is_some() {"Send reply"}else{"Post comment"}
        }
    }
}

#[component]
fn Publish(screen: Signal<Screen>, send: EventHandler<Action>) -> Element {
    let mut label = use_signal(String::new);
    let mut note = use_signal(String::new);
    let state = screen.read();
    let current = &state.data.songs[state.player.song].versions[0].label;
    rsx! {
        h2{"Publish a version"}
        p{"This song · {state.data.songs[state.player.song].title}"}
        hr{}
        label{"Version name" input {value:"{label}",maxlength:"80",oninput:move |e|label.set(e.value())}}
        label{"Note for listeners" textarea {value:"{note}",maxlength:"1000",oninput:move |e|note.set(e.value())}}
        h3{"Make current"} p{"{current} becomes the previous mix. Older mixes leave the link and stay on this computer."}
        div {class:"actions",button {class:"primary",disabled:label().trim().is_empty(),onclick:move |_|send.call(Action::Publish{label:label(),note:note()}),"Export & publish"}}
    }
}

#[component]
fn Share(screen: Signal<Screen>, send: EventHandler<Action>) -> Element {
    let state = screen.read();
    let song = &state.data.songs[state.player.song];
    let mut album = use_signal(|| true);
    let mut comments = use_signal(|| true);
    let mut both = use_signal(|| true);
    let mut password = use_signal(String::new);
    let mut days = use_signal(|| 30u64);
    let id = song.id.clone();
    let now = state.now;
    rsx! {
        h2{"Review link"}
        if state.active_link {
            p{"This link is active. Ending it stops playback for everyone using it."}
            button {class:"red",onclick:move |_|send.call(Action::End),"End link now"}
        } else {
            div {class:"choice",
                button {class:if album() {"active"}else{""},onclick:move |_|album.set(true),"{state.data.title}"}
                button {class:if !album() {"active"}else{""},onclick:move |_|album.set(false),"{song.title}"}
            }
            Switch {name:"Allow comments",on:comments(),change:move |v|comments.set(v)}
            Switch {name:"Include previous mix",on:both(),change:move |v|both.set(v)}
            label {"Password (optional)" input {r#type:"password",autocomplete:"new-password",value:"{password}",oninput:move |e|password.set(e.value())}}
            label {"Expires in days" input {r#type:"number",min:"1",max:"365",value:"{days}",oninput:move |e|days.set(e.value().parse().unwrap_or_default())}}
            button {class:"primary",disabled:!(1..=365).contains(&days()),onclick:move |_|{
                send.call(Action::Share{rights:Rights{song:(!album()).then(||id.clone()),both:both(),comments:comments(),expires:now+days()*86_400_000},password:password()});
                password.set(String::new());
            },"Create link"}
        }
    }
}

#[cfg(target_family = "wasm")]
pub mod guest;

impl Screen {
    pub fn member(data: Manifest, song: &str, active_link: bool, now: u64, mark: String, alias: String) -> Self {
        let index = data.songs.iter().position(|entry| entry.id == song).unwrap_or_default();
        Self {
            artist: data.artist.clone().unwrap_or_default(),
            cover: data
                .artwork
                .clone()
                .filter(|a| a.starts_with("data:image/png;base64,") || a.starts_with("data:image/jpeg;base64,"))
                .unwrap_or_else(|| mark.clone()),
            data,
            owner: true,
            active_link,
            now,
            mark,
            alias,
            page: Page::Versions,
            notice: String::new(),
            player: Player {
                song: index,
                version: 0,
                seconds: 0.,
                playing: false,
                matched: false,
                lossless: false,
                alignment: None,
            },
        }
    }
}
