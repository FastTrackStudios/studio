//! The account's charts in Keyflow's window: its songs as the entries Home
//! lists (read when opened), where a new chart goes (a song), and how the
//! open chart is kept (soon after the last change, said in the status line).
//! The rules are `keyflow-drive`'s; this is what hands them to the window.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use dioxus::prelude::*;
use drive_access::{DocPath, DriveAccess, DriveError};
use keyflow_drive::{Account, Debounce, Listed, Saved};
use keyflow_pages::chart::OpenChart;
use keyflow_pages::state::{Entry, Keyflow, new_chart_text};
use keyflow_pages::supply::{Banner, Placer, Reader, Saving, Supply};
use project::Project as _;

/// How long after the last change the song is written.
pub const SAVE_AFTER_MS: u32 = 800;

/// `songs` as Home lists them: by name, not read.
#[must_use]
pub fn entries(songs: &[Listed]) -> Vec<Entry> {
    songs
        .iter()
        .map(|song| Entry {
            title: song.title.clone(),
            from: song.path.as_str().to_owned(),
            text: String::new(),
            song: None,
            snippet: false,
            unread: true,
        })
        .collect()
}

/// A song as an entry once read (or made).
fn entry_of(title: &str, from: &DocPath, song: project::ProjectState) -> Entry {
    let text = session_chart::open(&song)
        .map(|document| session_chart::text_of(&song, &document))
        .unwrap_or_default();
    Entry {
        title: title.to_owned(),
        from: from.as_str().to_owned(),
        text,
        song: Some(Box::new(song)),
        snippet: false,
        unread: false,
    }
}

/// What the window is given of the account: how a listed song is read, where a
/// new chart goes, and what Home says above the library.
pub fn supply<D: DriveAccess + Clone + 'static>(account: &Account<D>, banner: Banner) -> Supply {
    let reading = account.clone();
    let read = Reader(Rc::new(move |entry: &Entry| {
        let (account, entry) = (reading.clone(), entry.clone());
        Box::pin(async move {
            let path = DocPath::new(&entry.from).ok_or_else(|| format!("{} is no place on Drive", entry.from))?;
            let song = account.open(&path).await.map_err(|why| why.to_string())?;
            Ok(entry_of(&entry.title, &path, song))
        })
    }));
    let making = account.clone();
    let place = Placer(Rc::new(move |library: &[Entry]| {
        let taken = |path: &DocPath| library.iter().any(|entry| entry.from == path.as_str());
        let created = making.create("Untitled", new_chart_text, taken).map_err(|why| why.to_string())?;
        Ok(entry_of(&created.title, &created.held.path, created.held.state))
    }));
    Supply {
        read: Some(read),
        place: Some(place),
        banner: Some(banner),
    }
}

/// The open chart kept on Drive as it changes.
pub struct Keeper<D> {
    account: Account<D>,
    keyflow: Keyflow,
    debounce: Debounce<OpenChart>,
    /// Songs Drive refused a write to: not tried again (they are not this person's to change).
    refused: RefCell<BTreeSet<String>>,
    /// A song kept as a copy: where its later changes go.
    renamed: RefCell<BTreeMap<String, String>>,
    /// What a merge or a copy said, until a plain write follows: what the merge did to the window
    /// is itself a change, written as nothing, and must not wipe the notice.
    said: RefCell<Option<Saving>>,
}

impl<D: DriveAccess + Clone + 'static> Keeper<D> {
    #[must_use]
    pub fn new(account: Account<D>, keyflow: Keyflow) -> Rc<Keeper<D>> {
        Rc::new(Keeper {
            account,
            keyflow,
            debounce: Debounce::default(),
            refused: RefCell::default(),
            renamed: RefCell::default(),
            said: RefCell::default(),
        })
    }

    /// The chart changed: written when no more changes follow for a moment.
    pub fn changed(self: &Rc<Self>, chart: OpenChart) {
        let mut saving = self.keyflow.saving;
        // A merge or a copy stays said until a plain write follows.
        if self.said.borrow().is_none() {
            saving.set(Saving::Saving);
        }
        let ticket = self.debounce.changed(chart);
        let this = self.clone();
        dioxus::core::spawn_forever(async move {
            web_page::sleep(SAVE_AFTER_MS).await;
            if this.debounce.due(ticket) {
                this.flush().await;
            }
        });
    }

    /// What's waiting written, one write at a time, then what changed meanwhile.
    pub async fn flush(&self) {
        let mut next = self.debounce.begin();
        while let Some(chart) = next {
            let outcome = self.write(chart).await;
            let mut saving = self.keyflow.saving;
            let said = match outcome {
                // Nothing to write (what a merge made the window read again): what was said stands.
                None => Some(self.said.borrow().clone().unwrap_or(Saving::Saved)),
                Some(said) => {
                    *self.said.borrow_mut() = matches!(said, Saving::Merged | Saving::KeptAs(_)).then(|| said.clone());
                    Some(said)
                }
            };
            match said {
                // Changed again while it was written: Saving until that is too.
                Some(Saving::Saved | Saving::Merged | Saving::KeptAs(_)) if !self.debounce.settled() => {}
                Some(said) => saving.set(said),
                None => {}
            }
            next = self.debounce.done();
        }
    }

    /// `chart` written; what the status line says of it.
    async fn write(&self, mut chart: OpenChart) -> Option<Saving> {
        if let Some(copy) = self.renamed.borrow().get(&chart.from) {
            chart.from.clone_from(copy);
        }
        let Some(song) = chart.song.clone() else {
            return Some(Saving::Failed("this chart is not a song".to_owned()));
        };
        let Some(path) = DocPath::new(&chart.from) else {
            return Some(Saving::Failed(format!("{} is no place on Drive", chart.from)));
        };
        if self.refused.borrow().contains(path.as_str()) {
            return Some(read_only());
        }
        let live = self.keyflow.live.peek().clone();
        // A change made elsewhere is done to the page's copy, which is then what's written.
        let mut merged = |actions: Vec<project::ProjectAction>| {
            let live = live.as_ref()?;
            live.project.execute_all(actions).ok()?;
            Some(live.project.latest().project)
        };
        let said = match self.account.write(&path, *song, &mut merged).await {
            Ok(Saved::Unchanged) => return None,
            Ok(Saved::Written) => Saving::Saved,
            Ok(Saved::Merged { .. }) => Saving::Merged,
            Ok(Saved::Copied { path: copy, title }) => {
                self.renamed.borrow_mut().insert(chart.from.clone(), copy.as_str().to_owned());
                let mut shown = self.keyflow.chart;
                shown.write().from = copy.as_str().to_owned();
                let mut library = self.keyflow.library;
                library.write().push(Entry {
                    title: title.clone(),
                    from: copy.as_str().to_owned(),
                    text: String::new(),
                    song: None,
                    snippet: false,
                    unread: true,
                });
                Saving::KeptAs(title)
            }
            Err(DriveError::Denied) => {
                self.refused.borrow_mut().insert(path.as_str().to_owned());
                read_only()
            }
            Err(DriveError::Unreachable { why }) => {
                Saving::Failed(format!("Drive can't be reached ({why}); it is tried again at your next change"))
            }
            Err(other) => Saving::Failed(other.to_string()),
        };
        Some(said)
    }
}

/// What's said of a song Drive won't take a write to.
fn read_only() -> Saving {
    Saving::Failed("this song is read-only for you, so your changes stay in this page".to_owned())
}
