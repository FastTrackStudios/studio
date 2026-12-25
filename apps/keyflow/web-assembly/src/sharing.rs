//! The account's charts shared by link ([`keyflow_pages::sharing`]): a link is
//! Drive's own share, of a project that holds the song's file and nothing
//! beside it (no recordings). Whoever opens one is [`crate::site`]'s guest.

use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;

use drive_access::{DocPath, DriveAccess, DriveError, Level, OrgId, ProjectInfo, ShareInfo, ShareLink, ShareRequest};
use keyflow_pages::sharing::{Answer, Link, Links, Sharing};
use web_drive_access::WebDrive;

use crate::place;

/// `org`'s charts on `drive`, shared by links to the app at `home`, made as `who`.
pub struct ByLink<D> {
    pub drive: D,
    pub org: OrgId,
    pub who: String,
    pub home: String,
    /// Whether Drive lets a link's holder in to work on a chart; none: it can't be asked now.
    pub meets: Rc<dyn Fn() -> Pin<Box<dyn Future<Output = Option<bool>>>>>,
}

/// `who`'s charts of `org` shared by links that open in a browser.
#[must_use]
pub fn over(drive: &WebDrive, org: &OrgId, who: &str) -> Sharing {
    let asked = drive.clone();
    Sharing(Rc::new(ByLink {
        drive: drive.clone(),
        org: org.clone(),
        who: who.to_owned(),
        home: place::home(),
        meets: Rc::new(move || {
            let drive = asked.clone();
            Box::pin(async move { drive.meets_guests().await })
        }),
    }))
}

/// Whether `project` holds the chart at `path`.
fn has(project: &ProjectInfo, path: &DocPath) -> bool {
    project.parts.contains(path)
}

/// Whether it holds that and nothing else.
fn is_only(project: &ProjectInfo, path: &DocPath) -> bool {
    project.parts == [path.clone()] && project.elsewhere == 0 && project.docs.is_empty()
}

fn said(why: DriveError) -> String {
    match why {
        DriveError::Unreachable { .. } => "No connection: a link can be made once there is one".to_owned(),
        DriveError::SignedOut => "You're signed out: sign in to share a chart".to_owned(),
        DriveError::Denied => "You can't share this chart: it isn't yours to".to_owned(),
        why => format!("The chart couldn't be shared: {why}"),
    }
}

fn path_of(from: &str) -> Result<DocPath, String> {
    DocPath::new(from).ok_or_else(|| "This chart isn't on your Drive, so there is nothing to link to".to_owned())
}

impl<D: DriveAccess + Clone> ByLink<D> {
    fn link(&self, share: &ShareInfo, beyond: Option<&str>) -> Link {
        Link {
            id: share.link.token.clone(),
            address: place::share_address(&self.home, &share.link),
            edits: share.level == Level::Edit,
            beyond: beyond.map(str::to_owned),
        }
    }
}

impl<D: DriveAccess + Clone + 'static> Links for ByLink<D> {
    fn holds(&self, from: &str) -> bool {
        crate::account::is_theirs(from)
    }

    fn are_offered(&self) -> Pin<Box<dyn Future<Output = bool>>> {
        let asked = (self.meets)();
        Box::pin(async move { asked.await == Some(true) })
    }

    fn made(&self, from: &str) -> Answer<Vec<Link>> {
        let (this, path) = (self.again(), path_of(from));
        Box::pin(async move {
            let path = path?;
            let projects = this.drive.projects(&this.org).await.map_err(said)?;
            let mut shares = Vec::new();
            for project in projects.iter().filter(|project| has(project, &path)) {
                let beyond = (!is_only(project, &path)).then_some(project.name.as_str());
                let made = this.drive.shares(&this.org, &project.id).await.map_err(said)?;
                shares.extend(made.into_iter().map(|share| (share.created, this.link(&share, beyond))));
            }
            shares.sort_by_key(|(created, _)| std::cmp::Reverse(*created));
            Ok(shares.into_iter().map(|(_, link)| link).collect())
        })
    }

    fn make(&self, from: &str, title: &str, edits: bool) -> Answer<Link> {
        let (this, path, title) = (self.again(), path_of(from), title.trim().to_owned());
        Box::pin(async move {
            let path = path?;
            let folder = path.as_str().rsplit_once('/').and_then(|(folder, _)| DocPath::new(folder));
            let is_saved = match this.drive.list(&this.org, folder.as_ref()).await {
                Ok(listed) => listed.entries.iter().any(|entry| entry.path == path),
                Err(DriveError::NotFound { .. }) => false,
                Err(why) => return Err(said(why)),
            };
            if !is_saved {
                return Err("This chart isn't saved yet: it can be shared once it is".to_owned());
            }
            let projects = this.drive.projects(&this.org).await.map_err(said)?;
            let first = projects
                .iter()
                .find(|project| is_only(project, &path))
                .map(|project| project.id.clone());
            let project = match first {
                Some(project) => project,
                None => {
                    let name = if title.is_empty() { "Chart" } else { &title };
                    let made = this.drive.create_project(&this.org, name, "", std::slice::from_ref(&path)).await;
                    made.map_err(said)?.id
                }
            };
            let level = if edits { Level::Edit } else { Level::View };
            let request = ShareRequest {
                project,
                level,
                person: None,
                kinds: Vec::new(),
                // The song's file is read whole.
                download: true,
                expires: None,
                by: this.who.clone(),
            };
            let link = this.drive.create_share(&this.org, &request).await.map_err(said)?;
            Ok(Link {
                id: link.token.clone(),
                address: place::share_address(&this.home, &link),
                edits,
                beyond: None,
            })
        })
    }

    fn take_back(&self, _from: &str, id: &str) -> Answer<()> {
        let (this, id) = (self.again(), id.to_owned());
        Box::pin(async move {
            match this.drive.remove_share(&this.org, &id).await {
                // Gone already, by another of this person's windows.
                Ok(()) | Err(DriveError::NotFound { .. }) => Ok(()),
                Err(why) => Err(said(why)),
            }
        })
    }
}

impl<D: DriveAccess + Clone> ByLink<D> {
    fn again(&self) -> ByLink<D> {
        ByLink {
            drive: self.drive.clone(),
            org: self.org.clone(),
            who: self.who.clone(),
            home: self.home.clone(),
            meets: self.meets.clone(),
        }
    }
}

/// The link the page was opened by, if it was, and whether it can be read.
pub fn opened_by(fragment: &str) -> Option<Option<ShareLink>> {
    let link = fragment.strip_prefix(place::SHARE)?;
    let read = link.split_once('/').and_then(|(org, token)| {
        let (org, token) = (org.trim(), token.trim_end_matches('/'));
        let plain = |text: &str| !text.is_empty() && text.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
        (plain(org) && plain(token)).then(|| ShareLink {
            org: OrgId(org.to_owned()),
            token: token.to_owned(),
        })
    });
    Some(read)
}

#[cfg(test)]
mod tests {
    use drive_access_fake::FakeDrive;

    use super::*;

    const AT: &str = "Studio/Songs/Anchor/Anchor.session";

    fn by_link(drive: &FakeDrive) -> ByLink<FakeDrive> {
        ByLink {
            drive: drive.clone(),
            org: OrgId("org".into()),
            who: "someone@example.com".into(),
            home: "https://keyflow.example/editor".into(),
            meets: Rc::new(|| Box::pin(async { Some(true) })),
        }
    }

    fn drive() -> FakeDrive {
        let drive = FakeDrive::new();
        drive.add_org(OrgId("org".into()));
        for path in [AT, "Studio/Songs/Anchor/take 1.wav"] {
            drive.put(&OrgId("org".into()), &DocPath::new(path).expect("a path"), b"song".to_vec());
        }
        drive
    }

    #[test]
    fn a_link_opens_the_chart_and_nothing_beside_it() {
        let drive = drive();
        let links = by_link(&drive);
        pollster::block_on(async {
            let view = links.make(AT, "Anchor", false).await.expect("a link");
            let edit = links.make(AT, "Anchor", true).await.expect("another");
            assert_eq!((view.edits, edit.edits), (false, true));
            let (home, fragment) = view.address.split_at("https://keyflow.example/editor".len());
            assert_eq!(home, "https://keyflow.example/editor");
            let link = opened_by(fragment).expect("a link's address").expect("that reads");
            let shared = drive.open_share(&link).await.expect("it opens");
            assert_eq!(shared.level, Level::View);
            assert_eq!(shared.files.iter().map(|file| file.path.as_str()).collect::<Vec<_>>(), [AT]);
            // Both are of one project, and each is taken back alone.
            assert_eq!(links.made(AT).await.expect("listed").len(), 2);
            links.take_back(AT, &view.id).await.expect("taken back");
            links.take_back(AT, &view.id).await.expect("it is, already");
            assert_eq!(links.made(AT).await.expect("listed"), [edit]);
            assert!(drive.open_share(&link).await.is_err());
        });
    }

    #[test]
    fn a_chart_that_isnt_saved_has_no_link() {
        let links = by_link(&drive());
        let refused = pollster::block_on(links.make("Studio/Songs/New/New.session", "New", true));
        assert_eq!(refused, Err("This chart isn't saved yet: it can be shared once it is".to_owned()));
    }

    #[test]
    fn only_a_share_fragment_is_a_link() {
        assert_eq!(opened_by(""), None);
        assert_eq!(opened_by("#new"), None);
        assert_eq!(opened_by("#share=org"), Some(None));
        assert_eq!(opened_by("#share=org/a?b"), Some(None));
        let link = ShareLink {
            org: OrgId("org".into()),
            token: "0f-1".into(),
        };
        assert_eq!(opened_by("#share=org/0f-1"), Some(Some(link)));
    }

    #[test]
    fn links_are_offered_only_where_drive_lets_a_guest_in() {
        for (meets, offered) in [(Some(true), true), (Some(false), false), (None, false)] {
            let links = ByLink {
                meets: Rc::new(move || Box::pin(async move { meets })),
                ..by_link(&drive())
            };
            assert_eq!(pollster::block_on(links.are_offered()), offered);
        }
    }

    #[test]
    fn a_project_with_more_in_it_is_never_the_charts_own() {
        let drive = drive();
        let (org, at) = (OrgId("org".into()), DocPath::new(AT).expect("a path"));
        let links = by_link(&drive);
        pollster::block_on(async {
            let folder = DocPath::new("Studio/Songs").expect("a path");
            let wide = drive
                .create_project(&org, "The band", "", &[at.clone(), folder])
                .await
                .expect("a project");
            links.make(AT, "Anchor", false).await.expect("a link");
            assert!(drive.shares(&org, &wide.id).await.expect("listed").is_empty());
            let request = ShareRequest {
                project: wide.id,
                level: Level::View,
                person: None,
                kinds: Vec::new(),
                download: true,
                expires: None,
                by: String::new(),
            };
            drive.create_share(&org, &request).await.expect("a link of the project's");
            let made = links.made(AT).await.expect("listed");
            assert_eq!(made.iter().filter(|link| link.beyond.as_deref() == Some("The band")).count(), 1);
            assert_eq!(made.len(), 2);
        });
        let elsewhere = ProjectInfo {
            id: String::new(),
            name: String::new(),
            kind: String::new(),
            created: 0,
            parts: vec![at.clone()],
            elsewhere: 1,
            docs: Vec::new(),
        };
        assert!(!is_only(&elsewhere, &at), "a computer's folder goes with the link");
    }
}
