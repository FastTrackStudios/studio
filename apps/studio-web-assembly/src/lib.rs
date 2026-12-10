//! Studio on the web, wired: Drive reached over HTTP from the page
//! (`web-drive-access`) or held in memory (`drive-access-fake`, the made-up
//! library), and the setlist store over files in memory (`setlist-files`).

use drive_access::{ByteRange, DocPath, DriveAccess, DriveError, Listing, OnChange, Org, OrgId, ShareToken, Shared, Subscription};

pub use drive_access_fake::FakeDrive;
pub use setlist_files::{Files, Folders, MemoryFiles};
pub use web_drive_access::WebDrive;

/// The setlist store the page runs: the org's folders, in memory.
pub type Store = setlist_files::FolderStore<MemoryFiles>;

/// The store over `files`, its folders `folders`.
pub fn store(folders: Folders, files: MemoryFiles) -> Store {
    setlist_files::FolderStore::over(folders, files)
}

/// Drive's API at `base`, through share link `share` if given.
pub fn web_drive(base: &str, share: Option<ShareToken>) -> WebDrive {
    WebDrive::new(base, share)
}

/// The Drive the page reads: the server's, or the one in memory.
#[derive(Clone)]
pub enum AnyDrive {
    Web(WebDrive),
    Fake(FakeDrive),
}

impl DriveAccess for AnyDrive {
    async fn orgs(&self) -> Result<Vec<Org>, DriveError> {
        match self {
            AnyDrive::Web(drive) => drive.orgs().await,
            AnyDrive::Fake(drive) => drive.orgs().await,
        }
    }

    async fn list(&self, org: &OrgId) -> Result<Listing, DriveError> {
        match self {
            AnyDrive::Web(drive) => drive.list(org).await,
            AnyDrive::Fake(drive) => drive.list(org).await,
        }
    }

    async fn read(&self, org: &OrgId, path: &DocPath) -> Result<Vec<u8>, DriveError> {
        match self {
            AnyDrive::Web(drive) => drive.read(org, path).await,
            AnyDrive::Fake(drive) => drive.read(org, path).await,
        }
    }

    async fn range(&self, org: &OrgId, path: &DocPath, range: ByteRange) -> Result<Vec<u8>, DriveError> {
        match self {
            AnyDrive::Web(drive) => drive.range(org, path, range).await,
            AnyDrive::Fake(drive) => drive.range(org, path, range).await,
        }
    }

    fn subscribe(&self, org: &OrgId, changed: OnChange) -> Subscription {
        match self {
            AnyDrive::Web(drive) => drive.subscribe(org, changed),
            AnyDrive::Fake(drive) => drive.subscribe(org, changed),
        }
    }

    async fn open_share(&self, token: &ShareToken) -> Result<Shared, DriveError> {
        match self {
            AnyDrive::Web(drive) => drive.open_share(token).await,
            AnyDrive::Fake(drive) => drive.open_share(token).await,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn either_drive_is_reached_through_the_one_type() {
        let fake = FakeDrive::new();
        fake.add_org(Org { id: OrgId("o".into()), name: "O".into() });
        assert_eq!(pollster::block_on(AnyDrive::Fake(fake).orgs()).unwrap().len(), 1);
        assert!(pollster::block_on(AnyDrive::Web(web_drive("/api", None)).orgs()).is_err(), "natively there's no fetch");
        let store = store(Folders { songs: "/d/Songs".into(), setlists: "/d/Setlists".into() }, MemoryFiles::default());
        assert!(setlist::SetlistStore::setlists(&store).setlists().next().is_none());
    }
}
