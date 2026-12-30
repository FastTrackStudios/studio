//! Publish a master rendered by this computer, with the owner’s permission.
use super::{
    Screen,
    drive::{Home, Render},
    unix_ms, use_writer,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use dioxus::prelude::*;
use mix_review::album::drive::Manifest;
use review_view::album::{Action, AlbumReview, Screen as Album};
use std::{
    path::{Path, PathBuf},
    sync::mpsc,
    time::Duration,
};

fn folder(screen: &Screen) -> Option<PathBuf> {
    screen.platform.hub.as_ref()?.borrow().session_folder()
}

fn render(screen: &Screen, report: &render::RenderReport, selected: usize) -> Option<Render> {
    let root = folder(screen)?;
    let req = &report.request.request;
    if root != Path::new(&report.folder)
        || !matches!(req.source, render::Source::Master)
        || !matches!(req.format.file_type, render::FileType::Wav)
    {
        return None;
    }
    let file = report.files.get(selected)?;
    if !root.join(&file.path).canonicalize().ok()?.starts_with(root.canonicalize().ok()?) {
        return None;
    }
    let project = screen.project.peek();
    let start = match req.range {
        render::Range::WholeSong | render::Range::ToMarker { .. } => render::song_start(&project.marks),
        render::Range::Span { from, .. } => from,
        _ => return None,
    };
    let tempo = &project.tempo;
    let first = tempo.bar_at(time::Seconds(start)).bar;
    let bars = (first..first.saturating_add(8192))
        .map(|n| (n, tempo.seconds_at_bar(tempo_map::BarPosition::in_bar(n, 0, 1)).0 - start))
        .take_while(|(_, s)| *s <= file.length_s)
        .filter(|(_, s)| *s >= 0.)
        .map(|(number, t)| (number, t, tempo.signature_at(time::Seconds(t + start)).numerator))
        .collect();
    Some(Render {
        path: root.join(&file.path),
        id: String::new(),
        title: String::new(),
        label: String::new(),
        note: String::new(),
        start,
        bars,
        sections: file
            .marks
            .iter()
            .filter(|m| m.end_s.is_some())
            .map(|m| (m.name.clone(), m.at_s))
            .collect(),
        lufs: file.stats.as_ref().map(|s| s.integrated_lufs),
    })
}

#[component]
pub(crate) fn ReviewMix(report: render::RenderReport, selected: usize) -> Element {
    if crate::launch::product() != crate::launch::Product::Session {
        return rsx! {};
    }
    let screen: Screen = use_context();
    let mut open = use_signal(|| false);

    let Some(mix) = use_hook(|| render(&screen, &report, selected)) else {
        return rsx! {};
    };
    rsx! {
        if open(){
            div{class:"review-mix",style:"position:absolute;inset:5%;background:black;z-index:2;display:flex;flex-direction:column;color:white;",
                style{".review-mix .album-review header{{padding-right:68px}} .review-mix .album-review{{min-height:0;flex:1}}"}
                button{aria_label:"Return to render",style:"position:absolute;right:12px;top:10px;background:none;border:none;color:white;width:44px;height:44px;z-index:1",onclick:move |_|open.set(false),svg{width:"20",height:"20",view_box:"0 0 24 24",stroke:"currentColor",stroke_width:"2",path{d:"M5 5L19 19M19 5L5 19"}}}
                OpenReview{mix,root:PathBuf::from(&report.folder)}
            }
        }else{button{style:"position:absolute;right:5%;top:5%;z-index:2",onclick:move |_|open.set(true),"Review this mix"}}
    }
}

#[component]
fn OpenReview(mix: Render, root: PathBuf) -> Element {
    let mut agreed = use_signal(|| false);
    let setup = use_hook(|| {
        let home = Home::configured().ok()?;
        let song = home.song_id(&root).ok()?;
        Some((home.space, home.location.is_empty(), song))
    });
    let Some((space, needs_permission, id)) = setup else {
        return rsx! {p{"Check the Drive review agent in Devices & Sharing and sign in with the same account as Session."}};
    };
    if needs_permission && !agreed() {
        return rsx! {
            p{"Use the Drive review folder? Members of {space} can access these mixes, including lossless files. The folder stays on this computer."}
            button{onclick:move |_|agreed.set(true),"Use review folder"}
        };
    }
    rsx! {Publisher{mix:Render{id,..mix},root,space}}
}

struct Update {
    data: Manifest,
    key: String,
    others: Vec<(String, String)>,
    link: Option<String>,
    published: bool,
    posted: bool,
    ended: bool,
}

const UNCERTAIN: &str = "The link may still be open. Check Drive and try End link again.";

type Response = (Result<Update, &'static str>, bool);
type PendingEnds = std::collections::BTreeSet<Option<String>>;

// Ending one link must never swallow another link's one-time address.
fn report(response: super::drive::Result<Update>, pending: &mut PendingEnds) -> Response {
    if let Ok(update) = &response {
        pending.retain(|target| match target {
            Some(id) => update.others.iter().any(|(key, _)| key == id),
            None => !update.key.is_empty(),
        });
    }
    (response.map_err(|e| super::agent::problem(&e.to_string())), !pending.is_empty())
}

fn worker(space: String, mix: Render, commands: mpsc::Receiver<Action>, results: mpsc::Sender<Response>) {
    let Ok(mut home) = Home::configured() else { return };
    if home.space != space {
        return;
    }
    if home.location.is_empty()
        && let Err(e) = home.prepare(Some(&space))
    {
        let _ = results.send((Err(super::agent::problem(&e.to_string())), false));
        return;
    }
    let mut command = None;
    let mut pending = PendingEnds::new();
    let mut link = None;
    loop {
        let response = (|| -> super::drive::Result<Update> {
            let mut published = false;
            let mut posted = false;
            let mut ended = false;
            match command.take() {
                Some(Action::Publish { label, note, title }) => {
                    home.online()?;
                    home.publish(Render {
                        title: title.unwrap_or_default(),
                        label,
                        note,
                        ..mix.clone()
                    })?;
                    published = true;
                }
                Some(Action::Share { rights, password }) => link = Some(home.share(rights, password)?),
                Some(Action::EndOther(key)) => {
                    pending.insert(Some(key.clone()));
                    home.end_other(&key)?;
                    pending.remove(&Some(key));
                }
                Some(Action::End) => {
                    pending.insert(None);
                    home.end()?;
                    pending.remove(&None);
                    ended = true;
                    link = None;
                }
                Some(Action::Resolve(id, done)) => home.resolve(&id, done)?,
                Some(Action::Post(post)) => {
                    home.reply(post)?;
                    posted = true;
                }
                _ => {}
            }
            let others = home.other_links()?;
            let (key, data) = home.read()?;
            Ok(Update {
                key,
                others,
                data,
                link: link.take(),
                published,
                posted,
                ended,
            })
        })();
        if results.send(report(response, &mut pending)).is_err() {
            return;
        }
        match commands.recv_timeout(Duration::from_secs(2)) {
            Ok(cmd) => command = Some(cmd),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(_) => return,
        }
    }
}

#[component]
fn Publisher(mix: Render, root: PathBuf, space: String) -> Element {
    let screen: Screen = use_context();
    let writer = use_writer(&screen);
    let mut album = use_signal(|| Album::member(Manifest::default(), "", false, unix_ms(), String::new(), String::new()));
    let mut link = use_signal(String::new);
    let mut clipboard = use_hook(|| CopyValue::new(None::<arboard::Clipboard>));
    let mut error = use_signal(String::new);
    let mut uncertain = use_signal(|| false);
    let mut label = use_signal(String::new);
    let mut title = use_signal(String::new);
    let mut busy = use_signal(|| true);
    let mut others = use_signal(Vec::<(String, String)>::new);
    let (commands, mut results) = use_hook(|| {
        let (send, receive) = mpsc::channel();
        let (updates, results) = mpsc::channel();
        let mix = mix.clone();
        std::thread::spawn(move || worker(space, mix, receive, updates));
        (send, CopyValue::new(results))
    });
    let mark = use_hook(|| {
        format!(
            "data:image/svg+xml;base64,{}",
            STANDARD.encode(include_bytes!("../../../../taste/fasttrackstudio/marks/session.svg"))
        )
    });
    let song = mix.id.clone();
    use_future(move || {
        let screen = screen.clone();
        let root = root.clone();
        let song = song.clone();
        let mark = mark.clone();
        async move {
            loop {
                futures_timer::Delay::new(Duration::from_millis(100)).await;
                let result = results.write().try_recv();
                if matches!(result, Err(mpsc::TryRecvError::Empty)) {
                    continue;
                }
                busy.set(false);
                let Ok((response, warning)) = result else {
                    if error.peek().is_empty() {
                        error.set("Check Drive and reopen this panel.".into());
                    }
                    break;
                };
                uncertain.set(warning);
                let update = match response {
                    Ok(update) => update,
                    Err(message) => {
                        error.set(if warning { String::new() } else { message.into() });
                        continue;
                    }
                };
                if folder(&screen).as_ref() != Some(&root) {
                    return;
                }
                others.set(update.others);
                if let Some(url) = update.link {
                    let mut board = clipboard.write();
                    if board.is_none() {
                        *board = arboard::Clipboard::new().ok();
                    }
                    if board.as_mut().is_some_and(|c| c.set_text(url.clone()).is_ok()) {
                        error.set("Link copied".into());
                    } else {
                        link.set(url);
                        error.set("Select the link to copy it".into());
                    }
                }
                if update.ended {
                    link.set(String::new());
                }
                if !update.data.songs.iter().any(|s| s.id == song) {
                    continue;
                }
                let mut next = Album::member(
                    update.data,
                    &song,
                    !update.key.is_empty(),
                    unix_ms(),
                    mark.clone(),
                    writer.peek().name.clone(),
                );
                let old = album.peek();
                if !update.posted {
                    next.draft = old.draft.clone();
                }
                if !old.data.songs.is_empty() && !update.published && old.data.songs == next.data.songs {
                    next.page = old.page;
                    next.player = old.player.clone();
                }
                drop(old);
                album.set(next);
            }
        }
    });
    let current = mix.id.clone();
    let send = move |action: Action| {
        error.set(String::new());
        if let Action::Play(mut p) = action {
            if p.playing {
                error.set("Open the review link to listen.".into());
            }
            p.playing = false;
            album.write().player = p;
            return;
        }
        if matches!(action, Action::Publish { .. })
            && album
                .peek()
                .data
                .songs
                .get(album.peek().player.song)
                .is_some_and(|s| s.id != current)
        {
            error.set("Choose this song’s render to publish it.".into());
            return;
        }
        if !busy() && commands.send(action).is_ok() {
            busy.set(true);
        }
    };
    let send = use_callback(send);
    rsx! {

        if !album.read().data.songs.is_empty(){
            AlbumReview{screen:album,send}
        }else{
            h2{"Publish a mix"}label{"Song title" input{value:"{title}",maxlength:"120",oninput:move |e|title.set(e.value())}}
            label{"Version name" input{value:"{label}",maxlength:"80",oninput:move |e|label.set(e.value())}}
            button{disabled:busy()||title().trim().is_empty()||label().trim().is_empty(),onclick:move |_|send.call(Action::Publish{title:Some(title()),label:label(),note:String::new()}),"Export & publish"}
        }
        if album.read().page==review_view::album::Page::Share || album.read().data.songs.is_empty(){
            for (id,title) in others(){
                div{key:"{id}","{title}" button{disabled:busy(),onclick:move |_|send.call(Action::EndOther(id.clone())),"End link"}}
            }
        }
        if uncertain(){p{role:"alert","{UNCERTAIN}"}}
        if !error.read().is_empty(){p{role:"alert","{error}"}}
        if busy(){p{role:"status","Working…"}}
        if !link.read().is_empty(){label{"Review link" input{readonly:true,value:"{link}"}}}
    }
}

#[test]
fn failed_end_does_not_hide_another_link() {
    let mut pending = PendingEnds::from([Some("previous".into())]);
    assert!(report(Err("offline".into()), &mut pending).1);
    let mut update = Update {
        key: "new".into(),
        data: Manifest::default(),
        others: vec![("previous".into(), String::new())],
        link: Some("one-time link".into()),
        published: false,
        posted: false,
        ended: false,
    };
    let (result, warning) = report(Ok(update), &mut pending);
    update = result.unwrap();
    assert_eq!(update.link.take().as_deref(), Some("one-time link"));
    assert!(warning);
    update.others.clear();
    assert!(!report(Ok(update), &mut pending).1);
}
