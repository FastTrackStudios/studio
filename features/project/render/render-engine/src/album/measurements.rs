//! Local meter readings only. A cache hit never authorizes audio playback or export.
use render::AlbumReport;
use std::io::Write as _;
use std::path::{Path, PathBuf};

pub type Lookup = Box<dyn Fn() -> Option<PathBuf> + Send>;

pub fn directory(folder: &Path, plan: &[u8]) -> PathBuf {
    folder.join("album-levels").join(blake3::hash(plan).to_hex().as_str())
}

pub fn location(folder: &Path, plan: &[u8], songs: impl IntoIterator<Item = Option<[u8; 32]>>) -> Option<PathBuf> {
    let mut hash = blake3::Hasher::new();
    hash.update(b"album-measurements-v1");
    hash.update(blake3::hash(plan).as_bytes());
    for key in songs {
        hash.update(&key?);
    }
    Some(directory(folder, plan).join(hash.finalize().to_hex().as_str()))
}

pub fn read(path: &Path) -> Option<AlbumReport> {
    let bytes = std::fs::read(path).ok()?;
    let report: AlbumReport = serde_json::from_slice(&bytes).ok()?;
    (!report.stale && !report.preparing && report.error.is_none() && !report.measured.is_empty()).then_some(report)
}

pub(super) fn save(path: &Path, report: &AlbumReport) -> Option<()> {
    let dir = path.parent()?;
    std::fs::create_dir_all(dir).ok()?;
    let mut out = tempfile::NamedTempFile::new_in(dir).ok()?;
    out.write_all(&serde_json::to_vec(report).ok()?).ok()?;
    out.persist(path).ok()?;
    Some(())
}

#[test]
fn readings_follow_order_content_and_plan() {
    let path = |plan: &[u8], a, b| location(Path::new("/cache"), plan, [a, b]);
    let (a, b) = (Some([1; 32]), Some([2; 32]));
    assert_ne!(path(b"one", a, b), path(b"two", a, b));
    assert_ne!(path(b"one", a, b), path(b"one", b, a));
    assert_ne!(path(b"one", a, b), path(b"one", a, a));
    assert_eq!(path(b"one", a, None), None);
}
