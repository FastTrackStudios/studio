//! The Drive the page reads keeps the contract's promises: `AnyDrive` over
//! the made-up library's Drive in memory. (Over the server's, `WebDrive`
//! needs a server: see web-drive-access.)

use crate::{AnyDrive, FakeDrive};
use drive_access::{DocPath, OrgId};

drive_access_conformance::suite!(|fixture: &drive_access_conformance::Fixture| {
    let fake = FakeDrive::new();
    fake.add_org(fixture.org.clone());
    for (path, bytes) in &fixture.files {
        fake.put(&fixture.org, path, bytes.clone());
    }
    fake.share(fixture.share.0.clone(), fixture.share.1.clone());
    let files = fixture.files.clone();
    let touching = fake.clone();
    (AnyDrive::Fake(fake), move |org: &OrgId, path: &DocPath| {
        let mut bytes = files
            .iter()
            .find(|(each, _)| each == path)
            .map(|(_, bytes)| bytes.clone())
            .unwrap_or_default();
        bytes.push(b'\n');
        touching.put(org, path, bytes);
    })
});
