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
    pub draft: Option<Post>,
    pub sending: bool,
    pub now: u64,
}

pub enum Action {
    Play(Player),
    Publish {
        title: Option<String>,
        label: String,
        note: String,
    },
    Share {
        rights: Rights,
        password: String,
    },
    End,
    EndOther(String),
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

fn song_count(count: usize) -> String {
    if count == 1 { "1 song".into() } else { format!("{count} songs") }
}

#[test]
fn song_count_agrees_with_the_number_of_songs() {
    assert_eq!(song_count(1), "1 song");
    assert_eq!(song_count(2), "2 songs");
    assert_eq!(song_count(0), "0 songs");
}

fn subtitle_with_artist(artist: &str, subtitle: String) -> String {
    if artist.trim().is_empty() {
        subtitle
    } else {
        format!("{artist} · {subtitle}")
    }
}

fn guest_label(by: &str, member: bool) -> bool {
    !member && !by.trim().eq_ignore_ascii_case("Guest")
}

#[test]
fn review_labels_omit_missing_and_repeated_names() {
    assert_eq!(subtitle_with_artist("  ", "Mix".into()), "Mix");
    assert_eq!(subtitle_with_artist("Artist", "Mix".into()), "Artist · Mix");
    assert!(!guest_label("Guest", false));
    assert!(guest_label("Sam", false));
    assert!(!guest_label("Sam", true));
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
        song_count(state.data.songs.len())
    } else {
        state.data.title.clone()
    };
    let subtitle = subtitle_with_artist(&state.artist, subtitle);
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
    let label = if playing { "Pause" } else { "Play" };
    let icon = if playing {
        "M6 4h4.2v16H6zM13.8 4H18v16h-4.2z"
    } else {
        "M7 4.5v15l12.5-7.5z"
    };
    let mut selection = use_signal(|| None::<(f64, f64)>);
    let mut anchor = use_signal(|| None::<f64>);
    let share = page == Page::Share;
    let comments = page == Page::Comments;
    let progress = 100. * p.seconds / duration;
    let version_key = format!("{}-{}", song.id, v.id);
    use_effect(use_reactive((&version_key,), move |_| {
        selection.set(None);
        anchor.set(None);
    }));
    let back = if matches!(page, Page::Comments | Page::Share | Page::Publish) {
        if owner { "Versions" } else { "Compare" }
    } else {
        "Album"
    };
    rsx! {
        style { {STYLE} }
        div { class:"album-review",
            section { class:if owner {"own"}else{""},
                header {
                    img { src:"{state.mark}",alt:"" }
                    b { if owner {"Session"} else {"FastTrackStudio"} }
                    span { "Album review" }
                    if !album {button {class:"push",onclick:move |_|screen.write().page=if page==Page::Versions {Page::Album}else{Page::Versions},"{back}"}}
                }
                main {class:if share {"sharing"}else if comments {"conversation"}else{""},
                    aside {
                        div {class:if album {"summary"}else{"summary compact"},
                            img {class:"art",src:"{state.cover}",alt:""}
                            div { h1 {"{title}"} p {"{subtitle}"} }
                        }
                        if album {
                            div {class:"actions",button {class:"primary",onclick:move |_|move_to(0),svg{class:"i",view_box:"0 0 24 24",path{d:"M7 4.5v15l12.5-7.5z"}} " Play album"}}
                        } else if !share {
                            Wave { version:v.clone(),selection:selection(), position:p.seconds,
                                pins:state.data.threads.iter().filter(|n|n.post.song==song.id && n.post.version==v.id && n.post.parent.is_none()).map(|n|(n.post.at,n.post.until)).collect::<Vec<_>>(), seek:move |seconds| {
                                let mut next=screen.peek().player.clone();
                                next.seconds=seconds;
                                if let Some(t)=anchor(){selection.set(Some((t.min(seconds),t.max(seconds))))}
                                send.call(Action::Play(next))
                            }}
                            div {class:"track",span {style:"width:{progress}%" }}
                            div {class:"spread",time {"{position(v,(p.seconds*f64::from(v.rate)) as u64)}"} time {"{clock(duration)}"}}
                            if v.changed || (owner || p.lossless) && v.lossless.as_ref().is_some_and(|m|m.changed) || state.notice==UNAVAILABLE {
                                if owner {p{role:"status","The file changed. Publish this mix again."}}
                                else {
                                    p{role:"status","{UNAVAILABLE}"}
                                    button{onclick:move |_|{
                                        let mut next=screen.peek().player.clone();
                                        next.playing=true;
                                        send.call(Action::Play(next));
                                    },"Try again"}
                                }
                            }
                            else if !online {p {role:"status","The computer with this music is off or not connected." if playing {" Playback will resume when it reconnects."}}}
                            if matches!(page,Page::Versions|Page::Comments) {
                                div {class:"transport",button {aria_label:"Previous song",disabled:index==0,onclick:move |_|move_to(index-1),svg{class:"i",view_box:"0 0 24 24",path{d:"M12.2 12L22 5.6v12.8zM2 12l9.8-6.4v12.8z"}}}
                                    button { class:"play",onclick:play,aria_label:label,svg{class:"i",view_box:"0 0 24 24",path{d:icon}} }
                                    button {aria_label:"Next song",disabled:index+1==size,onclick:move |_|move_to(index+1),svg{class:"i",view_box:"0 0 24 24",path{d:"M11.8 12L2 5.6v12.8zM22 12l-9.8-6.4v12.8z"}}}
                                }
                            }
                        }
                        if !state.notice.is_empty() && state.notice!=UNAVAILABLE {p {role:"status","{state.notice}"}}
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
                                        div {b {class:if index==i {"blue"} else {""},"{s.title}"} small {"{current.label}" if !current.online {" · Computer disconnected"}}}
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
                            Page::Comments if state.data.comments || state.draft.is_some()=>rsx!{Conversation {key:"{version_key}",screen,send,selection,anchor}},
                            Page::Publish if owner=>rsx!{Publish {screen,send}},
                            Page::Share if owner=>rsx!{Share {screen,send}},
                            _=>rsx!{"Access ended."}
                        }
                    }
                }
                if album {
                    footer {div {class:"row",img{class:"art",src:"{state.cover}",alt:""} div {b{"{song.title}"}small{"{v.label} · {clock(p.seconds)}"}}}
                    button {onclick:play,aria_label:label,svg{class:"i",view_box:"0 0 24 24",path{d:icon}}}}
                } else if page==Page::Publish {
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
fn Wave(selection: Option<(f64, f64)>, version: Version, position: f64, pins: Vec<(u64, Option<u64>)>, seek: EventHandler<f64>) -> Element {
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
                if let Some((from,to))=selection{rect{x:"{360.*from/duration}",y:"19",height:"77",width:"{360.*(to-from)/duration}",fill:"white",opacity:"0.25"}}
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
            input {r#type:"range",aria_label:"Seek",min:"0",max:"{duration}",step:"0.001",value:"{position}",
                oninput:move |e|if let Ok(at)=e.value().parse(){seek.call(at)}}
        }
    }
}

fn position(v: &Version, at: u64) -> String {
    if let Some(pair) = v.bars.windows(2).find(|b| (b[0].at..b[1].at).contains(&at)) {
        let ticks = (at - pair[0].at) as u128 * 100 * u128::from(pair[0].beats.unwrap_or(4)) / (pair[1].at - pair[0].at) as u128;
        return format!("{}.{}.{:02}", pair[0].number, ticks / 100 + 1, ticks % 100);
    }
    clock(at as f64 / f64::from(v.rate))
}

#[component]
fn Conversation(
    mut screen: Signal<Screen>,
    send: EventHandler<Action>,
    mut selection: Signal<Option<(f64, f64)>>,
    mut anchor: Signal<Option<f64>>,
) -> Element {
    let state = screen.read();
    let p = &state.player;
    let song = &state.data.songs[p.song];
    let v = &song.versions[p.version];
    let rate = f64::from(v.rate);
    let mut begin = move |(at, until, parent)| {
        let mut s = screen.write();
        if s.draft.is_some() {
            return;
        }
        let song = &s.data.songs[s.player.song];
        s.draft = Some(Post {
            song: song.id.clone(),
            version: song.versions[s.player.version].id.clone(),
            at,
            until,
            by: s.alias.clone(),
            body: String::new(),
            parent,
        });
    };
    let sending = state.sending;
    let range = selection();
    let start = range.map_or(p.seconds, |r| r.0);
    let at = ((start * rate).round() as u64).min(v.length.saturating_sub(1));
    let until = range.map(|r| (r.1 * rate).round() as u64).filter(|t| *t > at);
    let rows = state
        .data
        .threads
        .iter()
        .filter(|n| n.post.version == v.id && n.post.song == song.id)
        .collect::<Vec<_>>();
    rsx! {
        div{class:"spread",h2{"Comments"} small{"{v.label}"}}
        div{class:"notes",
            for root in rows.iter().filter(|n|n.post.parent.is_none()){
                for note in std::iter::once(root).chain(rows.iter().filter(|r|r.post.parent.as_ref()==Some(&root.id))){
                    {
                        let id=note.id.clone();
                        let reply=id.clone();
                        let done=note.done;
                        let top=note.post.parent.is_none();
                        let t=note.post.at;
                        let end=note.post.until;
                        rsx!{div{class:if top{"note"}else{"note answer"},key:"{id}",
                            div{class:"row",
                                b{"{note.post.by}" if guest_label(&note.post.by, note.member) {span{class:"mut"," · Guest"}}}
                                button{class:"stamp",onclick:move |_|{
                                    let mut next=screen.peek().player.clone();next.seconds=t as f64/rate;
                                    anchor.set(None);selection.set(end.map(|e|(next.seconds,e as f64/rate)));send.call(Action::Play(next));
                                },"{position(v,t)}" if let Some(to)=end{" – {position(v,to)}"}}
                                if top && state.owner{
                                    button{class:if done{"push blue"}else{"push"},aria_label:if done{"Reopen"}else{"Resolve"},onclick:move |_|send.call(Action::Resolve(id.clone(),!done)),
                                        svg{width:"18",height:"18",view_box:"0 0 24 24",fill:"none",stroke:"currentColor",stroke_width:"2",path{d:"M4 12l5 5L20 6"}}
                                    }
                                }else if done{small{class:"push","Resolved"}}
                            }
                            p{"{note.post.body}"}
                            if top && state.draft.is_none(){button{class:"reply",onclick:move |_|begin((t,end,Some(reply.clone()))),"Reply"}}
                        }}
                    }
                }
            }
        }
        div{class:"composer",
            if let Some(post)=state.draft.clone(){
                {
                    let same=post.version==v.id && post.song==song.id;
                    rsx!{
                        div{class:"spread",
                            if same{time{"{position(v,post.at)}" if let Some(end)=post.until{" – {position(v,end)}"}}}
                            else{p{"This draft belongs to a different mix."}}
                            button{disabled:sending,onclick:move |_|screen.write().draft=None,"Cancel"}
                        }
                        if state.alias.is_empty(){input{disabled:sending,aria_label:"Your name",placeholder:"Your name",maxlength:"60",value:"{post.by}",oninput:move |e|if let Some(d)=screen.write().draft.as_mut(){d.by=e.value()}}}
                        textarea{readonly:sending,autofocus:true,placeholder:"Add a comment",maxlength:"2000",value:"{post.body}",oninput:move |e|if let Some(d)=screen.write().draft.as_mut(){d.body=e.value()}}
                        button{class:"primary",disabled:sending||!same||!state.data.accepts(&post),onclick:move |_|{send.call(Action::Post(post.clone()));selection.set(None);anchor.set(None);},if post.parent.is_some(){"Send reply"}else{"Post comment"}}
                    }
                }
            }else{
                div{class:"spread",
                    button{class:"plain",onclick:move |_|begin((at,until,None)),"Add a comment"}
                    button{class:"reply",onclick:move |_|{if anchor().is_some()||selection().is_some(){anchor.set(None);selection.set(None);}else{anchor.set(Some(start));}},if range.is_some(){"Clear range"}else if anchor().is_some(){"Seek to end"}else{"Select range"}}
                }
            }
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
        div {class:"actions",button {class:"primary",disabled:label().trim().is_empty(),onclick:move |_|send.call(Action::Publish{title:None,label:label(),note:note()}),"Export & publish"}}
    }
}

#[component]
fn Share(screen: Signal<Screen>, send: EventHandler<Action>) -> Element {
    let state = screen.read();
    let mut songs = use_signal(|| state.data.songs.iter().map(|s| s.id.clone()).collect::<Vec<_>>());
    let mut choosing = use_signal(|| false);
    let mut both = use_signal(|| true);
    let mut comments = use_signal(|| true);
    let mut lossless = use_signal(|| false);
    let mut password = use_signal(String::new);
    let now = state.now;
    let mut end = use_signal(|| {
        jiff::Timestamp::from_millisecond((now + 30 * 86_400_000) as i64)
            .unwrap_or(jiff::Timestamp::UNIX_EPOCH)
            .to_zoned(jiff::tz::TimeZone::system())
            .date()
            .to_string()
    });
    let date = end().parse::<jiff::civil::Date>().ok();
    let display = date.map(|d| d.strftime("%-d %b").to_string()).unwrap_or_default();
    let expires = date
        .and_then(|d| d.at(23, 59, 59, 0).to_zoned(jiff::tz::TimeZone::system()).ok())
        .map_or(0, |d| d.timestamp().as_millisecond().max(0) as u64);
    let count = songs.read().len();
    rsx! {
        h2{"Review link"}
        if state.active_link{
            p{"Ending this link stops playback for everyone using it."}
            button{class:"red",onclick:move |_|send.call(Action::End),"End link now"}
        }else{
            button{class:"item spread",onclick:move |_|choosing.toggle(),b{"Songs"} span{if count==1 && state.data.songs.len()==1{"1 song"}else if count==state.data.songs.len(){"All {count} songs"}else{"{count} selected"}"　›"}}
            if choosing(){
                for song in &state.data.songs{
                    {
                        let id=song.id.clone();
                        let checked=songs.read().contains(&id);
                        rsx!{button{class:"item spread",aria_pressed:"{checked}",onclick:move |_|{if checked{songs.write().retain(|s|s!=&id)}else{songs.write().push(id.clone());}},"{song.title}" if checked{span{class:"blue","✓"}}}}
                    }
                }
            }
            div{class:"spread item",b{"Versions"} div{class:"choice",button{class:if !both(){"active"}else{""},onclick:move |_|both.set(false),"Current"}button{class:if both(){"active"}else{""},onclick:move |_|both.set(true),"Both"}}}
            Switch{name:"Allow comments",on:comments(),change:move|on|comments.set(on)}
            Switch{name:"Allow lossless",on:lossless(),change:move|on|lossless.set(on)}
            label{class:"item spread",b{"End date"}span{class:"end-date","{display}" input{aria_label:"End date",r#type:"date",value:"{end}",oninput:move |e|end.set(e.value())}}}
            label{class:"item spread",b{"Password"}input{r#type:"password",placeholder:"Optional",autocomplete:"new-password",value:"{password}",oninput:move|e|password.set(e.value())}}
            if !password.read().is_empty() && password.read().chars().count()<8{p{"Use at least 8 characters."}}
            p{"Anyone with the link" if !password.read().is_empty(){" and password"} " can listen" if comments(){" and comment"} " until the end of that day."}
            div{class:"copy",button{class:"primary",disabled:(!password.read().is_empty() && password.read().chars().count()<8)||count==0||expires<=now||expires>now+365*86_400_000,onclick:move |_|{
                send.call(Action::Share{rights:Rights{songs:songs(),both:both(),comments:comments(),lossless:lossless(),expires},password:password()});password.set(String::new());
            },"Copy link"}}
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
            draft: None,
            sending: false,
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

const UNAVAILABLE: &str = "This mix is not available. Ask for a new one.";
