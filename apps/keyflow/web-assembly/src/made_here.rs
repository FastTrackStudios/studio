//! What was made on this device with nobody signed in, moved to the account
//! of who signs in: only when that person says so ([`keyflow_pages::made_here`]
//! asks), for on a shared computer it may be someone else's. Nothing is
//! deleted: a chart goes from here once its song is in the account, and one
//! that can't go says why and stays.

use std::rc::Rc;

use dioxus::prelude::*;
use drive_access::device::Device;
use drive_access::{DocPath, DriveAccess, OrgId};
use keyflow_drive::{Account, Waiting, session_path};
use keyflow_pages::made_here::MadeHere;
use keyflow_pages::naming::filed;
use keyflow_pages::state::{Entry, Keyflow};
use keyflow_pages::supply::MarksKept;
use project::ProjectState;

use crate::here::{Here, joined};
use crate::sets::Reads;

/// Where it's kept that `who` was asked what is to become of it.
pub(crate) fn asked_key(org: &OrgId, who: &str) -> String {
    format!("asked/{}/{who}", org.0)
}

/// What the person calls their account.
pub(crate) fn called(org: &OrgId, who: &str) -> String {
    if who.is_empty() { org.0.clone() } else { who.to_owned() }
}

/// `made`, as the window has it now; none: there is nothing.
pub(crate) fn show(keyflow: Keyflow, made: Option<MadeHere>) {
    let mut supply = keyflow.supply;
    if supply.peek().as_ref().is_some_and(|supply| supply.made_here != made)
        && let Some(supply) = &mut *supply.write()
    {
        supply.made_here = made;
    }
}

/// The question's answer kept on `device`, so it's asked once.
pub(crate) fn seen<S: Device + Clone + 'static>(device: &S, key: &str) -> Rc<dyn Fn()> {
    let (device, key) = (device.clone(), key.to_owned());
    Rc::new(move || {
        let (device, key) = (device.clone(), key.clone());
        dioxus::core::spawn_forever(async move {
            device.put(&key, b"1".to_vec()).await;
        });
    })
}

/// Why each of what stays does, or nothing.
pub(crate) fn told(moved: &str, account: &str, stays: &[String]) -> String {
    let moved = if moved.is_empty() {
        String::new()
    } else {
        format!("Moved to {account}: {moved}.")
    };
    std::iter::once(moved.as_str())
        .chain(stays.iter().map(String::as_str))
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Whether a song holds all of `chart`: why not, if it doesn't.
fn held(chart: &Entry) -> Result<(), String> {
    if chart.text.trim().is_empty() {
        return Err("there is nothing in it".to_owned());
    }
    let song = keyflow_drive::new_song("Chart", |_| chart.text.clone(), |_| false).map_err(|why| why.to_string())?;
    let lost = keyflow_drive::what_changed(&chart.text, &song.held.state, "Chart").lost;
    match lost.is_empty() {
        true => Ok(()),
        false => Err(format!("a song wouldn't hold all of it: {}", lost.join("; "))),
    }
}

/// `entry` as a song of `account` by a name nothing of it has: what it's
/// called, where it goes and what it holds. Nothing is written.
pub(crate) fn song_of<D: DriveAccess>(
    account: &Account<D>,
    entry: &Entry,
    taken: impl Fn(&DocPath) -> bool,
) -> Result<(String, DocPath, ProjectState), String> {
    let name = filed(&entry.title);
    let Some(song) = &entry.song else {
        let created = account
            .create(&name, |_| entry.text.clone(), taken)
            .map_err(|why| why.to_string())?;
        return Ok((created.title, created.held.path, created.held.state));
    };
    let numbered = (1..).map(|n| if n == 1 { name.clone() } else { format!("{name} {n}") });
    let (title, path) = numbered
        .map(|title| (session_path(&title), title))
        .find_map(|(path, title)| match path {
            None => Some(Err("it needs a name first".to_owned())),
            Some(path) => (!taken(&path)).then_some(Ok((title, path))),
        })
        .expect("a name not taken is found")?;
    // Held as never on Drive: written only where nothing is.
    let waiting = Waiting {
        path: path.clone(),
        title: title.clone(),
        base: None,
        was: session_text::to_text(&ProjectState::default()),
        now: session_text::to_text(song),
    };
    let state = account.resume(&waiting).map_err(|why| why.to_string())?;
    Ok((title, path, state))
}

/// What a browser has that was made with nobody signed in, and the account
/// of who is now.
pub struct FromHere<D, S, M> {
    pub account: Account<D>,
    pub org: OrgId,
    pub who: String,
    /// The account's setlists, which this device's go beside.
    pub sets: Reads,
    pub here: Here<S>,
    /// Where the setlists made here are, and that it was asked.
    pub device: S,
    /// Where the marks made here are, and how the person's own are kept.
    pub marks_here: M,
    pub marks: MarksKept,
}

impl<D, S, M> FromHere<D, S, M>
where
    D: DriveAccess + Clone + 'static,
    S: Device + Clone + 'static,
    M: Device + Clone + 'static,
{
    /// What there is, offered in `keyflow`'s window: asked, the first time.
    pub async fn offer(self: Rc<Self>, keyflow: Keyflow) {
        let key = asked_key(&self.org, &self.who);
        let asks = self.device.get(&key).await.is_none();
        let made = self.counted(keyflow, asks).await;
        show(keyflow, Some(made).filter(|made| made.sets + made.charts > 0));
    }

    async fn counted(self: &Rc<Self>, keyflow: Keyflow, asks: bool) -> MadeHere {
        let this = self.clone();
        MadeHere {
            account: called(&self.org, &self.who),
            sets: crate::sets::made_here(&self.device).await.sets,
            charts: self.here.all().await.len(),
            asks,
            moving: false,
            said: None,
            seen: seen(&self.device, &asked_key(&self.org, &self.who)),
            moves: Rc::new(move || {
                dioxus::core::spawn_forever(this.clone().moved(keyflow));
            }),
        }
    }

    /// All of it moved, the person having said so; what couldn't be is said.
    pub async fn moved(self: Rc<Self>, keyflow: Keyflow) {
        let before = self.counted(keyflow, false).await;
        show(
            keyflow,
            Some(MadeHere {
                moving: true,
                ..before.clone()
            }),
        );
        let stays = match self.sets_moved(keyflow, before.sets > 0).await {
            Ok(at) => self.charts_moved(keyflow, &at).await,
            // A set still here plays charts that are here.
            Err(why) => vec![format!("Nothing was moved: {why}.")],
        };
        let after = self.counted(keyflow, false).await;
        let moved = MadeHere {
            sets: before.sets.saturating_sub(after.sets),
            charts: before.charts.saturating_sub(after.charts),
            ..before
        };
        let said = told(&moved.counted(), &after.account, &stays);
        show(keyflow, Some(MadeHere { said: Some(said), ..after }));
    }

    /// The setlists: where the song of each chart in them is now.
    async fn sets_moved(&self, keyflow: Keyflow, some: bool) -> Result<Vec<(String, DocPath)>, String> {
        if !some {
            return Ok(Vec::new());
        }
        // What's typed is the charts' first.
        drop(keyflow.open_charts());
        let charts = joined(crate::made_up(), self.here.all().await);
        let went = self.sets.take(charts).await?;
        for (_, path) in &went {
            list(keyflow, path);
        }
        Ok(went)
    }

    /// The charts, those of the setlists at `songs`; why each that stays does.
    async fn charts_moved(&self, keyflow: Keyflow, songs: &[(String, DocPath)]) -> Vec<String> {
        // A set open in another tab stays that tab's, with what it plays.
        let played = crate::sets::made_here(&self.device).await.plays;
        drop(keyflow.open_charts());
        let mut stays = Vec::new();
        for chart in self.here.all().await {
            let at = songs.iter().find(|(key, _)| *key == chart.from).map(|(_, path)| path);
            let went = if played.contains(&chart.from) {
                Err("a setlist open in another tab plays it".to_owned())
            } else {
                self.chart_moved(keyflow, &chart, at).await
            };
            if let Err(why) = went {
                stays.push(format!("“{}” is still on this device: {why}.", chart.title));
            }
        }
        stays
    }

    /// `chart` a song of the account, `at` one it is already, or one of its own.
    async fn chart_moved(&self, keyflow: Keyflow, chart: &Entry, at: Option<&DocPath>) -> Result<(), String> {
        let unread = || match keyflow.typed_unread(&chart.from) {
            Some(_) => Err("something typed in it doesn't read yet. Open it, mend that, and move it then".to_owned()),
            None => Ok(()),
        };
        unread()?;
        held(chart)?;
        keyflow.close_at(&chart.from);
        unread()?;
        let path = match at {
            Some(path) => path.clone(),
            None => {
                let taken = |path: &DocPath| keyflow.library.peek().iter().any(|entry| entry.from == path.as_str());
                let (_, path, state) = song_of(&self.account, chart, taken)?;
                let saved = self.account.write(&path, state, &mut |_, _| None).await;
                match saved.map_err(|why| why.to_string())? {
                    keyflow_drive::Saved::Copied { path, .. } => path,
                    _ => path,
                }
            }
        };
        list(keyflow, &path);
        // Their own marks go along; those that can't stay with it.
        if let Some(marks) = crate::marks::here(&self.marks_here, "", &chart.from).await {
            let kept = (self.marks.0)(path.as_str(), marks).await;
            kept.map_err(|why| format!("it is in your account too, but your marks on it couldn't go along: {why}"))?;
        }
        if keyflow.is_open(&chart.from) || !self.here.forget(chart).await {
            return Err("it was changed while it was sent, and is in your account as it was before that".to_owned());
        }
        crate::marks::forget(&self.marks_here, "", &chart.from).await;
        let mut library = keyflow.library;
        library.write().retain(|entry| entry.from != chart.from);
        Ok(())
    }
}

/// The account's song at `path` on Home, if it isn't there yet.
fn list(keyflow: Keyflow, path: &DocPath) {
    let mut library = keyflow.library;
    if library.peek().iter().any(|entry| entry.from == path.as_str()) {
        return;
    }
    library.write().push(Entry {
        title: keyflow_drive::title_of(path),
        from: path.as_str().to_owned(),
        text: String::new(),
        song: None,
        snippet: false,
        unread: true,
    });
}
