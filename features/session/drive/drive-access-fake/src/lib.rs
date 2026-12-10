//! Drive in memory: an organization's Studio folder as bytes by path,
//! share links, and changes told to subscribers. For the web app's harness
//! (a set to show with no server) and for tests.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use drive_access::{ByteRange, Change, DocPath, DriveAccess, DriveError, Entry, Listing, OnChange, Org, OrgId, ShareToken, Shared, Subscription};

#[derive(Default)]
struct State {
    orgs: Vec<Org>,
    /// Each file's bytes and revision.
    files: BTreeMap<(OrgId, DocPath), (Vec<u8>, u64)>,
    shares: BTreeMap<String, Shared>,
    /// Who's told what changes, by a number of their own.
    subscribers: BTreeMap<u64, (OrgId, Rc<RefCell<OnChange>>)>,
    next: u64,
}

/// Drive in memory. Clones share it.
#[derive(Clone, Default)]
pub struct FakeDrive {
    state: Rc<RefCell<State>>,
}

impl FakeDrive {
    pub fn new() -> FakeDrive {
        FakeDrive::default()
    }

    /// `org` can be opened.
    pub fn add_org(&self, org: Org) {
        let mut state = self.state.borrow_mut();
        if !state.orgs.contains(&org) {
            state.orgs.push(org);
        }
    }

    /// `bytes` written to `path` in `org`, and the change told.
    pub fn put(&self, org: &OrgId, path: &DocPath, bytes: impl Into<Vec<u8>>) {
        let revision = {
            let mut state = self.state.borrow_mut();
            state.next += 1;
            let revision = state.next;
            state.files.insert((org.clone(), path.clone()), (bytes.into(), revision));
            revision
        };
        self.tell(Change { org: org.clone(), path: path.clone(), revision, gone: false });
    }

    /// `path` removed from `org`, and the change told.
    pub fn remove(&self, org: &OrgId, path: &DocPath) {
        let removed = self.state.borrow_mut().files.remove(&(org.clone(), path.clone()));
        if let Some((_, revision)) = removed {
            self.tell(Change { org: org.clone(), path: path.clone(), revision, gone: true });
        }
    }

    /// Share link `token` opens `shared`.
    pub fn share(&self, token: &ShareToken, shared: Shared) {
        self.state.borrow_mut().shares.insert(token.0.clone(), shared);
    }

    fn tell(&self, change: Change) {
        // Told outside the borrow: a subscriber may read or write.
        let told: Vec<Rc<RefCell<OnChange>>> =
            self.state.borrow().subscribers.values().filter(|(org, _)| *org == change.org).map(|(_, changed)| changed.clone()).collect();
        for changed in told {
            (changed.borrow_mut())(change.clone());
        }
    }

    fn file(&self, org: &OrgId, path: &DocPath) -> Result<Vec<u8>, DriveError> {
        self.state.borrow().files.get(&(org.clone(), path.clone())).map(|(bytes, _)| bytes.clone()).ok_or_else(|| DriveError::NotFound { path: path.0.clone() })
    }
}

impl DriveAccess for FakeDrive {
    async fn orgs(&self) -> Result<Vec<Org>, DriveError> {
        Ok(self.state.borrow().orgs.clone())
    }

    async fn list(&self, org: &OrgId) -> Result<Listing, DriveError> {
        let state = self.state.borrow();
        if !state.orgs.iter().any(|one| one.id == *org) {
            return Err(DriveError::NotFound { path: org.0.clone() });
        }
        let entries = state
            .files
            .iter()
            .filter(|((of, _), _)| of == org)
            .map(|((_, path), (bytes, revision))| Entry { path: path.clone(), size: bytes.len() as u64, revision: *revision })
            .collect();
        Ok(Listing { entries })
    }

    async fn read(&self, org: &OrgId, path: &DocPath) -> Result<Vec<u8>, DriveError> {
        self.file(org, path)
    }

    async fn range(&self, org: &OrgId, path: &DocPath, range: ByteRange) -> Result<Vec<u8>, DriveError> {
        let bytes = self.file(org, path)?;
        let len = bytes.len();
        let clip = |at: u64| usize::try_from(at).unwrap_or(usize::MAX).min(len);
        let (start, end) = (clip(range.start), clip(range.end));
        Ok(bytes.get(start..end.max(start)).unwrap_or_default().to_vec())
    }

    fn subscribe(&self, org: &OrgId, changed: OnChange) -> Subscription {
        let number = {
            let mut state = self.state.borrow_mut();
            state.next += 1;
            let number = state.next;
            state.subscribers.insert(number, (org.clone(), Rc::new(RefCell::new(changed))));
            number
        };
        let state = Rc::downgrade(&self.state);
        Subscription::new(move || {
            if let Some(state) = state.upgrade() {
                state.borrow_mut().subscribers.remove(&number);
            }
        })
    }

    async fn open_share(&self, token: &ShareToken) -> Result<Shared, DriveError> {
        self.state.borrow().shares.get(&token.0).cloned().ok_or(DriveError::Denied)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_keeps_every_promise() {
        let fixture = drive_access_conformance::fixture();
        let drive = FakeDrive::new();
        drive.add_org(fixture.org.clone());
        for (path, bytes) in &fixture.files {
            drive.put(&fixture.org.id, path, bytes.clone());
        }
        drive.share(&fixture.share.0, fixture.share.1.clone());
        let touching = drive.clone();
        let files = fixture.files.clone();
        pollster::block_on(drive_access_conformance::every_promise(&drive, &fixture, move |org, path| {
            let bytes = files.iter().find(|(each, _)| each == path).map(|(_, bytes)| bytes.clone()).unwrap_or_default();
            touching.put(org, path, bytes);
        }));
    }

    #[test]
    fn a_removed_file_is_told_gone_and_reads_no_more() {
        let drive = FakeDrive::new();
        let org = OrgId("o".into());
        drive.add_org(Org { id: org.clone(), name: "O".into() });
        let path = DocPath::new("Setlists/a.setlist").unwrap();
        drive.put(&org, &path, b"x".to_vec());
        let told = Rc::new(RefCell::new(Vec::new()));
        let telling = told.clone();
        let _kept = drive.subscribe(&org, Box::new(move |change| telling.borrow_mut().push(change)));
        drive.remove(&org, &path);
        assert!(told.borrow()[0].gone);
        assert!(pollster::block_on(drive.read(&org, &path)).is_err());
    }
}
