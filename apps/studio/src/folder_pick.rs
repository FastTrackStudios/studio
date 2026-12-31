//! A folder chosen inside the window: where to look for a song's missing
//! media, or where an imported song's own folder is made (its first save).
//! Drawn by the window itself, so it is there on a machine with no file
//! dialog of its own, and on a stage computer driven by touch.

use std::path::{Path, PathBuf};

use dioxus::prelude::*;
use project_import::ImportSource;
use window_parts::{Button, Dialog, Field, Item, Tone, look};

use crate::screen::Screen;

/// It's used on a stage computer by touch too: a finger's height.
const TALL: &str = "height:36px;";

/// What the folder is for.
#[derive(Debug, Clone, PartialEq)]
pub enum For {
    /// Choose a saved song or import another program's project.
    OpenProject,
    /// Another copy of the song open, to bring in what was done in it.
    Copy,
    /// A render destination, returned to the open export sheet.
    Masters(EventHandler<PathBuf>),
    Recovery(EventHandler<PathBuf>),
    BassPresets(EventHandler<PathBuf>),
    /// A collected song or set: its folder, or its `.zip`.
    Package(EventHandler<PathBuf>),
    /// Kept among the browser's folders.
    Browser(EventHandler<PathBuf>),
    /// The song's missing files are looked for in it.
    MissingMedia,
    /// The song is saved in a new folder of this name, made in it.
    FirstSave {
        name: String,
    },
    /// A new song is made in a new folder of this name, made in it: `why`
    /// it can't be in the songs' folder.
    NewSong {
        name: String,
        why: String,
    },
}

impl For {
    /// The song's name, for one that gets a folder.
    fn name(&self) -> Option<&str> {
        match self {
            For::FirstSave { name } | For::NewSong { name, .. } => Some(name),
            For::OpenProject
            | For::Copy
            | For::Masters(_)
            | For::Recovery(_)
            | For::BassPresets(_)
            | For::Package(_)
            | For::Browser(_)
            | For::MissingMedia => None,
        }
    }

    fn call_it(&mut self, called: String) {
        if let For::FirstSave { name } | For::NewSong { name, .. } = self {
            *name = called;
        }
    }
}

/// The chooser as it stands: what it's for, and the folder it's in.
#[derive(Debug, Clone, PartialEq)]
pub struct Pick {
    pub what: For,
    pub at: PathBuf,
}

impl Pick {
    /// The folder pressing its button takes: the one it's in, or the song's
    /// new one there. None while the song has no name a folder can have.
    #[must_use]
    pub fn takes(&self) -> Option<PathBuf> {
        match &self.what {
            For::OpenProject => opens(&self.at).then(|| self.at.clone()),
            For::Package(_) => self.at.join(package::MANIFEST).is_file().then(|| self.at.clone()),
            For::Copy => is_a_song(&self.at).then(|| self.at.clone()),
            For::MissingMedia | For::Browser(_) | For::BassPresets(_) | For::Masters(_) | For::Recovery(_) => Some(self.at.clone()),
            For::FirstSave { name } | For::NewSong { name, .. } => {
                let name = name.trim();
                let sound = !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\']);
                sound.then(|| self.at.join(name))
            }
        }
    }

    /// Whether the song's new folder would land on one already there.
    fn is_taken(&self) -> bool {
        self.what.name().is_some() && self.takes().is_some_and(|folder| folder.exists())
    }
}

/// Whether `path` is a song Open takes: a `.session`, or another program's
/// project (one that is a folder, a Logic project, too).
fn opens(path: &Path) -> bool {
    ImportSource::at(path).is_some() || path.is_file() && path.extension().is_some_and(|ending| ending.eq_ignore_ascii_case("session"))
}

/// Whether `folder` holds a song.
fn is_a_song(folder: &Path) -> bool {
    projects_in(folder)
        .iter()
        .any(|file| file.extension().is_some_and(|e| e.eq_ignore_ascii_case("session")))
}

pub(crate) fn projects_in(dir: &Path) -> Vec<PathBuf> {
    files_in(dir, opens)
}

fn zip_file(path: &Path) -> bool {
    path.is_file() && path.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip"))
}

/// The files in `dir` that are `wanted`, by name; hidden ones left out.
fn files_in(dir: &Path, wanted: fn(&Path) -> bool) -> Vec<PathBuf> {
    let Ok(read) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut files: Vec<_> = read
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|path| wanted(path) && path.file_name().and_then(|n| n.to_str()).is_some_and(|n| !n.starts_with('.')))
        .collect();
    files.sort_by_cached_key(|path| path.to_string_lossy().to_lowercase());
    files
}

/// The folders in `dir`, by name; hidden ones left out.
#[must_use]
pub fn folders_in(dir: &Path) -> Vec<String> {
    let Ok(read) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut names: Vec<String> = read
        .filter_map(Result::ok)
        // A Logic project is a folder nobody looks in.
        .filter(|entry| entry.path().is_dir() && ImportSource::at(&entry.path()).is_none())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| !name.starts_with('.'))
        .collect();
    names.sort_by_key(|name| name.to_lowercase());
    names
}

/// The chooser, over the window while it's open.
#[component]
pub fn FolderPickHere() -> Element {
    let screen: Screen = use_context();
    let picking = screen.picking;
    // What was typed in the path and isn't on this computer.
    let mut unknown = use_signal(|| None::<String>);
    // The disk read as the folder changes, not on every render.
    let listed = use_memo(move || picking().map(|pick| folders_in(&pick.at)).unwrap_or_default());
    let projects = use_memo(move || match picking() {
        Some(Pick {
            what: For::OpenProject,
            at,
        }) => projects_in(&at),
        Some(Pick { what: For::Package(_), at }) => files_in(&at, zip_file),
        _ => Vec::new(),
    });
    // Its keys back to the window when it goes.
    let window_keys: Option<components::WindowKeys> = try_use_context();
    let Some(pick) = picking() else { return rsx! {} };
    let close = move || {
        let mut picking = picking;
        picking.set(None);
        if let Some(components::WindowKeys(back)) = window_keys {
            back.call(());
        }
    };
    let mut go = move |at: PathBuf| {
        let mut picking = picking;
        unknown.set(None);
        if let Some(pick) = picking.write().as_mut() {
            pick.at = at;
        }
    };
    let (title, button) = match pick.what {
        For::OpenProject => ("Open Session or DAW project", "Open"),
        For::Copy => ("The copy of this song to bring in", "Look at it"),
        For::BassPresets(_) => ("Bass Channel folder", "Open folder"),
        For::Browser(_) => ("A folder for the browser", "Add folder"),
        For::Recovery(_) => ("Save a copy elsewhere", "Save a copy"),
        For::Package(_) => ("Bring in songs from", "Bring in"),
        For::Masters(_) => ("Output folder", "Use folder"),
        For::MissingMedia => ("Find the missing files in", "Look here"),
        For::FirstSave { .. } => ("Save the song in", "Save"),
        For::NewSong { .. } => ("Make the new song in", "Make"),
    };
    let taken = pick.is_taken();
    let ready = pick.takes().is_some() && !taken;
    let confirm = {
        let screen = screen.clone();
        let pick = pick.clone();
        move || {
            if ready && let Some(folder) = pick.takes() {
                close();
                screen.folder_picked(&pick.what, &folder);
            }
        }
    };
    let opening = matches!(pick.what, For::OpenProject);
    let chosen = screen.clone();
    let opened = screen.clone();
    let songs = screen
        .platform
        .home
        .as_ref()
        .map(|home| home.songs.clone())
        .filter(|at| at.is_dir());
    let (entering, naming) = (confirm.clone(), confirm.clone());
    let up = pick.at.parent().map(Path::to_path_buf);
    let at = pick.at.display().to_string();
    let entered = pick.at.clone();
    rsx! {
        Dialog {
            title,
            width: 560,
            // Over the dialog that asks for a folder (the masters', the missing files').
            over: 910,
            onclose: move |()| close(),
            onoutside: move |()| close(),
            // Typed here, a key is the field's, never the window's (space
            // would play); Enter takes the folder.
            onkey: move |event: KeyboardEvent| if event.key() == Key::Named(NamedKey::Enter) { entering() },
            "data-testid": "folder-pick",
            // Its Escape, not that of a window it was opened from.
            crate::dialogs::Escape { close: move |()| close() }
            if let For::NewSong { why, .. } = &pick.what {
                div { class: "fts-w-note", "data-testid": "folder-why", style: "flex:none; overflow-wrap:anywhere;", "{why}" }
            }
            div { style: "flex:none; display:flex; align-items:center; gap:8px;",
                if let Some(up) = up {
                    Button { "data-testid": "folder-up", title: "The folder above", aria_label: "The folder above", style: "{TALL} width:36px; padding:0;", onpress: move |()| go(up.clone()),
                        svg { width: "16", height: "16", view_box: "0 0 16 16", style: "width:16px; height:16px; pointer-events:none;",
                            path { d: "M8 13V3M3.5 7.5L8 3l4.5 4.5", fill: "none", stroke: "currentColor", stroke_width: "1.6", stroke_linecap: "round", stroke_linejoin: "round" }
                        }
                    }
                }
                if opening && let Some(songs) = songs {
                    Button { style: TALL, onpress: move |()| go(songs.clone()), "Songs" }
                }
                PathField {
                    at,
                    opening,
                    unknown,
                    ongo: move |typed: PathBuf| go(typed),
                    onopen: move |typed: PathBuf| {
                        close();
                        opened.folder_picked(&For::OpenProject, &typed);
                    },
                }
            }
            div { class: "fts-w-list well", style: "flex:none; height:320px;",
                for file in projects() {
                    {
                        let label = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
                        let screen = chosen.clone();
                        let what = pick.what.clone();
                        rsx! {
                            Item {
                                key: "{label}",
                                "data-project": "{label}",
                                style: TALL,
                                onpress: move |()| {
                                    close();
                                    screen.folder_picked(&what, &file);
                                },
                                svg { width: "16", height: "16", view_box: "0 0 16 16", style: "width:16px; height:16px; flex:none; pointer-events:none;",
                                    path { d: "M2 8h1.5M5 5.5v5M8 3v10M11 5.5v5M12.5 8H14", fill: "none", stroke: look::LIT, stroke_width: "1.5", stroke_linecap: "round" }
                                }
                                span { class: "fts-w-item-name", "{label}" }
                            }
                        }
                    }
                }
                for name in listed() {
                    {
                        let into = entered.join(&name);
                        rsx! {
                            Item { key: "{name}", "data-folder": "{name}", style: TALL, onpress: move |()| go(into.clone()),
                                svg { width: "16", height: "16", view_box: "0 0 16 16", style: "width:16px; height:16px; flex:none; pointer-events:none;",
                                    path { d: "M1.8 4.2c0-.6.4-1 1-1h3.4l1.5 1.6h5.5c.6 0 1 .4 1 1v6c0 .6-.4 1-1 1H2.8c-.6 0-1-.4-1-1z", fill: "none", stroke: look::SECOND, stroke_width: "1.3", stroke_linejoin: "round" }
                                }
                                span { class: "fts-w-item-name", "{name}" }
                            }
                        }
                    }
                }
            }
            div { class: "fts-w-foot",
                if let Some(name) = pick.what.name() {
                    Field {
                        value: name.to_owned(),
                        "data-testid": "folder-name",
                        title: "The song's name",
                        style: "{TALL} flex:1 1 0;",
                        oninput: move |typed| {
                            let mut picking = picking;
                            if let Some(pick) = picking.write().as_mut() {
                                pick.what.call_it(typed);
                            }
                        },
                        onenter: move |()| naming(),
                    }
                }
                if taken {
                    span { class: "fts-w-warn", style: "flex:none;", "Already there" }
                }
                if pick.what.name().is_none() {
                    div {
                        class: "fts-w-warn",
                        "data-testid": "folder-unknown",
                        style: "flex:1 1 0; min-width:0; overflow:hidden; text-overflow:ellipsis; white-space:nowrap;",
                        if let Some(path) = unknown() {
                            "Not found: {path}"
                        }
                    }
                }
                Button { "data-testid": "folder-cancel", style: TALL, onpress: move |()| close(), "Cancel" }
                Button { "data-testid": "folder-take", style: TALL, tone: Tone::Main, disabled: !ready, onpress: move |()| confirm(), "{button}" }
            }
        }
    }
}

/// What a path typed or pasted in the chooser asks for.
#[derive(Debug, Clone, PartialEq)]
enum Typed {
    /// Look in this folder.
    Go(PathBuf),
    /// Open this project (only where one is chosen).
    Open(PathBuf),
    /// Nothing of that name here.
    Unknown(String),
}

impl Typed {
    fn of(words: &str, opening: bool) -> Option<Typed> {
        let path = Path::new(words.trim());
        Some(match () {
            () if words.trim().is_empty() => return None,
            () if opening && opens(path) => Typed::Open(path.to_path_buf()),
            () if path.is_dir() => Typed::Go(path.to_path_buf()),
            () => Typed::Unknown(path.display().to_string()),
        })
    }
}

/// The folder it's in, typed or pasted: Enter goes there, or opens the
/// project it names. Where a project is chosen the keys start here.
#[component]
fn PathField(
    at: String,
    opening: bool,
    mut unknown: Signal<Option<String>>,
    ongo: EventHandler<PathBuf>,
    onopen: EventHandler<PathBuf>,
) -> Element {
    let mut typed = use_signal(|| None::<String>);
    let shown = typed().unwrap_or(at);
    let mut take = move |enter: bool| {
        let asked = typed.peek().as_deref().and_then(|words| Typed::of(words, opening));
        typed.set(None);
        match asked {
            None => {}
            Some(Typed::Open(path)) if enter => onopen.call(path),
            Some(Typed::Go(path) | Typed::Open(path)) => ongo.call(path),
            Some(Typed::Unknown(path)) => unknown.set(Some(path)),
        }
    };
    rsx! {
        input {
            "data-testid": "folder-path",
            r#type: "text",
            value: "{shown}",
            title: "The folder: type or paste a path",
            class: "fts-w-field",
            style: "{TALL} flex:1 1 0;",
            onmounted: move |event: MountedEvent| async move {
                if opening {
                    // A host that can't focus leaves its keys to the first click.
                    let _ = event.set_focus(true).await;
                }
            },
            oninput: move |event| typed.set(Some(event.value())),
            onkeydown: move |event: KeyboardEvent| {
                if event.key() == Key::Named(NamedKey::Enter) && typed.peek().is_some() {
                    event.stop_propagation();
                    take(true);
                }
            },
            onblur: move |_| take(false),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typed_path_goes_to_its_folder_opens_its_project_or_is_said_to_be_unknown() {
        let root = tempfile::tempdir().unwrap();
        let song = root.path().join("shore/Mix");
        std::fs::create_dir_all(&song).unwrap();
        let (file, notes) = (song.join("shore.session"), song.join("notes.txt"));
        std::fs::write(&file, "").unwrap();
        std::fs::write(&notes, "").unwrap();
        let typed = |path: &Path, opening| Typed::of(&format!(" {} ", path.display()), opening);
        assert_eq!(typed(&song, true), Some(Typed::Go(song.clone())));
        assert_eq!(typed(&file, true), Some(Typed::Open(file.clone())));
        let unknown = |path: &Path| Some(Typed::Unknown(path.display().to_string()));
        assert_eq!(typed(&file, false), unknown(&file), "choosing a folder");
        assert_eq!(typed(&notes, true), unknown(&notes));
        assert_eq!(typed(&song.join("Shor.session"), true), unknown(&song.join("Shor.session")));
        assert_eq!(Typed::of("  ", true), None);

        // Every program's project is there to open, a Logic one as one thing.
        let logic = song.join("shore.logicx");
        std::fs::create_dir(&logic).unwrap();
        for ending in ["RPP", "als", "ptx", "aaf", "dawproject"] {
            std::fs::write(song.join(format!("shore.{ending}")), "").unwrap();
        }
        assert_eq!(typed(&logic, true), Some(Typed::Open(logic.clone())));
        assert_eq!(folders_in(&song), Vec::<String>::new());
        let listed: Vec<String> = projects_in(&song)
            .iter()
            .map(|path| path.extension().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(listed, ["aaf", "als", "dawproject", "logicx", "ptx", "RPP", "session"]);
    }
}
