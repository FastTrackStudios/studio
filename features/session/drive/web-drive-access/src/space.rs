//! An org's projects and share links as Drive keeps them: in the org's
//! registry, the Loro document `{org}/drive:space` (Drive's
//! `drive_files::space_doc`), read and written with Drive's own
//! `drive_files::projects`. A project's parts here are folders of the
//! org's Drive tree (`TREE`), labelled by the folder's name; parts on a
//! computer's folders are kept as they are and not listed.
//!
//! Drive keeps a link's expiry in ms since the epoch; the contract says
//! seconds. Each function edits `doc` only; the caller commits it.

use drive_access::{DocPath, DriveError, Level, OrgId, ProjectInfo, ShareInfo, ShareLink, ShareRequest};
use drive_files::projects::{self, Part, TREE};
use loro::LoroDoc;

/// The registry's document id for `org`.
pub fn space_doc(org: &OrgId) -> String {
    drive_files::space_doc(&org.0)
}

/// Drive refused to edit its own document: never expected.
fn unexpected(why: loro::LoroError) -> DriveError {
    DriveError::Unexpected { why: why.to_string() }
}

fn not_found(project: &str) -> DriveError {
    DriveError::NotFound { path: project.to_owned() }
}

/// A part that is a folder of the project's own org's tree.
fn is_tree(part: &Part) -> bool {
    part.in_tree() && part.space.is_empty()
}

fn info(project: projects::Project) -> ProjectInfo {
    let elsewhere = project.parts.iter().filter(|part| !is_tree(part)).count();
    let parts = project
        .parts
        .iter()
        .filter(|part| is_tree(part))
        .filter_map(|part| DocPath::new(&part.path))
        .collect();
    ProjectInfo {
        id: project.id,
        name: project.name,
        kind: project.kind,
        created: project.created,
        parts,
        elsewhere,
        docs: project.docs,
    }
}

/// The org's projects, by name.
pub fn list(doc: &LoroDoc) -> Vec<ProjectInfo> {
    projects::projects(doc).into_iter().map(info).collect()
}

/// `project`, or refused as not there.
fn find(doc: &LoroDoc, project: &str) -> Result<projects::Project, DriveError> {
    projects::projects(doc)
        .into_iter()
        .find(|each| each.id == project)
        .ok_or_else(|| not_found(project))
}

/// A new project with the tree folders `parts`.
pub fn create(doc: &LoroDoc, name: &str, kind: &str, parts: &[DocPath]) -> Result<ProjectInfo, DriveError> {
    let id = projects::add_project(doc, name, kind).map_err(unexpected)?;
    set_parts(doc, &id, parts)?;
    find(doc, &id).map(info)
}

/// The name a part is shown by: its folder's.
fn label_of(folder: &DocPath) -> &str {
    folder.as_str().rsplit('/').next().unwrap_or_default()
}

/// `project`'s tree parts are `parts`: the others taken out, the new ones
/// added, those kept left (their ids, and so links to their files, stay).
pub fn set_parts(doc: &LoroDoc, project: &str, parts: &[DocPath]) -> Result<(), DriveError> {
    let had: Vec<Part> = find(doc, project)?.parts.into_iter().filter(is_tree).collect();
    for gone in had.iter().filter(|part| !parts.iter().any(|path| path.as_str() == part.path)) {
        projects::remove_part(doc, project, &gone.id).map_err(unexpected)?;
    }
    for new in parts.iter().filter(|path| !had.iter().any(|part| part.path == path.as_str())) {
        projects::add_part(doc, project, label_of(new), TREE, new.as_str()).map_err(unexpected)?;
    }
    Ok(())
}

/// The app document `doc_id` in `project`, or out of it.
pub fn link_doc(doc: &LoroDoc, project: &str, doc_id: &str, on: bool) -> Result<(), DriveError> {
    find(doc, project)?;
    projects::link_doc(doc, project, doc_id, on).map_err(unexpected)
}

fn to_drive(level: Level) -> projects::Level {
    match level {
        Level::View => projects::Level::View,
        Level::Comment => projects::Level::Comment,
        Level::Edit => projects::Level::Edit,
    }
}

fn from_drive(level: projects::Level) -> Level {
    match level {
        projects::Level::View => Level::View,
        projects::Level::Comment => Level::Comment,
        projects::Level::Edit => Level::Edit,
    }
}

/// Seconds since the epoch as Drive keeps an expiry: ms, 0 for never.
fn expiry_ms(expires: Option<u64>) -> i64 {
    expires.map_or(0, |secs| i64::try_from(secs.saturating_mul(1000)).unwrap_or(i64::MAX))
}

/// Drive's expiry (ms, 0 for never) as the contract's seconds.
pub fn expiry_secs(ms: i64) -> Option<u64> {
    u64::try_from(ms).ok().filter(|ms| *ms > 0).map(|ms| ms / 1000)
}

/// A new link `token` of `org` for `request.project`.
pub fn create_share(doc: &LoroDoc, org: &OrgId, token: &str, request: &ShareRequest) -> Result<ShareLink, DriveError> {
    find(doc, &request.project)?;
    let grant = projects::Grant {
        level: to_drive(request.level),
        person: request.person.clone().unwrap_or_default(),
        expires: expiry_ms(request.expires),
        download: request.download,
    };
    projects::add_share_grant(doc, token, &request.project, &request.kinds, &request.by, &grant).map_err(unexpected)?;
    Ok(ShareLink {
        org: org.clone(),
        token: token.to_owned(),
    })
}

/// `project`'s links of `org`, newest first.
pub fn shares(doc: &LoroDoc, org: &OrgId, project: &str) -> Result<Vec<ShareInfo>, DriveError> {
    find(doc, project)?;
    let listed = projects::shares(doc, project).into_iter().map(|share| ShareInfo {
        link: ShareLink {
            org: org.clone(),
            token: share.token,
        },
        project: share.project,
        level: from_drive(share.level),
        person: Some(share.person).filter(|person| !person.is_empty()),
        created: share.created,
        expires: expiry_secs(share.expires),
        download: share.download,
    });
    Ok(listed.collect())
}

/// The link `token` gone.
pub fn remove_share(doc: &LoroDoc, token: &str) -> Result<(), DriveError> {
    projects::share(doc, token).ok_or_else(|| not_found(token))?;
    projects::remove_share(doc, token).map_err(unexpected)
}

/// 16 random bytes as a version 4 UUID (RFC 9562): a link's token.
pub fn uuid_v4(mut bytes: [u8; 16]) -> String {
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &hex[0..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..32])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(text: &str) -> DocPath {
        DocPath::new(text).unwrap()
    }

    #[test]
    fn a_project_lists_its_tree_parts_and_documents() {
        let doc = LoroDoc::new();
        let made = create(
            &doc,
            "Sunday",
            "MusicEvent",
            &[path("Studio/Setlists/Sunday"), path("Studio/Songs/Paper Boats")],
        )
        .unwrap();
        link_doc(&doc, &made.id, "studio:setlist:sunday", true).unwrap();
        // A part on a computer's own folder is kept, and not listed.
        projects::add_part(&doc, &made.id, "Stems", "loc-1", "Stems").unwrap();
        let listed = list(&doc);
        assert_eq!(
            (listed[0].kind.as_str(), listed[0].parts.len(), &listed[0].docs),
            ("MusicEvent", 2, &vec!["studio:setlist:sunday".to_owned()])
        );
        let labels: Vec<String> = find(&doc, &made.id).unwrap().parts.into_iter().map(|part| part.label).collect();
        assert_eq!(labels, ["Paper Boats", "Stems", "Sunday"], "labelled by the folder's name");
    }

    #[test]
    fn setting_parts_keeps_the_ids_of_those_kept() {
        let doc = LoroDoc::new();
        let made = create(&doc, "Sunday", "", &[path("A"), path("B")]).unwrap();
        assert_eq!(made.kind, "Project");
        let id_of = |folder: &str| {
            find(&doc, &made.id)
                .unwrap()
                .parts
                .into_iter()
                .find(|part| part.path == folder)
                .map(|part| part.id)
        };
        let kept = id_of("B");
        set_parts(&doc, &made.id, &[path("B"), path("C")]).unwrap();
        assert_eq!((id_of("A"), id_of("B")), (None, kept));
        assert_eq!(list(&doc)[0].parts, [path("B"), path("C")]);
    }

    #[test]
    fn a_link_carries_its_level_person_and_expiry_until_removed() {
        let (doc, org) = (LoroDoc::new(), OrgId("cbu".into()));
        let made = create(&doc, "Sunday", "MusicEvent", &[path("Studio/Setlists")]).unwrap();
        let token = uuid_v4([7; 16]);
        let request = ShareRequest {
            project: made.id.clone(),
            level: Level::View,
            person: Some("bass".into()),
            kinds: vec![],
            download: false,
            expires: Some(1_900_000_000),
            by: "band".into(),
        };
        let link = create_share(&doc, &org, &token, &request).unwrap();
        let listed = shares(&doc, &org, &made.id).unwrap();
        assert_eq!(
            (
                listed[0].link == link,
                listed[0].level,
                listed[0].person.as_deref(),
                listed[0].expires
            ),
            (true, Level::View, Some("bass"), Some(1_900_000_000))
        );
        assert_eq!(
            projects::share(&doc, &token).unwrap().expires,
            1_900_000_000_000,
            "Drive keeps it in ms"
        );
        remove_share(&doc, &token).unwrap();
        assert!(shares(&doc, &org, &made.id).unwrap().is_empty());
        assert!(matches!(remove_share(&doc, &token), Err(DriveError::NotFound { .. })));
    }

    #[test]
    fn an_unknown_project_is_refused() {
        let (doc, org) = (LoroDoc::new(), OrgId("cbu".into()));
        let request = ShareRequest {
            project: "nope".into(),
            level: Level::Edit,
            person: None,
            kinds: vec![],
            download: true,
            expires: None,
            by: String::new(),
        };
        assert!(matches!(
            create_share(&doc, &org, &uuid_v4([1; 16]), &request),
            Err(DriveError::NotFound { .. })
        ));
        assert!(matches!(set_parts(&doc, "nope", &[]), Err(DriveError::NotFound { .. })));
        assert!(matches!(link_doc(&doc, "nope", "x", true), Err(DriveError::NotFound { .. })));
        assert!(matches!(shares(&doc, &org, "nope"), Err(DriveError::NotFound { .. })));
    }

    #[test]
    fn a_token_is_a_version_4_uuid() {
        assert_eq!(uuid_v4([0xff; 16]), "ffffffff-ffff-4fff-bfff-ffffffffffff");
        assert_eq!(uuid_v4([0; 16]).len(), 36);
    }
}
