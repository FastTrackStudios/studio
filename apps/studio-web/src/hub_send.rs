//! Send: a set sent to its musicians as Drive share links (docs/web.md,
//! "Drive"). The set's project is the Drive project naming its document
//! (`studio:setlist:<id>`), made the first time; its parts are the set's
//! file and its songs' folders, set again before each
//! link so a song added since is in it. Each link is for one person (their
//! part) or the whole band, view only, downloads on.

use dioxus::prelude::*;
use drive_access::{DocPath, DriveAccess as _, DriveError, Level, ShareRequest};
use people::PersonKey;
use setlist::Setlist;
use setlist_send::model::{self, Sent};
use setlist_send::view::{Ask, SendPage};

use crate::library::{self, Library};

/// The kind a set's project is (schema.org, as Drive's projects say it).
const KIND: &str = "MusicEvent";

/// The Drive paths a link of `setlist` opens.
fn parts(library: &Library, setlist: &Setlist) -> Vec<DocPath> {
    let loaded = library.store.load();
    let file = loaded.setlist_files.get(&setlist.id).and_then(|file| library::doc_path(&file.path));
    let songs = model_songs(setlist)
        .filter_map(|song| loaded.song_files.get(&song)?.parent().and_then(library::doc_path))
        .map(|path| path.as_str().to_owned());
    let Some(file) = file else { return Vec::new() };
    model::share_parts(file.as_str(), songs)
        .iter()
        .filter_map(|path| DocPath::new(path))
        .collect()
}

fn model_songs(setlist: &Setlist) -> impl Iterator<Item = song::SongId> + '_ {
    setlist.songs().filter_map(|entry| entry.song().cloned())
}

/// The set's project on Drive, if one was made.
async fn project_of(library: &Library, setlist: &Setlist) -> Result<Option<String>, DriveError> {
    let doc = model::setlist_doc(&setlist.id);
    let projects = library.drive.projects(&library.org).await?;
    Ok(projects
        .into_iter()
        .find(|project| project.docs.contains(&doc))
        .map(|project| project.id))
}

/// Its links so far, as the page lists them.
async fn sent_of(library: &Library, project: &str, origin: &str) -> Result<Vec<Sent>, DriveError> {
    let mut shares = library.drive.shares(&library.org, project).await?;
    shares.sort_by_key(|share| share.created);
    Ok(shares
        .into_iter()
        .map(|share| Sent {
            person: share.person.filter(|p| !p.is_empty()).map(|p| PersonKey::new(&p)),
            url: model::link_url(origin, &library.org.0, &share.link.token),
        })
        .collect())
}

/// A link for `person` (None: the band's): the project made or its parts
/// set again, then the link.
async fn make(library: &Library, setlist: &Setlist, person: Option<&PersonKey>, origin: &str) -> Result<Sent, DriveError> {
    let parts = parts(library, setlist);
    if parts.is_empty() {
        return Err(DriveError::NotFound {
            path: format!("{}'s file", setlist.name),
        });
    }
    let project = match project_of(library, setlist).await? {
        Some(project) => {
            library.drive.set_parts(&library.org, &project, &parts).await?;
            project
        }
        None => {
            let made = library.drive.create_project(&library.org, &setlist.name, KIND, &parts).await?;
            library
                .drive
                .link_doc(&library.org, &made.id, &model::setlist_doc(&setlist.id), true)
                .await?;
            made.id
        }
    };
    let request = ShareRequest {
        project,
        level: Level::View,
        person: person.map(|p| p.0.clone()),
        kinds: Vec::new(),
        download: true,
        expires: None,
        by: "FastTrackStudio".to_owned(),
    };
    let link = library.drive.create_share(&library.org, &request).await?;
    Ok(Sent {
        person: person.cloned(),
        url: model::link_url(origin, &library.org.0, &link.token),
    })
}

/// This page's origin (`https://app.fasttrackstudio.app`).
fn origin() -> String {
    #[cfg(target_arch = "wasm32")]
    {
        web_sys::window()
            .and_then(|window| window.location().origin().ok())
            .unwrap_or_default()
    }
    #[cfg(not(target_arch = "wasm32"))]
    String::from("https://app.fasttrackstudio.app")
}

/// `text` on the clipboard.
fn copy(text: &str) {
    #[cfg(target_arch = "wasm32")]
    if let Some(window) = web_sys::window() {
        // Ignored: a browser that refuses (no permission) leaves the link on screen to copy by hand.
        let _ = window.navigator().clipboard().write_text(text);
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = text;
}

#[component]
/// `shares`: links can be made here (a member signed in; not the demo's
/// sandbox, where Drive refuses them). `on_preview`: see the page a
/// person's link opens (None: everyone's).
pub fn Send(
    setlist: Setlist,
    setlists: setlist::Setlists,
    library: Library,
    writes: bool,
    shares: bool,
    on_preview: EventHandler<Option<PersonKey>>,
) -> Element {
    let recipients = model::recipients(&setlist, &setlists);
    let mut sent = use_signal(Vec::<Sent>::new);
    let mut making = use_signal(|| None::<Option<PersonKey>>);
    let mut copied = use_signal(|| None::<String>);
    let mut said = use_signal(|| None::<String>);
    // The links made before, read once the page shows.
    let _read = use_resource({
        let (library, setlist) = (library.clone(), setlist.clone());
        move || {
            let (library, setlist) = (library.clone(), setlist.clone());
            async move {
                if !shares {
                    return;
                }
                let listed = match project_of(&library, &setlist).await {
                    Ok(Some(project)) => {
                        // What the links open, as it is now: those made before the
                        // set's people were taken out of it open them no more.
                        let parts = parts(&library, &setlist);
                        if !parts.is_empty()
                            && let Err(why) = library.drive.set_parts(&library.org, &project, &parts).await
                        {
                            said.set(Some(format!("What the links open couldn't be brought up to date: {why}")));
                        }
                        sent_of(&library, &project, &origin()).await
                    }
                    Ok(None) => Ok(Vec::new()),
                    Err(why) => Err(why),
                };
                match listed {
                    Ok(listed) => sent.set(listed),
                    Err(why) => said.set(Some(format!("The links made before couldn't be read: {why}"))),
                }
            }
        }
    });
    let on_ask = {
        let setlist = setlist.clone();
        move |ask: Ask| match ask {
            Ask::Preview(person) => on_preview.call(person),
            Ask::Copy(text) => {
                copy(&text);
                copied.set(Some(text));
            }
            Ask::Make(person) => {
                if making.peek().is_some() {
                    return;
                }
                making.set(Some(person.clone()));
                said.set(None);
                let (library, setlist) = (library.clone(), setlist.clone());
                spawn(async move {
                    match make(&library, &setlist, person.as_ref(), &origin()).await {
                        Ok(link) => sent.write().push(link),
                        Err(why) => said.set(Some(format!("The link wasn't made: {why}"))),
                    }
                    making.set(None);
                });
            }
        }
    };
    rsx! {
        if let Some(why) = said() {
            p { class: "fts-said fts-page", role: "alert", "{why}" }
        }
        if !writes {
            p { class: "fts-note fts-page", "Sign in to send this set." }
        } else if !shares {
            p { class: "fts-note fts-page", "In the demo no links are made: a signed-in member of the organization makes them. See theirs shows what each musician gets." }
        }
        SendPage { setlist, recipients, sent: sent(), making: making(), copied: copied(), writes: shares, on_ask }
    }
}
