//! Drive in memory: an org's tree as bytes by path (its folders are the
//! paths' own), share links, and changes told to subscribers. For the web
//! app's harness (a set to show with no server) and for tests.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use drive_access::{
    ByteRange, Change, Comment, DocPath, DriveAccess, DriveError, Entry, Level, Listing, OnChange, OrgId, Project, ProjectInfo, Session,
    ShareInfo, ShareLink, ShareRequest, Shared, SharedFile, SignedUrl, Subscription,
};

/// Told each change under `folder` of `org`.
struct Subscriber {
    org: OrgId,
    folder: DocPath,
    changed: Rc<RefCell<OnChange>>,
}

/// A project, and its tree parts by id.
struct Kept {
    info: ProjectInfo,
    parts: Vec<(String, DocPath)>,
}

#[derive(Default)]
struct State {
    orgs: Vec<OrgId>,
    files: BTreeMap<(OrgId, DocPath), Vec<u8>>,
    shares: BTreeMap<ShareLink, Shared>,
    comments: BTreeMap<(ShareLink, DocPath), Vec<Comment>>,
    subscribers: BTreeMap<u64, Subscriber>,
    next: u64,
    projects: BTreeMap<(OrgId, String), Kept>,
    /// Links made with `create_share`: opened from their project as it is now.
    links: BTreeMap<ShareLink, ShareInfo>,
    /// Ids, tokens and creation times, in order (no clock, no randomness).
    minted: i64,
    /// Who is signed in; none: `someone`.
    who: Option<String>,
    /// Files nobody here may write.
    read_only: BTreeSet<DocPath>,
}

impl State {
    fn signed_in(&self, org: &OrgId) -> Result<(), DriveError> {
        match self.orgs.contains(org) {
            true => Ok(()),
            false => Err(DriveError::Denied),
        }
    }

    fn mint(&mut self) -> i64 {
        self.minted += 1;
        self.minted
    }

    fn project(&mut self, org: &OrgId, project: &str) -> Result<&mut Kept, DriveError> {
        self.signed_in(org)?;
        self.projects
            .get_mut(&(org.clone(), project.to_owned()))
            .ok_or_else(|| DriveError::NotFound { path: project.to_owned() })
    }

    /// `parts` as the project's tree parts, those already there keeping their ids.
    fn set_parts(&mut self, org: &OrgId, project: &str, parts: &[DocPath]) -> Result<(), DriveError> {
        let had = std::mem::take(&mut self.project(org, project)?.parts);
        let kept: Vec<(String, DocPath)> = parts
            .iter()
            .map(|path| match had.iter().find(|(_, was)| was == path) {
                Some(found) => found.clone(),
                None => (format!("part-{}", self.mint()), path.clone()),
            })
            .collect();
        let entry = self.project(org, project)?;
        entry.info.parts = kept.iter().map(|(_, path)| path.clone()).collect();
        entry.parts = kept;
        Ok(())
    }

    /// What a link made here opens: its project's parts' files as they are now.
    fn opened(&self, link: &ShareLink, info: &ShareInfo) -> Option<Shared> {
        let kept = self.projects.get(&(link.org.clone(), info.project.clone()))?;
        let files = kept
            .parts
            .iter()
            .flat_map(|(part, folder)| {
                let label = folder.as_str().rsplit('/').next().unwrap_or_default().to_owned();
                self.files
                    .iter()
                    .filter(move |((org, path), _)| org == &link.org && (path == folder || path.is_in(folder)))
                    .map(move |((_, path), bytes)| SharedFile {
                        part: part.clone(),
                        label: label.clone(),
                        path: path.clone(),
                        size: bytes.len() as u64,
                    })
            })
            .collect();
        let project = Project {
            id: kept.info.id.clone(),
            name: kept.info.name.clone(),
        };
        Some(Shared {
            org: link.org.clone(),
            project,
            level: info.level,
            person: info.person.clone(),
            expires: info.expires,
            files,
        })
    }
}

/// What happens once, after a read.
type Then = Box<dyn FnOnce()>;

/// The network between a page and its Drive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Network {
    #[default]
    Up,
    /// None: every call fails at once.
    Down,
    /// It is there and carries nothing: no call is ever answered.
    Silent,
    /// It is there, and the page's sign-in has run out.
    SignedOut,
}

/// Drive in memory; clones share it.
#[derive(Clone, Default)]
pub struct FakeDrive {
    state: Rc<RefCell<State>>,
    after_read: Rc<RefCell<Option<Then>>>,
    network: Rc<Cell<Network>>,
}

/// A file's hash here: FNV-1a, hex (Drive's is BLAKE3; any changing hash keeps the promises).
pub fn hash_of(bytes: &[u8]) -> String {
    let hash = bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("{hash:016x}")
}

impl FakeDrive {
    pub fn new() -> FakeDrive {
        FakeDrive::default()
    }

    /// `who` is signed in from now on.
    pub fn sign_in_as(&self, who: &str) {
        self.state.borrow_mut().who = Some(who.to_owned());
    }

    /// Whether `path` may only be read here.
    pub fn read_only(&self, path: &DocPath, is_read_only: bool) {
        let mut state = self.state.borrow_mut();
        match is_read_only {
            true => state.read_only.insert(path.clone()),
            false => state.read_only.remove(path),
        };
    }

    /// `org`, signed in to.
    pub fn add_org(&self, org: OrgId) {
        let mut state = self.state.borrow_mut();
        if !state.orgs.contains(&org) {
            state.orgs.push(org);
        }
    }

    /// `path` of `org` is `bytes` now; subscribers are told.
    pub fn put(&self, org: &OrgId, path: &DocPath, bytes: impl Into<Vec<u8>>) {
        let bytes = bytes.into();
        let hash = hash_of(&bytes);
        self.state.borrow_mut().files.insert((org.clone(), path.clone()), bytes);
        self.tell(Change {
            org: org.clone(),
            path: path.clone(),
            hash: Some(hash),
            gone: false,
        });
    }

    /// `path` of `org` is gone; subscribers are told.
    pub fn remove(&self, org: &OrgId, path: &DocPath) {
        let removed = self.state.borrow_mut().files.remove(&(org.clone(), path.clone()));
        if removed.is_some() {
            self.tell(Change {
                org: org.clone(),
                path: path.clone(),
                hash: None,
                gone: true,
            });
        }
    }

    /// `then` happens straight after the next read of a file: somebody else's
    /// change, landing while a page is still opening it.
    pub fn after_next_read(&self, then: impl FnOnce() + 'static) {
        *self.after_read.borrow_mut() = Some(Box::new(then));
    }

    /// The network is as `network` says from here on, for the signed-in account's calls.
    pub fn network(&self, network: Network) {
        self.network.set(network);
    }

    async fn reached(&self) -> Result<(), DriveError> {
        match self.network.get() {
            Network::Up => Ok(()),
            Network::Down => Err(DriveError::Unreachable {
                why: "no network".to_owned(),
            }),
            Network::Silent => std::future::pending().await,
            Network::SignedOut => Err(DriveError::SignedOut),
        }
    }

    /// `link` opens `shared`.
    pub fn share(&self, link: ShareLink, shared: Shared) {
        self.state.borrow_mut().shares.insert(link, shared);
    }

    fn tell(&self, change: Change) {
        // Told outside the borrow: a subscriber may read or write.
        let parent = change.path.as_str().rsplit_once('/').and_then(|(folder, _)| DocPath::new(folder));
        let told: Vec<Rc<RefCell<OnChange>>> = self
            .state
            .borrow()
            .subscribers
            .values()
            .filter(|each| each.org == change.org && parent.as_ref() == Some(&each.folder))
            .map(|each| each.changed.clone())
            .collect();
        for changed in told {
            (changed.borrow_mut())(change.clone());
        }
    }

    fn file(&self, org: &OrgId, path: &DocPath) -> Result<Vec<u8>, DriveError> {
        self.state
            .borrow()
            .files
            .get(&(org.clone(), path.clone()))
            .cloned()
            .ok_or_else(|| DriveError::NotFound { path: path.0.clone() })
    }
}

impl DriveAccess for FakeDrive {
    async fn session(&self) -> Result<Session, DriveError> {
        self.reached().await?;
        let orgs = self.state.borrow().orgs.clone();
        Ok(Session {
            signed_in: true,
            who: Some(self.state.borrow().who.clone().unwrap_or_else(|| "someone".into())),
            default: orgs.first().cloned(),
            orgs,
            sign_in: None,
        })
    }

    async fn list(&self, org: &OrgId, folder: Option<&DocPath>) -> Result<Listing, DriveError> {
        self.reached().await?;
        let state = self.state.borrow();
        if !state.orgs.contains(org) {
            return Err(DriveError::NotFound { path: org.0.clone() });
        }
        let prefix = folder.map(|folder| format!("{}/", folder.as_str())).unwrap_or_default();
        let mut folders = BTreeSet::new();
        let mut entries = Vec::new();
        for ((of, path), bytes) in &state.files {
            let Some(rest) = path.as_str().strip_prefix(&prefix).filter(|_| of == org) else {
                continue;
            };
            match rest.split_once('/') {
                Some((name, _)) => {
                    folders.insert(name.to_owned());
                }
                None => entries.push(Entry {
                    path: path.clone(),
                    dir: false,
                    size: bytes.len() as u64,
                    hash: Some(hash_of(bytes)),
                }),
            }
        }
        if entries.is_empty() && folders.is_empty() && folder.is_some() {
            return Err(DriveError::NotFound { path: prefix });
        }
        for name in folders {
            if let Some(path) = DocPath::new(&format!("{prefix}{name}")) {
                entries.push(Entry {
                    path,
                    dir: true,
                    size: 0,
                    hash: None,
                });
            }
        }
        Ok(Listing { entries })
    }

    async fn read(&self, org: &OrgId, path: &DocPath) -> Result<Vec<u8>, DriveError> {
        self.reached().await?;
        let read = self.file(org, path);
        let then = self.after_read.borrow_mut().take();
        if let Some(then) = then {
            then();
        }
        read
    }

    fn hash_of(&self, bytes: &[u8]) -> String {
        hash_of(bytes)
    }

    async fn range(&self, org: &OrgId, path: &DocPath, range: ByteRange) -> Result<Vec<u8>, DriveError> {
        self.reached().await?;
        let bytes = self.file(org, path)?;
        let len = bytes.len();
        let clip = |at: u64| usize::try_from(at).unwrap_or(usize::MAX).min(len);
        let (start, end) = (clip(range.start), clip(range.end));
        Ok(bytes.get(start..end.max(start)).unwrap_or_default().to_vec())
    }

    async fn media_url(&self, org: &OrgId, hash: &str) -> Result<SignedUrl, DriveError> {
        self.reached().await?;
        let state = self.state.borrow();
        let found = state.files.iter().any(|((of, _), bytes)| of == org && hash_of(bytes) == hash);
        match found {
            true => Ok(SignedUrl {
                url: format!("/m/fake-{hash}"),
                expires: u64::MAX,
            }),
            false => Err(DriveError::NotFound { path: hash.to_owned() }),
        }
    }

    fn subscribe(&self, org: &OrgId, folder: &DocPath, changed: OnChange) -> Subscription {
        let number = {
            let mut state = self.state.borrow_mut();
            state.next += 1;
            let number = state.next;
            state.subscribers.insert(
                number,
                Subscriber {
                    org: org.clone(),
                    folder: folder.clone(),
                    changed: Rc::new(RefCell::new(changed)),
                },
            );
            number
        };
        let state = Rc::downgrade(&self.state);
        Subscription::new(move || {
            if let Some(state) = state.upgrade() {
                state.borrow_mut().subscribers.remove(&number);
            }
        })
    }

    async fn open_share(&self, link: &ShareLink) -> Result<Shared, DriveError> {
        self.reached().await?;
        let state = self.state.borrow();
        let made = state.links.get(link).and_then(|info| state.opened(link, info));
        state
            .shares
            .get(link)
            .cloned()
            .or(made)
            .ok_or_else(|| DriveError::NotFound { path: link.token.clone() })
    }

    async fn write(&self, org: &OrgId, path: &DocPath, bytes: Vec<u8>, base: Option<&str>) -> Result<String, DriveError> {
        self.reached().await?;
        let now = {
            let state = self.state.borrow();
            if !state.orgs.contains(org) || state.read_only.contains(path) {
                return Err(DriveError::Denied);
            }
            state.files.get(&(org.clone(), path.clone())).map(|bytes| hash_of(bytes))
        };
        if now.as_deref() != base {
            return Err(DriveError::Conflict { path: path.0.clone(), now });
        }
        let hash = hash_of(&bytes);
        self.put(org, path, bytes);
        Ok(hash)
    }

    async fn comments(&self, link: &ShareLink, path: &DocPath) -> Result<Vec<Comment>, DriveError> {
        self.shared_file(link, path)?;
        Ok(self
            .state
            .borrow()
            .comments
            .get(&(link.clone(), path.clone()))
            .cloned()
            .unwrap_or_default())
    }

    async fn comment(&self, link: &ShareLink, path: &DocPath, name: &str, body: &str, at_ms: Option<i64>) -> Result<String, DriveError> {
        if self.shared_file(link, path)? < Level::Comment {
            return Err(DriveError::Denied);
        }
        let mut state = self.state.borrow_mut();
        let said = state.comments.entry((link.clone(), path.clone())).or_default();
        let id = format!("c{}", said.len() + 1);
        said.push(Comment {
            id: id.clone(),
            by: format!("{name} (guest)"),
            body: body.to_owned(),
            at_ms,
            created: 0,
            resolved: false,
        });
        Ok(id)
    }

    async fn projects(&self, org: &OrgId) -> Result<Vec<ProjectInfo>, DriveError> {
        let state = self.state.borrow();
        state.signed_in(org)?;
        let mut all: Vec<ProjectInfo> = state
            .projects
            .iter()
            .filter(|((of, _), _)| of == org)
            .map(|(_, kept)| kept.info.clone())
            .collect();
        all.sort_by_key(|project| project.name.to_lowercase());
        Ok(all)
    }

    async fn create_project(&self, org: &OrgId, name: &str, kind: &str, parts: &[DocPath]) -> Result<ProjectInfo, DriveError> {
        let mut state = self.state.borrow_mut();
        state.signed_in(org)?;
        let created = state.mint();
        let id = format!("project-{created}");
        let kind = if kind.is_empty() { "Project" } else { kind };
        let info = ProjectInfo {
            id: id.clone(),
            name: name.to_owned(),
            kind: kind.to_owned(),
            created,
            parts: Vec::new(),
            elsewhere: 0,
            docs: Vec::new(),
        };
        state.projects.insert((org.clone(), id.clone()), Kept { info, parts: Vec::new() });
        state.set_parts(org, &id, parts)?;
        Ok(state.project(org, &id)?.info.clone())
    }

    async fn set_parts(&self, org: &OrgId, project: &str, parts: &[DocPath]) -> Result<(), DriveError> {
        self.state.borrow_mut().set_parts(org, project, parts)
    }

    async fn link_doc(&self, org: &OrgId, project: &str, doc: &str, on: bool) -> Result<(), DriveError> {
        let mut state = self.state.borrow_mut();
        let docs = &mut state.project(org, project)?.info.docs;
        docs.retain(|each| each != doc);
        if on {
            docs.push(doc.to_owned());
            docs.sort();
        }
        Ok(())
    }

    async fn create_share(&self, org: &OrgId, request: &ShareRequest) -> Result<ShareLink, DriveError> {
        let mut state = self.state.borrow_mut();
        state.project(org, &request.project)?;
        let created = state.mint();
        let link = ShareLink {
            org: org.clone(),
            token: format!("fake-share-{created:08}"),
        };
        let info = ShareInfo {
            link: link.clone(),
            project: request.project.clone(),
            level: request.level,
            person: request.person.clone(),
            created,
            expires: request.expires,
            download: request.download,
        };
        state.links.insert(link.clone(), info);
        Ok(link)
    }

    async fn shares(&self, org: &OrgId, project: &str) -> Result<Vec<ShareInfo>, DriveError> {
        let mut state = self.state.borrow_mut();
        state.project(org, project)?;
        let mut all: Vec<ShareInfo> = state
            .links
            .values()
            .filter(|info| &info.link.org == org && info.project == project)
            .cloned()
            .collect();
        all.sort_by_key(|info| std::cmp::Reverse(info.created));
        Ok(all)
    }

    async fn remove_share(&self, org: &OrgId, token: &str) -> Result<(), DriveError> {
        let mut state = self.state.borrow_mut();
        state.signed_in(org)?;
        let link = ShareLink {
            org: org.clone(),
            token: token.to_owned(),
        };
        match state.links.remove(&link) {
            Some(_) => Ok(()),
            None => Err(DriveError::NotFound { path: token.to_owned() }),
        }
    }
}

impl FakeDrive {
    /// `path` as one of `link`'s files: the link's level.
    fn shared_file(&self, link: &ShareLink, path: &DocPath) -> Result<Level, DriveError> {
        let state = self.state.borrow();
        let shared = state
            .shares
            .get(link)
            .ok_or_else(|| DriveError::NotFound { path: link.token.clone() })?;
        match shared.files.iter().any(|file| &file.path == path) {
            true => Ok(shared.level),
            false => Err(DriveError::NotFound { path: path.0.clone() }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    drive_access_conformance::suite!(|fixture: &drive_access_conformance::Fixture| {
        let drive = FakeDrive::new();
        drive.add_org(fixture.org.clone());
        for (path, bytes) in &fixture.files {
            drive.put(&fixture.org, path, bytes.clone());
        }
        drive.share(fixture.share.0.clone(), fixture.share.1.clone());
        let touching = drive.clone();
        let files = fixture.files.clone();
        (drive, move |org: &OrgId, path: &DocPath| {
            let mut bytes = files
                .iter()
                .find(|(each, _)| each == path)
                .map(|(_, bytes)| bytes.clone())
                .unwrap_or_default();
            bytes.push(b'\n');
            touching.put(org, path, bytes);
        })
    });

    #[test]
    fn a_comment_link_takes_notes_on_its_files_only() {
        let drive = FakeDrive::new();
        let org = OrgId("o".into());
        let path = DocPath::new("Studio/Songs/A/Media/mix.ogg").unwrap();
        let link = ShareLink {
            org: org.clone(),
            token: "c".into(),
        };
        let file = drive_access::SharedFile {
            part: "mix".into(),
            label: String::new(),
            path: path.clone(),
            size: 0,
        };
        let shared = Shared {
            org,
            project: drive_access::Project {
                id: "p".into(),
                name: "A".into(),
            },
            level: Level::Comment,
            person: None,
            expires: None,
            files: vec![file],
        };
        drive.share(link.clone(), shared);
        pollster::block_on(drive.comment(&link, &path, "Ava", "Louder vocals", Some(42_000))).unwrap();
        let said = pollster::block_on(drive.comments(&link, &path)).unwrap();
        assert_eq!((said[0].by.as_str(), said[0].at_ms), ("Ava (guest)", Some(42_000)));
        assert!(pollster::block_on(drive.comment(&link, &DocPath::new("Elsewhere/x").unwrap(), "Ava", "x", None)).is_err());
    }

    #[test]
    fn a_removed_file_is_told_gone_and_reads_no_more() {
        let drive = FakeDrive::new();
        let org = OrgId("o".into());
        drive.add_org(org.clone());
        let path = DocPath::new("Studio/Setlists/a.setlist").unwrap();
        drive.put(&org, &path, b"x".to_vec());
        let told = Rc::new(RefCell::new(Vec::new()));
        let telling = told.clone();
        let _kept = drive.subscribe(
            &org,
            &DocPath::new("Studio/Setlists").unwrap(),
            Box::new(move |change| telling.borrow_mut().push(change)),
        );
        drive.remove(&org, &path);
        assert!(told.borrow()[0].gone);
        assert!(pollster::block_on(drive.read(&org, &path)).is_err());
    }
}
