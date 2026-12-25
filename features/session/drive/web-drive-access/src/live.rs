//! Drive's `/sync` from the page: one `drive-client` connection, opened
//! the first time a folder is subscribed to or a file written, signed in
//! with the page's token. The org's tree document (`{org}/drive:files`)
//! is opened over it; each change to it (from any device) is told to the
//! subscribers of the folders it touched, and a write edits it
//! ([`crate::tree::put_file`]) and commits.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use drive_access::{Change, DocPath, DriveError, OnChange, OrgId, Subscription};
use futures_util::StreamExt as _;

use crate::tree;

/// How long a write waits for the tree to arrive from the node, and then
/// for the node to say it has the write, ms.
const SYNC_WAIT_MS: u32 = 15_000;

/// How long it's given where whether the node has it can't be told, ms.
const UNSAID_WAIT_MS: u32 = 2_000;

struct Subscriber {
    org: OrgId,
    folder: DocPath,
    /// The folder as last told: path → hash.
    last: BTreeMap<String, String>,
    /// `last` is the node's: until then the first listing is the start, not a change.
    primed: bool,
    told: OnChange,
}

#[derive(Default)]
struct Subscribers {
    each: BTreeMap<u64, Subscriber>,
    next: u64,
}

/// Someone listening to who else is in a document, and what they say of
/// themselves (presence: never stored, seen live).
struct Listener {
    doc: String,
    told: Box<dyn FnMut(crate::Met)>,
}

#[derive(Default)]
struct Listeners {
    each: BTreeMap<u64, Listener>,
    next: u64,
}

/// The connection and who's told what.
#[derive(Clone)]
pub struct Live {
    drive: drive_client::Drive,
    subscribers: Rc<RefCell<Subscribers>>,
    listeners: Rc<RefCell<Listeners>>,
}

/// What the node said of a change sent to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Saved,
    /// Nothing that can be told: whether it has it is to be asked.
    Unsaid,
}

impl std::fmt::Debug for Live {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Live")
    }
}

impl Live {
    /// Connected to `url`, signed in with `token`; its events told as they come.
    pub fn connect(url: String, token: Option<String>) -> Live {
        let (drive, mut events) = drive_client::Drive::connect_with(Some(url), token);
        let live = Live {
            drive,
            subscribers: Rc::default(),
            listeners: Rc::default(),
        };
        let telling = live.clone();
        crate::net::spawn(async move {
            while let Some(event) = events.next().await {
                match event {
                    drive_client::Event::Changed(doc) => telling.tell(&doc),
                    drive_client::Event::Presence { doc, peer, json, .. } => {
                        telling.hear(Some(&doc), &crate::Met::Heard(crate::Heard { peer, json }));
                    }
                    drive_client::Event::Status(drive_client::Status::Online) => telling.hear(None, &crate::Met::There),
                    drive_client::Event::Status(drive_client::Status::Offline) => telling.hear(None, &crate::Met::Cut),
                    _ => {}
                }
            }
        });
        live
    }

    /// Whoever listens to `doc` (none: to any document) told `met`.
    fn hear(&self, doc: Option<&str>, met: &crate::Met) {
        let numbers: Vec<u64> = self
            .listeners
            .borrow()
            .each
            .iter()
            .filter(|(_, each)| doc.is_none_or(|doc| each.doc == doc))
            .map(|(number, _)| *number)
            .collect();
        for number in numbers {
            // Taken out to call, put back after (unless dropped meanwhile).
            let Some(mut each) = self.listeners.borrow_mut().each.remove(&number) else {
                continue;
            };
            (each.told)(met.clone());
            self.listeners.borrow_mut().each.insert(number, each);
        }
    }

    /// Everyone else in the document `doc_id` as they say or leave, and our
    /// own connection to it, until dropped.
    pub fn listen(&self, doc_id: &str, mut told: Box<dyn FnMut(crate::Met)>) -> Subscription {
        let doc_id = doc_id.to_owned();
        self.drive.open(&doc_id);
        self.drive.hold(&doc_id);
        if self.drive.status() == drive_client::Status::Online {
            told(crate::Met::There);
        }
        let number = {
            let mut listeners = self.listeners.borrow_mut();
            listeners.next += 1;
            let number = listeners.next;
            let doc = doc_id.clone();
            listeners.each.insert(number, Listener { doc, told });
            number
        };
        let (listeners, drive) = (Rc::downgrade(&self.listeners), self.drive.clone());
        Subscription::new(move || {
            let others = listeners.upgrade().is_some_and(|listeners| {
                let mut listeners = listeners.borrow_mut();
                listeners.each.remove(&number);
                listeners.each.values().any(|each| each.doc == doc_id)
            });
            // It holds nothing to come back to: whoever is in it hears of our leaving now.
            if others {
                drive.let_go(&doc_id);
            } else {
                drive.close(&doc_id);
            }
        })
    }

    /// Whether it's connected now.
    pub fn is_there(&self) -> bool {
        self.drive.status() == drive_client::Status::Online
    }

    /// Our own connection, each time it's made or cut, until dropped.
    pub fn connection(&self, told: Box<dyn FnMut(crate::Met)>) -> Subscription {
        let mut listeners = self.listeners.borrow_mut();
        listeners.next += 1;
        let number = listeners.next;
        // In no document: only what's told to every listener.
        let doc = String::new();
        listeners.each.insert(number, Listener { doc, told });
        let listeners = Rc::downgrade(&self.listeners);
        Subscription::new(move || {
            if let Some(listeners) = listeners.upgrade() {
                listeners.borrow_mut().each.remove(&number);
            }
        })
    }

    /// Say `json` of yourself to everyone in the document `doc_id` (never stored).
    pub fn say(&self, doc_id: &str, json: String) {
        self.drive.open(doc_id);
        self.drive.set_presence(doc_id, json);
    }

    /// Nobody is signed in any more: `orgs`' documents are closed here.
    pub fn leave(&self, orgs: &[OrgId]) {
        self.subscribers.borrow_mut().each.clear();
        self.listeners.borrow_mut().each.clear();
        for org in orgs {
            self.drive.close(&tree::files_doc(&org.0));
            self.drive.close(&crate::space::space_doc(org));
        }
        self.drive.set_token(None);
    }

    /// A fresh token, from the next handshake on.
    pub fn set_token(&self, token: Option<String>) {
        self.drive.set_token(token);
    }

    /// Each subscriber of `doc`'s org told what changed in its folder.
    fn tell(&self, doc: &str) {
        let Some(org) = doc.strip_suffix("/drive:files") else { return };
        let tree_doc = self.drive.open(doc);
        // Told outside the borrow: a subscriber may read or write.
        let mut told: Vec<(u64, Vec<Change>)> = Vec::new();
        {
            let mut subscribers = self.subscribers.borrow_mut();
            for (number, each) in subscribers.each.iter_mut().filter(|(_, each)| each.org.0 == org) {
                let now = tree::files_in(&tree_doc, each.folder.as_str());
                let changes: Vec<Change> = tree::changed(&each.last, &now)
                    .into_iter()
                    .filter_map(|(path, hash)| {
                        Some(Change {
                            org: each.org.clone(),
                            path: DocPath::new(&path)?,
                            gone: hash.is_none(),
                            hash: hash.filter(|hash| !hash.is_empty()),
                        })
                    })
                    .collect();
                each.last = now;
                let primed = std::mem::replace(&mut each.primed, self.drive.is_synced(doc));
                if primed && !changes.is_empty() {
                    told.push((*number, changes));
                }
            }
        }
        for (number, changes) in told {
            // Taken out to call, put back after (unless dropped meanwhile).
            let Some(mut each) = self.subscribers.borrow_mut().each.remove(&number) else {
                continue;
            };
            for change in changes {
                (each.told)(change);
            }
            self.subscribers.borrow_mut().each.insert(number, each);
        }
    }

    /// Each change in `folder` of `org`, until dropped.
    pub fn subscribe(&self, org: &OrgId, folder: &DocPath, told: OnChange) -> Subscription {
        let doc_id = tree::files_doc(&org.0);
        let doc = self.drive.open(&doc_id);
        self.drive.hold(&doc_id);
        // What's there now is the start: only later changes are told.
        let primed = self.drive.is_synced(&doc_id);
        let last = tree::files_in(&doc, folder.as_str());
        let number = {
            let mut subscribers = self.subscribers.borrow_mut();
            subscribers.next += 1;
            let number = subscribers.next;
            subscribers.each.insert(
                number,
                Subscriber {
                    org: org.clone(),
                    folder: folder.clone(),
                    last,
                    primed,
                    told,
                },
            );
            number
        };
        let (subscribers, drive) = (Rc::downgrade(&self.subscribers), self.drive.clone());
        Subscription::new(move || {
            if let Some(subscribers) = subscribers.upgrade() {
                subscribers.borrow_mut().each.remove(&number);
            }
            drive.let_go(&doc_id);
        })
    }

    /// `org`'s tree, once the node's copy has arrived.
    async fn synced(&self, org: &OrgId) -> Result<(String, loro::LoroDoc), DriveError> {
        let doc_id = tree::files_doc(&org.0);
        let doc = self.synced_doc(&doc_id).await?;
        Ok((doc_id, doc))
    }

    /// The document `doc_id`, once the node's copy has arrived.
    pub async fn synced_doc(&self, doc_id: &str) -> Result<loro::LoroDoc, DriveError> {
        let doc = self.drive.open(doc_id);
        let mut waited = 0;
        while !self.drive.is_synced(doc_id) {
            if waited >= SYNC_WAIT_MS {
                return Err(DriveError::Unreachable {
                    why: format!("Drive's {doc_id} didn't arrive over /sync"),
                });
            }
            drive_client::sleep(50).await;
            waited += 50;
        }
        Ok(doc)
    }

    /// What was edited in `doc_id` sent to the node.
    pub fn commit(&self, doc_id: &str) {
        self.drive.commit(doc_id);
    }

    /// The file at `path` set to `size` bytes hashing to `hash` (its blob
    /// already put), if it's still at `base`: written once the node has it,
    /// and has it as the file's version (another page's write may have come
    /// first). One the node wasn't there to take is asked for again as it is:
    /// the tree here has it already, and sends it on the next connection.
    pub async fn put(&self, org: &OrgId, path: &DocPath, size: u64, hash: &str, base: Option<&str>) -> Result<Answer, DriveError> {
        let (doc_id, doc) = self.synced(org).await?;
        // Nothing is put in the tree while nobody is there to say what else changed.
        if self.drive.status() != drive_client::Status::Online {
            return Err(DriveError::Unreachable {
                why: "no connection to Drive's /sync".to_owned(),
            });
        }
        let at = || {
            tree::resolve(&doc, path.as_str())
                .filter(|found| !found.dir)
                .map(|found| found.hash)
        };
        let conflict = |now| DriveError::Conflict { path: path.0.clone(), now };
        if at().as_deref() != Some(hash) {
            let now = crate::net::now_ms() as i64;
            tree::put_file(&doc, path.as_str(), size, hash, base, now).map_err(|found| conflict(found.now))?;
            self.drive.commit(&doc_id);
        }
        let heard = self.saved(&doc_id).await?;
        // This page's own subscribers hear it as any device's change.
        self.tell(&doc_id);
        match at() {
            Some(now) if now == hash => Ok(heard),
            now => Err(conflict(now)),
        }
    }

    /// Every change made here to `doc_id` is on the node.
    pub async fn saved(&self, doc_id: &str) -> Result<Answer, DriveError> {
        let mut waited = 0;
        loop {
            match self.drive.state(doc_id) {
                drive_client::DocState::Saved => return Ok(Answer::Saved),
                drive_client::DocState::Refused(why) => return Err(DriveError::Unexpected { why }),
                // This browser has no room for Drive's copy, and says that in
                // place of whether the node has the change: given a moment.
                drive_client::DocState::NotKept(_) if waited >= UNSAID_WAIT_MS => return Ok(Answer::Unsaid),
                drive_client::DocState::Pending | drive_client::DocState::NotKept(_) => {}
            }
            if waited >= SYNC_WAIT_MS {
                return Err(DriveError::Unreachable {
                    why: "Drive hasn't said it has the change".to_owned(),
                });
            }
            drive_client::sleep(50).await;
            waited += 50;
        }
    }
}
