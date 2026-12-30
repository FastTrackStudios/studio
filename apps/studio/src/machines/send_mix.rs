//! One request over the already authenticated desk line. Progress is polled
//! only by its caller, never broadcast with transport or project updates.
use super::{Visit, machines};
use dioxus::prelude::*;
use home_machine::desk::ReviewReport as Report;
use std::{
    sync::{Arc, PoisonError},
    time::Duration,
};

fn owned(key: &str) -> bool {
    let Some(m) = machines() else { return false };
    let status = m.remote.status();
    owner_peer(
        status.account.as_ref().is_some_and(|a| a.signed_in && !a.lapsed),
        &status.known,
        key,
    )
}
fn owner_peer(current_account: bool, known: &[home_machine::machines::Machine], key: &str) -> bool {
    current_account && known.iter().any(|d| d.key == key && d.by_account.is_some())
}

fn current() -> Option<(Arc<Visit>, u64)> {
    let visit = machines()?.visit()?;
    if !visit.arrives.is_inside() || !owned(&visit.key) {
        return None;
    }
    let project = visit.arrives.open().project?.0;
    Some((visit, project))
}

#[component]
pub(crate) fn SendMix() -> Element {
    let shown = super::use_shown();
    let _ = shown.read();
    let mut open = use_signal(|| false);
    let mut title = use_signal(String::new);
    let mut request = use_signal(|| None::<(String, u64)>);
    let mut progress = use_signal(|| None::<Report>);
    use_future(move || async move {
        let mut missed = 0;
        loop {
            futures_timer::Delay::new(Duration::from_millis(750)).await;
            let Some((key, project)) = request.peek().clone() else { continue };
            let Some((visit, _)) = current().filter(|(v, p)| v.key == key && *p == project) else {
                progress.set(None);
                request.set(None);
                open.set(false);
                continue;
            };
            if let Some((_, answer)) = visit
                .arrives
                .review
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take()
                .filter(|(p, _)| *p == project)
            {
                missed = 0;
                progress.set(Some(answer));
            }
            if matches!(progress.peek().as_ref(), Some(Report::Working(_))) {
                missed += 1;
                if missed > 15 {
                    missed = 0;
                    progress.set(Some(Report::Problem(
                        "No answer. Check the connection and Session version on the computer.".into(),
                    )));
                } else {
                    visit.journey.review(project, None, None);
                }
            }
        }
    });
    let Some((visit, project)) = current() else { return rsx! {} };
    let mut ask = move |title: Option<String>| {
        *visit.arrives.review.lock().unwrap_or_else(PoisonError::into_inner) = None;
        if visit.journey.review(
            project,
            title,
            match progress() {
                Some(Report::Folder(space)) => Some(space),
                _ => None,
            },
        ) {
            request.set(Some((visit.key.clone(), project)));
            progress.set(Some(Report::Working("Asking the computer…".into())));
        } else {
            progress.set(Some(Report::Problem("Reconnect and try again.".into())));
        }
    };
    rsx! {
        button{style:"background:transparent;color:#85c8ff;border:0;min-height:44px",onclick:move |_|open.toggle(),"Send a mix"}
        if open(){
            div{style:"position:fixed;inset:0;z-index:120;background:#09090b;color:white;padding:32px 20px;white-space:normal;overflow:auto;",
                button{style:"float:right;min-height:44px",onclick:move |_|open.set(false),"Close"}
                h2{"Send a mix"}
                match progress(){
                    Some(Report::Ready(url))=>rsx!{p{"Press and hold to copy your review link."} textarea{style:"width:100%;height:140px;user-select:text;font-size:16px",readonly:true,value:"{url}"}},
                    Some(Report::Working(text))=>rsx!{p{role:"status","{text}"}},
                    Some(Report::Folder(space))=>rsx!{
                        p{"Register a new Session Reviews folder with Drive on the home computer? Members of {space} can access its mixes, including lossless files. The folder stays on that computer."}
                        button{style:"min-height:44px",onclick:move |_|ask(Some(title())),"Register folder and send"}
                    },
                    state=>rsx!{
                        if let Some(Report::Problem(text))=state{p{role:"alert","{text}"}}
                        label{"Song title" input{style:"width:100%;height:44px;font-size:16px",maxlength:"120",value:"{title}",oninput:move|e|title.set(e.value())}}
                        p{"The computer with the song will render it. Anyone with the link can listen and comment for 30 days. The link excludes lossless audio."}
                        button{style:"background:#85c8ff;color:black;border:0;min-height:44px;padding:0 20px;border-radius:24px",disabled:title().trim().is_empty(),onclick:{
                            let mut start=ask.clone();
                            move |_|start(Some(title()))
                        },"Render and send"}
                        button{style:"min-height:44px;margin:8px",onclick:move |_|ask(None),"Check last request"}
                    }
                }
            }
        }
    }
}

#[cfg(not(any(target_os = "ios", target_arch = "wasm32")))]
pub(super) fn request(
    engine: &Arc<studio_engine::Engine>,
    who: &str,
    project: u64,
    title: Option<String>,
    consent: Option<String>,
) -> Report {
    use crate::review::background::{Job, Slot};
    static ACTIVE: Slot = Slot::new(None);
    if !owned(who) {
        return Report::Problem("Only your own signed-in devices can send a mix.".into());
    }
    let mut active = ACTIVE.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(job) = active.as_ref() {
        if job.caller == who && job.project == project && (title.is_none() || job.running()) {
            return job.report();
        }
        if job.running() {
            return Report::Problem("Another mix is being prepared.".into());
        }
    }
    let Some(title) = title else {
        return Report::Problem("Request the mix again.".into());
    };
    let home = match crate::review::drive::Home::configured() {
        Ok(h) => h,
        Err(e) => {
            return Report::Problem(
                if e.to_string() == crate::review::agent::CONNECT {
                    crate::review::agent::CONNECT
                } else {
                    crate::review::agent::SIGN_IN
                }
                .into(),
            );
        }
    };
    if home.location.is_empty() && consent.as_deref() != Some(&home.space) {
        return Report::Folder(home.space);
    }
    let key = who.to_owned();
    let job = Job::start(engine.clone(), who.into(), project, title, consent, move || owned(&key));
    let answer = job.report();
    *active = Some(job);
    answer
}

#[test]
fn pairing_alone_never_allows_publishing() {
    use home_machine::machines::{Listed, Machines, Rights};
    let mut list = Machines::default();
    list.let_in("other", "Paired", Rights::OWN);
    assert!(!owner_peer(true, &list.known, "other"));
    list.hear_account(
        "home",
        "account",
        &[Listed {
            key: "mine".into(),
            name: "Phone".into(),
            kind: "ios".into(),
            since: 0,
        }],
        1,
    );
    assert!(owner_peer(true, &list.known, "mine"));
    assert!(!owner_peer(false, &list.known, "mine"));
    assert!(!owner_peer(true, &list.known, "other"));
    list.leave_account();
    assert!(!owner_peer(true, &list.known, "mine"));
}
