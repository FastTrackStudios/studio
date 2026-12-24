//! An org's Drive tree as Drive keeps it: the Loro document
//! `{org}/drive:files`, a movable tree (`files`) whose nodes' metadata
//! hold `name`, `kind` (`dir` or `file`) and, for a file, `size`, `mtime`
//! (ms), `hash` (BLAKE3 hex) and `mime`. Drive's `drive_files::tree`, the
//! few parts a page needs to list a folder and to write a file, ported as
//! they are (Drive's `docs/web.md` names the document; the format is
//! Drive's).
//!
//! **A write** is Drive's own upload: the bytes put as a blob
//! (`PUT /blobs/{hash}`, refused unless they hash to it), then the file's
//! `size` and `hash` set in this document ([`put_file`]), which syncs. A
//! write names the hash it was made over (`base`, the version the page
//! read); one made over another version is refused ([`Conflict`]) rather
//! than overwrite it. Two writes that cross on the wire (each checked
//! against its own copy) both reach the node, and Loro keeps the later;
//! the other writer is then told the file changed and reads it again.

use std::collections::BTreeMap;

use loro::{LoroDoc, LoroMap, LoroTree, LoroValue, TreeID, TreeParentId, ValueOrContainer};

/// The tree document's id for `org`.
pub fn files_doc(org: &str) -> String {
    format!("{org}/drive:files")
}

/// What Drive names the bin: never written into.
const TRASH: &str = "Trash";

/// A folder or a file.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub id: TreeID,
    pub name: String,
    pub dir: bool,
    pub size: u64,
    pub hash: String,
}

/// A write that would have overwritten a version it wasn't made over.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conflict {
    /// The file's hash now (none: it isn't there).
    pub now: Option<String>,
}

fn tree(doc: &LoroDoc) -> LoroTree {
    let t = doc.get_tree("files");
    if !t.is_fractional_index_enabled() {
        t.enable_fractional_index(0);
    }
    t
}

fn text(m: &LoroMap, k: &str) -> String {
    match m.get(k) {
        Some(ValueOrContainer::Value(LoroValue::String(v))) => v.to_string(),
        _ => String::new(),
    }
}

fn number(m: &LoroMap, k: &str) -> i64 {
    match m.get(k) {
        Some(ValueOrContainer::Value(LoroValue::I64(v))) => v,
        Some(ValueOrContainer::Value(LoroValue::Double(v))) => v as i64,
        _ => 0,
    }
}

fn parent_id(parent: Option<TreeID>) -> TreeParentId {
    parent.map_or(TreeParentId::Root, TreeParentId::Node)
}

fn node(t: &LoroTree, id: TreeID) -> Option<Node> {
    if !t.contains(id) || t.is_node_deleted(&id).unwrap_or(true) {
        return None;
    }
    let m = t.get_meta(id).ok()?;
    Some(Node {
        id,
        name: text(&m, "name"),
        dir: text(&m, "kind") == "dir",
        size: number(&m, "size").max(0) as u64,
        hash: text(&m, "hash"),
    })
}

/// A folder's entries (`None`: the top), as Drive lists them: by name, two
/// of one name (made at once on two devices) the older first.
pub fn children(doc: &LoroDoc, parent: Option<TreeID>) -> Vec<Node> {
    let t = tree(doc);
    let mut out: Vec<Node> = t
        .children(parent_id(parent))
        .unwrap_or_default()
        .into_iter()
        .filter_map(|id| node(&t, id))
        .collect();
    out.sort_by_key(|a| (!a.dir, a.name.to_lowercase(), a.id.to_string()));
    out
}

/// The entry named `name` in a folder: the first of that name, as Drive's
/// listing shows it unnumbered.
fn lookup(doc: &LoroDoc, parent: Option<TreeID>, name: &str) -> Option<Node> {
    children(doc, parent).into_iter().find(|each| each.name == name)
}

/// The entry at `path` (`Studio/Songs/a.song`).
pub fn resolve(doc: &LoroDoc, path: &str) -> Option<Node> {
    let mut at: Option<Node> = None;
    for part in path.split('/').filter(|part| !part.is_empty()) {
        at = Some(lookup(doc, at.as_ref().map(|each| each.id), part)?);
    }
    at
}

/// Each file in `folder` (one level) and its hash.
pub fn files_in(doc: &LoroDoc, folder: &str) -> BTreeMap<String, String> {
    let parent = match folder.is_empty() {
        true => None,
        false => match resolve(doc, folder) {
            Some(found) if found.dir => Some(found.id),
            _ => return BTreeMap::new(),
        },
    };
    let prefix = if folder.is_empty() { String::new() } else { format!("{folder}/") };
    children(doc, parent)
        .into_iter()
        .filter(|each| !each.dir)
        .map(|each| (format!("{prefix}{}", each.name), each.hash))
        .collect()
}

fn mime_of(name: &str) -> &'static str {
    match name.rsplit_once('.').map(|(_, ext)| ext.to_ascii_lowercase()).as_deref() {
        Some("wav") => "audio/wav",
        Some("mp3") => "audio/mpeg",
        Some("flac") => "audio/flac",
        Some("json") => "application/json",
        Some("md") => "text/markdown",
        Some("txt" | "kf" | "song" | "session" | "setlist" | "event" | "person" | "team" | "org") => "text/plain",
        _ => "application/octet-stream",
    }
}

/// `path` is now `size` bytes hashing to `hash`, if it was at `base` (its
/// hash as read; none: it must not be there yet). Folders on the way are
/// made. Edits `doc`; the caller commits it.
///
/// # Errors
///
/// [`Conflict`]: the file isn't at `base`. A path into the Trash, or
/// through a file, is a conflict with nothing there.
pub fn put_file(doc: &LoroDoc, path: &str, size: u64, hash: &str, base: Option<&str>, now_ms: i64) -> Result<(), Conflict> {
    let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    let Some((name, folders)) = parts.split_last() else {
        return Err(Conflict { now: None });
    };
    if folders.first() == Some(&TRASH) {
        return Err(Conflict { now: None });
    }
    // Checked before anything is made: a refused write changes nothing.
    let now = resolve(doc, path);
    let at = now.as_ref().filter(|found| !found.dir).map(|found| found.hash.clone());
    if now.as_ref().is_some_and(|found| found.dir) || at.as_deref() != base {
        return Err(Conflict { now: at });
    }
    let t = tree(doc);
    let failed = |_| Conflict { now: None };
    let mut parent = None;
    for folder in folders {
        parent = Some(match lookup(doc, parent, folder) {
            Some(found) if found.dir => found.id,
            Some(_) => return Err(Conflict { now: None }),
            None => {
                let id = t.create(parent_id(parent)).map_err(failed)?;
                let m = t.get_meta(id).map_err(failed)?;
                m.insert("name", *folder).map_err(failed)?;
                m.insert("kind", "dir").map_err(failed)?;
                m.insert("mtime", now_ms).map_err(failed)?;
                id
            }
        });
    }
    let id = match now {
        Some(found) => found.id,
        None => {
            let id = t.create(parent_id(parent)).map_err(failed)?;
            let m = t.get_meta(id).map_err(failed)?;
            m.insert("name", *name).map_err(failed)?;
            m.insert("kind", "file").map_err(failed)?;
            m.insert("mime", mime_of(name)).map_err(failed)?;
            id
        }
    };
    let m = t.get_meta(id).map_err(failed)?;
    m.insert("size", i64::try_from(size).unwrap_or(i64::MAX)).map_err(failed)?;
    m.insert("hash", hash).map_err(failed)?;
    m.insert("mtime", now_ms).map_err(failed)?;
    Ok(())
}

/// The content hash Drive keeps a file under: BLAKE3, hex.
pub fn hash_of(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

/// What changed in a folder between two of its listings ([`files_in`]):
/// each path changed or new with its hash, and each gone.
pub fn changed(before: &BTreeMap<String, String>, after: &BTreeMap<String, String>) -> Vec<(String, Option<String>)> {
    let changed = after
        .iter()
        .filter(|(path, hash)| before.get(*path) != Some(*hash))
        .map(|(path, hash)| (path.clone(), Some(hash.clone())));
    let gone = before
        .keys()
        .filter(|path| !after.contains_key(*path))
        .map(|path| (path.clone(), None));
    changed.chain(gone).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_write_makes_its_folders_and_reads_back() {
        let doc = LoroDoc::new();
        put_file(&doc, "Studio/Songs/A/A.session", 3, "h1", None, 1).unwrap();
        let found = resolve(&doc, "Studio/Songs/A/A.session").unwrap();
        assert_eq!((found.size, found.hash.as_str(), found.dir), (3, "h1", false));
        assert!(resolve(&doc, "Studio/Songs").unwrap().dir);
        assert_eq!(
            files_in(&doc, "Studio/Songs/A").into_iter().collect::<Vec<_>>(),
            [("Studio/Songs/A/A.session".to_owned(), "h1".to_owned())]
        );
        put_file(&doc, "Studio/Songs/A/A.session", 4, "h2", Some("h1"), 2).unwrap();
        assert_eq!(resolve(&doc, "Studio/Songs/A/A.session").unwrap().hash, "h2");
        assert_eq!(
            children(&doc, resolve(&doc, "Studio/Songs/A").map(|a| a.id)).len(),
            1,
            "the same file, not a second"
        );
    }

    #[test]
    fn a_write_over_another_version_is_refused_and_changes_nothing() {
        let doc = LoroDoc::new();
        put_file(&doc, "Studio/a.setlist", 1, "mine", None, 1).unwrap();
        assert_eq!(
            put_file(&doc, "Studio/a.setlist", 1, "x", Some("stale"), 2),
            Err(Conflict { now: Some("mine".into()) })
        );
        assert_eq!(
            put_file(&doc, "Studio/a.setlist", 1, "x", None, 2),
            Err(Conflict { now: Some("mine".into()) }),
            "it's there already"
        );
        assert_eq!(
            put_file(&doc, "Studio/b.setlist", 1, "x", Some("h"), 2),
            Err(Conflict { now: None }),
            "it isn't there"
        );
        assert_eq!(put_file(&doc, "Trash/a", 1, "x", None, 2), Err(Conflict { now: None }));
        assert_eq!(resolve(&doc, "Studio/a.setlist").unwrap().hash, "mine");
        assert!(resolve(&doc, "Studio/b.setlist").is_none());
    }

    #[test]
    fn two_copies_crossing_keep_one_version_and_tell_the_other() {
        let (a, b) = (LoroDoc::new(), LoroDoc::new());
        put_file(&a, "S/x", 1, "v1", None, 1).unwrap();
        b.import(&a.export(loro::ExportMode::all_updates()).unwrap()).unwrap();
        let before = files_in(&b, "S");
        // Each writes over v1 in its own copy; both are allowed there.
        put_file(&a, "S/x", 1, "from-a", Some("v1"), 2).unwrap();
        put_file(&b, "S/x", 1, "from-b", Some("v1"), 3).unwrap();
        a.import(&b.export(loro::ExportMode::all_updates()).unwrap()).unwrap();
        b.import(&a.export(loro::ExportMode::all_updates()).unwrap()).unwrap();
        let (kept_a, kept_b) = (resolve(&a, "S/x").unwrap().hash, resolve(&b, "S/x").unwrap().hash);
        assert_eq!(kept_a, kept_b, "both copies agree on one version");
        assert_eq!(changed(&before, &files_in(&b, "S")), [("S/x".to_owned(), Some(kept_b))]);
    }

    #[test]
    fn drives_hash_is_blake3() {
        assert_eq!(hash_of(b""), "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262");
    }
}
