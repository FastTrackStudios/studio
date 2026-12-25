//! The chart out of Keyflow on a computer: a file through the system's save
//! dialog, which asks before it replaces one; and on paper: its pages as a
//! PDF, saved the same way and opened in the system's viewer, to print from
//! there. On a phone ([`Shared`]) both are iOS's share sheet's to do.

// A phone has no dialog and no viewer to run: what is only theirs isn't used there.
#![cfg_attr(target_os = "ios", allow(dead_code))]

use std::ffi::OsString;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use engraver::export::pdf::PdfSerializer;
use keyflow_pages::handout::{HandOut, Handed, Handing, file_name};

/// How many of a page's units are an inch: a screen's.
const PAGE_DPI: f32 = 96.0;

/// How long the system has to say it can't open a file. One that opens it
/// may answer only when the viewer is closed.
const OPENING: Duration = Duration::from_secs(3);

/// A dialog gone sooner than this wasn't closed by a person: it never opened.
const NEVER_OPENED: Duration = Duration::from_millis(300);

/// A phone's way: the file made whole in the app's temporary folder, then
/// handed to the system's share sheet (this), which prints it, saves it
/// where it's told or sends it.
pub struct Shared(pub fn(&Path));

impl Shared {
    fn hand(&self, name: String, bytes: impl FnOnce() -> Result<Vec<u8>, String> + Send + 'static) -> Handing {
        let Shared(share) = *self;
        let (tell, told) = futures_channel::oneshot::channel();
        std::thread::spawn(move || {
            let folder = std::env::temp_dir().join("shared");
            let made = std::fs::create_dir_all(&folder).map_err(|why| why.to_string());
            let path = made.and_then(|()| {
                put(
                    &Chosen {
                        path: folder.join(name),
                        asked_about: true,
                    },
                    &bytes()?,
                )
            });
            // The window gone before its answer: nothing to tell.
            let _ = tell.send(path);
        });
        Box::pin(async move {
            match told.await.unwrap_or_else(|_| Err("the writing stopped".to_owned())) {
                Ok(path) => {
                    share(&path);
                    Handed::Over
                }
                Err(why) => {
                    tracing::warn!(%why, "keyflow: the chart wasn't handed out");
                    Handed::Not(format!("Not shared: {why}"))
                }
            }
        })
    }
}

impl HandOut for Shared {
    fn print(&self, title: &str, pages: Vec<String>, _beside: &str) -> Handing {
        self.hand(file_name(title, "pdf"), move || pdf(&pages))
    }

    fn save(&self, name: &str, _kind: &str, bytes: &[u8], _beside: &str) -> Handing {
        let bytes = bytes.to_vec();
        self.hand(name.to_owned(), move || Ok(bytes))
    }
}

/// The system's save dialog, and its viewer.
#[cfg(not(target_os = "ios"))]
pub struct Files;

#[cfg(not(target_os = "ios"))]
impl HandOut for Files {
    fn print(&self, title: &str, pages: Vec<String>, beside: &str) -> Handing {
        let asked = ask(file_name(title, "pdf"), beside);
        Box::pin(async move {
            let chosen = match asked.await {
                Ok(chosen) => chosen,
                Err(why) => return Handed::Not(format!("Not printed: {why}")),
            };
            off_the_window("Not printed", move || {
                let path = put(&chosen, &pdf(&pages)?)?;
                Ok(match open(&path) {
                    Ok(()) => format!("{}, and opened to print", saved(&path)),
                    Err(why) => format!("It couldn't be opened to print: {why}. {}", saved(&path)),
                })
            })
            .await
        })
    }

    fn save(&self, name: &str, _kind: &str, bytes: &[u8], beside: &str) -> Handing {
        let asked = ask(name.to_owned(), beside);
        let bytes = bytes.to_vec();
        Box::pin(async move {
            let chosen = match asked.await {
                Ok(chosen) => chosen,
                Err(why) => return Handed::Not(format!("Not saved: {why}")),
            };
            off_the_window("Not saved", move || Ok(saved(&put(&chosen, &bytes)?))).await
        })
    }
}

/// Where the file at `path` is, short enough for the status line: its name
/// and its folder's.
fn saved(path: &Path) -> String {
    let folder = path.parent().and_then(Path::file_name);
    let within = folder.map(|folder| format!(" in {}", folder.to_string_lossy())).unwrap_or_default();
    format!("Saved as {}{within}", name_of(path))
}

fn name_of(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}

/// `work` on a thread of its own, the window going on meanwhile.
async fn off_the_window(not: &str, work: impl FnOnce() -> Result<String, String> + Send + 'static) -> Handed {
    let (tell, told) = futures_channel::oneshot::channel();
    // The window gone before its answer: nothing to tell.
    std::thread::spawn(move || tell.send(work()));
    match told.await.unwrap_or_else(|_| Err("the writing stopped".to_owned())) {
        Ok(words) => Handed::Done(words),
        Err(why) => {
            tracing::warn!(%why, "keyflow: the chart wasn't handed out");
            Handed::Not(format!("{not}: {why}"))
        }
    }
}

/// Where a file goes: the path the dialog gave, and whether that is what the
/// dialog asked about (a name typed without its ending gets one, and the
/// dialog never saw that one).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Chosen {
    path: PathBuf,
    asked_about: bool,
}

/// `path`, ending in `.extension`.
fn chosen(path: PathBuf, extension: &str) -> Chosen {
    if path.extension().is_some_and(|has| has.eq_ignore_ascii_case(extension)) {
        return Chosen { path, asked_about: true };
    }
    let mut whole: OsString = path.into_os_string();
    whole.push(".");
    whole.push(extension);
    Chosen {
        path: whole.into(),
        asked_about: false,
    }
}

/// Asks where `name` goes, starting in the folder of the chart at `beside`.
/// Opened at once, on the window's thread, where a Mac wants it. Nothing
/// chosen: why.
#[cfg(not(target_os = "ios"))]
fn ask(name: String, beside: &str) -> impl Future<Output = Result<Chosen, &'static str>> + 'static {
    let extension = Path::new(&name)
        .extension()
        .map(|end| end.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut dialog = rfd::AsyncFileDialog::new()
        .add_filter(extension.to_uppercase(), &[&extension])
        .set_file_name(name);
    if let Some(folder) = folder_of(beside).or_else(dirs::document_dir) {
        dialog = dialog.set_directory(folder);
    }
    let started = Instant::now();
    let asked = dialog.save_file();
    async move {
        match asked.await {
            Some(file) => Ok(chosen(file.path().to_path_buf(), &extension)),
            None => Err(nothing_chosen(started.elapsed())),
        }
    }
}

/// Why no file was chosen by a dialog gone after `open`: the dialog's own
/// library answers the same for one closed and one that couldn't be shown.
fn nothing_chosen(open: Duration) -> &'static str {
    if open < NEVER_OPENED {
        "the system's save dialog didn't open"
    } else {
        "no file was chosen"
    }
}

/// The folder the chart at `beside` is in, when there is one.
fn folder_of(beside: &str) -> Option<PathBuf> {
    let folder = std::path::absolute(beside).ok()?.parent()?.to_path_buf();
    folder.is_dir().then_some(folder)
}

/// Writes `bytes` where it was `chosen`. What's there is replaced only when
/// the dialog asked about it, and only once the new file is whole.
fn put(chosen: &Chosen, bytes: &[u8]) -> Result<PathBuf, String> {
    let Chosen { path, asked_about } = chosen;
    let written = if *asked_about && path.exists() {
        replace(path, bytes)
    } else {
        create(path, bytes)
    };
    match written {
        Ok(()) => Ok(path.clone()),
        Err(why) if why.kind() == io::ErrorKind::AlreadyExists => Err(format!("{} is there already", name_of(path))),
        Err(why) => Err(format!("{}: {why}", name_of(path))),
    }
}

/// A new file; refused when there's one.
fn create(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = std::fs::File::create_new(path)?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    if written.is_err() {
        // Ours, and only part of it: nothing is better.
        let _ = std::fs::remove_file(path);
    }
    written
}

/// The file at `path` replaced by one written beside it.
fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    // A link stays one: the file it names is replaced.
    let path = std::fs::canonicalize(path)?;
    let mut name = OsString::from(".");
    name.push(path.file_name().unwrap_or_default());
    name.push(format!(".{}.part", std::process::id()));
    let part = path.with_file_name(name);
    create(&part, bytes)?;
    let moved = std::fs::metadata(&path)
        .and_then(|had| std::fs::set_permissions(&part, had.permissions()))
        .and_then(|()| std::fs::rename(&part, &path));
    if moved.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    moved
}

/// The pages as a PDF, line for line what the window draws. Their letters are
/// outlines already, so it needs no font.
fn pdf(pages: &[String]) -> Result<Vec<u8>, String> {
    PdfSerializer::serialize_from_svg_at(pages, &[], PAGE_DPI).map_err(|why| why.to_string())
}

/// `path` opened in the system's viewer for it.
fn open(path: &Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let opener = "open";
    #[cfg(target_os = "windows")]
    let opener = "explorer";
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let opener = "xdg-open";
    open_with(opener, path)
}

/// `path` opened by the program `opener`, which has [`OPENING`] to fail.
fn open_with(opener: &str, path: &Path) -> Result<(), String> {
    let mut running = Command::new(opener)
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|why| format!("{opener}: {why}"))?;
    let (tell, told) = std::sync::mpsc::channel();
    // Waited for to its end, however long the viewer stays open.
    std::thread::spawn(move || tell.send(running.wait()));
    match told.recv_timeout(OPENING) {
        // Windows' explorer answers 1 when it has opened it.
        Ok(Ok(how)) if !how.success() && !cfg!(windows) => Err("nothing here opens a PDF".to_owned()),
        Ok(Err(why)) => Err(why.to_string()),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    use keyflow_pages::handout::paper;

    use super::{Chosen, chosen, folder_of, nothing_chosen, open_with, pdf, put, saved};

    /// The pages a PDF says it has, and the first one's size in points.
    fn read(bytes: &[u8]) -> (usize, Vec<f32>) {
        let document = lopdf::Document::load_mem(bytes).expect("a PDF");
        let pages = document.get_pages();
        let first = document.get_dictionary(pages[&1]).expect("a page");
        let size = first.get(b"MediaBox").and_then(lopdf::Object::as_array).expect("its size");
        (pages.len(), size.iter().map(|side| side.as_float().expect("a number")).collect())
    }

    #[test]
    fn a_pdf_has_the_charts_pages_on_a4() {
        for bars in [1, 40] {
            let music = "G D Em C\n".repeat(bars);
            let pages = paper(&format!("Paper Boats\n#G 97bpm 4/4\n\nVS {}\n{music}", bars * 4)).expect("it reads");
            assert_eq!(pages.len() > 1, bars > 1);
            let bytes = pdf(&pages).expect("a PDF");
            assert!(bytes.starts_with(b"%PDF"));
            if let Some(folder) = std::env::var_os("KEYFLOW_PDF") {
                std::fs::write(Path::new(&folder).join(format!("{bars}.pdf")), &bytes).expect("kept to look at");
            }
            let (count, size) = read(&bytes);
            assert_eq!(count, pages.len());
            assert!((size[2] - 595.0).abs() < 1.0 && (size[3] - 842.0).abs() < 1.0, "{size:?}");
        }
        assert!(pdf(&[]).is_err());
    }

    #[test]
    fn a_phone_shares_the_file_made_whole() {
        use std::sync::Mutex;

        use keyflow_pages::handout::{HandOut as _, Handed};

        static SHARED: Mutex<Vec<(String, Vec<u8>)>> = Mutex::new(Vec::new());
        let sheet = super::Shared(|path| {
            let name = path.file_name().expect("a name").to_string_lossy().into_owned();
            SHARED.lock().expect("one test").push((name, std::fs::read(path).expect("there")));
        });
        for bytes in [b"one".as_slice(), b"two"] {
            assert_eq!(
                futures_executor::block_on(sheet.save("Shared Boats.kf", "", bytes, "")),
                Handed::Over
            );
        }
        let pages = paper("Paper Boats\n#G 97bpm 4/4\n\nVS 4\nG D Em C\n").expect("it reads");
        assert_eq!(futures_executor::block_on(sheet.print("Paper Boats", pages, "")), Handed::Over);
        let shared = SHARED.lock().expect("one test");
        assert_eq!(shared[1], ("Shared Boats.kf".to_owned(), b"two".to_vec()), "the last one's, whole");
        assert!(shared[2].0.ends_with(".pdf") && shared[2].1.starts_with(b"%PDF"));
    }

    #[test]
    fn a_name_typed_without_its_ending_gets_one() {
        let named = |name: &str| chosen(PathBuf::from(name), "mid");
        assert_eq!(
            named("/a/Boats.mid"),
            Chosen {
                path: "/a/Boats.mid".into(),
                asked_about: true
            }
        );
        assert_eq!(
            named("/a/Boats.MID"),
            Chosen {
                path: "/a/Boats.MID".into(),
                asked_about: true
            }
        );
        assert_eq!(
            named("/a/Boats 2.5"),
            Chosen {
                path: "/a/Boats 2.5.mid".into(),
                asked_about: false
            }
        );
    }

    #[test]
    fn a_file_there_is_replaced_only_when_the_dialog_asked() {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("Boats.kf");
        let to = |asked_about| Chosen {
            path: path.clone(),
            asked_about,
        };
        assert_eq!(put(&to(false), b"one"), Ok(path.clone()));
        let refused = put(&to(false), b"two").expect_err("it's there");
        assert_eq!(refused, "Boats.kf is there already");
        assert_eq!(std::fs::read(&path).expect("there"), b"one");
        assert_eq!(put(&to(true), b"three"), Ok(path.clone()));
        assert_eq!(std::fs::read(&path).expect("there"), b"three");
        assert_eq!(
            std::fs::read_dir(folder.path()).expect("a folder").count(),
            1,
            "nothing left beside it"
        );
        let nowhere = Chosen {
            path: folder.path().join("no/Boats.kf"),
            asked_about: true,
        };
        assert!(put(&nowhere, b"one").is_err());
    }

    #[test]
    fn a_dialog_that_never_opened_isnt_a_person_closing_it() {
        assert_eq!(nothing_chosen(Duration::from_millis(5)), "the system's save dialog didn't open");
        assert_eq!(nothing_chosen(Duration::from_secs(2)), "no file was chosen");
    }

    #[test]
    fn where_its_saved_fits_the_status_line() {
        assert_eq!(saved(Path::new("/a/long/way/charts/Boats.pdf")), "Saved as Boats.pdf in charts");
        assert_eq!(saved(Path::new("/Boats.pdf")), "Saved as Boats.pdf");
    }

    #[test]
    fn the_dialog_starts_where_the_chart_is() {
        let folder = tempfile::tempdir().expect("a folder");
        let chart = folder.path().join("Boats.kf");
        assert_eq!(folder_of(&chart.display().to_string()).as_deref(), Some(folder.path()));
        assert_eq!(folder_of(""), None);
        assert_eq!(folder_of("/no such folder/Boats.kf"), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_viewer_that_isnt_there_or_fails_is_said() {
        assert!(open_with("no-such-viewer", Path::new("a.pdf")).is_err());
        assert!(open_with("false", Path::new("a.pdf")).is_err());
        assert!(open_with("true", Path::new("a.pdf")).is_ok());
    }
}
