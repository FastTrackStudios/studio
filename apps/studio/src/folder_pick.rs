//! A folder chosen inside the window: where to look for a song's missing
//! media, or where an imported song's own folder is made (its first save).
//! Drawn by the window itself, so it is there on a machine with no file
//! dialog of its own, and on a stage computer driven by touch.

use std::path::{Path, PathBuf};

use dioxus::prelude::*;

use crate::screen::Screen;

const INK: &str = "#e4e4e7";
const FAINT: &str = "#a1a1aa";
const GROUND: &str = "#18181b";
const PANEL: &str = "#111113";
const RIM: &str = "#2e2e33";
const ACCENT: &str = "#3b82f6";

/// What the folder is for.
#[derive(Debug, Clone, PartialEq)]
pub enum For {
    /// Choose a saved song or import an existing REAPER project.
    OpenProject,
    /// A render destination, returned to the open export sheet.
    Masters(EventHandler<PathBuf>),
    Recovery(EventHandler<PathBuf>),
    BassPresets(EventHandler<PathBuf>),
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
            For::OpenProject | For::Masters(_) | For::Recovery(_) | For::BassPresets(_) | For::MissingMedia => None,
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
            For::OpenProject => (project_file(&self.at) && self.at.is_file()).then(|| self.at.clone()),
            For::MissingMedia | For::BassPresets(_) | For::Masters(_) | For::Recovery(_) => Some(self.at.clone()),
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

fn project_file(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("rpp") || e.eq_ignore_ascii_case("session"))
}

pub(crate) fn projects_in(dir: &Path) -> Vec<PathBuf> {
    let Ok(read) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut files: Vec<_> = read
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|path| {
            project_file(path) && path.is_file() && path.file_name().and_then(|n| n.to_str()).is_some_and(|n| !n.starts_with('.'))
        })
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
        .filter(|entry| entry.path().is_dir())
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
        For::OpenProject => ("Open Session or REAPER project", "Open"),
        For::BassPresets(_) => ("Bass Channel folder", "Open folder"),
        For::Recovery(_) => ("Save a copy elsewhere", "Save a copy"),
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
    let entering = confirm.clone();
    let up = pick.at.parent().map(Path::to_path_buf);
    let at = pick.at.display().to_string();
    let entered = pick.at.clone();
    let button_ground = if ready { ACCENT } else { RIM };
    rsx! {
        div {
            "data-testid": "folder-pick",
            style: "position:absolute; inset:0; z-index:60; display:flex; align-items:center; justify-content:center; background:rgba(0,0,0,0.55);",
            onclick: move |_| close(),
            components::OnTop { on_close: move |()| close() }
            div {
                style: "width:560px; max-width:94%; height:520px; max-height:90%; display:flex; flex-direction:column; border:1px solid {RIM}; \
                        border-radius:12px; background:{GROUND}; color:{INK}; overflow:hidden;",
                tabindex: "0",
                onmounted: move |event: MountedEvent| async move {
                    if !opening {
                        // A host that can't focus leaves its keys to the first click.
                        let _ = event.set_focus(true).await;
                    }
                },
                onclick: move |event| event.stop_propagation(),
                // Typed here, a key is the field's, never the window's
                // (space would play); Escape closes, Enter takes the folder.
                onkeydown: move |event: KeyboardEvent| {
                    event.stop_propagation();
                    match event.key() {
                        Key::Named(NamedKey::Escape) => close(),
                        Key::Named(NamedKey::Enter) => entering(),
                        _ => {}
                    }
                },
                div { style: "flex:0 0 auto; padding:14px 16px 8px; font-size:15px; font-weight:600;", "{title}" }
                if let For::NewSong { why, .. } = &pick.what {
                    div { "data-testid": "folder-why", style: "flex:0 0 auto; padding:0 16px 10px; font-size:13px; color:{FAINT}; overflow-wrap:anywhere;", "{why}" }
                }
                div { style: "flex:0 0 auto; display:flex; align-items:center; gap:8px; padding:0 16px 10px;",
                    if let Some(up) = up {
                        div {
                            "data-testid": "folder-up",
                            title: "The folder above",
                            style: "flex:0 0 auto; width:36px; height:36px; display:flex; align-items:center; justify-content:center; border-radius:8px; background:{RIM}; cursor:pointer;",
                            onclick: move |_| go(up.clone()),
                            svg { width: "16", height: "16", view_box: "0 0 16 16", style: "width:16px; height:16px;",
                                path { d: "M8 13V3M3.5 7.5L8 3l4.5 4.5", fill: "none", stroke: INK, stroke_width: "1.6", stroke_linecap: "round", stroke_linejoin: "round" }
                            }
                        }
                    }
                    if opening && let Some(songs) = songs {
                        button { style:"background:{RIM};color:{INK};padding:8px;cursor:pointer;", onclick:move |_|go(songs.clone()),"Songs" }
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
                div { style: "flex:1 1 0; min-height:0; overflow-y:auto; border-top:1px solid {RIM}; border-bottom:1px solid {RIM}; background:{PANEL};",
                    for file in projects() {
                        {
                            let label=file.file_name().unwrap_or_default().to_string_lossy().into_owned();
                            let screen=chosen.clone();
                            rsx! {
                                button {
                                    key: "{label}",
                                    style:"display:block;width:100%;text-align:left;min-height:36px;padding:0 16px;background:{PANEL};color:#93c5fd;cursor:pointer;",
                                    onclick:move |_| {
                                        close();
                                        screen.folder_picked(&For::OpenProject,&file);
                                    },
                                    "{label}"
                                }
                            }
                        }
                    }
                    for name in listed() {
                        {
                            let into = entered.join(&name);
                            rsx! {
                                div {
                                    key: "{name}",
                                    "data-folder": "{name}",
                                    style: "min-height:36px; display:flex; align-items:center; gap:10px; padding:0 16px; font-size:13px; cursor:pointer;",
                                    onclick: move |_| go(into.clone()),
                                    svg { width: "16", height: "16", view_box: "0 0 16 16", style: "width:16px; height:16px; flex:0 0 auto;",
                                        path { d: "M1.8 4.2c0-.6.4-1 1-1h3.4l1.5 1.6h5.5c.6 0 1 .4 1 1v6c0 .6-.4 1-1 1H2.8c-.6 0-1-.4-1-1z", fill: "none", stroke: FAINT, stroke_width: "1.3", stroke_linejoin: "round" }
                                    }
                                    span { style: "overflow:hidden; text-overflow:ellipsis; white-space:nowrap;", "{name}" }
                                }
                            }
                        }
                    }
                }
                div { style: "flex:0 0 auto; display:flex; align-items:center; gap:8px; padding:12px 16px;",
                    if let Some(name) = pick.what.name() {
                        input {
                            "data-testid": "folder-name",
                            r#type: "text",
                            value: "{name}",
                            title: "The song's name",
                            style: "flex:1 1 0; min-width:0; height:36px; padding:0 10px; border:1px solid {RIM}; border-radius:8px; background:{PANEL}; color:{INK}; font-size:13px;",
                            oninput: move |event| {
                                let mut picking = picking;
                                if let Some(pick) = picking.write().as_mut() {
                                    pick.what.call_it(event.value());
                                }
                            },
                        }
                    }
                    if taken {
                        span { style: "flex:0 0 auto; font-size:12px; color:#f59e0b;", "Already there" }
                    }
                    if pick.what.name().is_none() {
                        div {
                            "data-testid": "folder-unknown",
                            style: "flex:1 1 0; min-width:0; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; font-size:12px; color:#f59e0b;",
                            if let Some(path) = unknown() {
                                "Not found: {path}"
                            }
                        }
                    }
                    div {
                        "data-testid": "folder-cancel",
                        style: "flex:0 0 auto; height:36px; padding:0 16px; display:flex; align-items:center; border-radius:8px; background:{RIM}; font-size:13px; cursor:pointer;",
                        onclick: move |_| close(),
                        "Cancel"
                    }
                    div {
                        "data-testid": "folder-take",
                        style: "flex:0 0 auto; height:36px; padding:0 16px; display:flex; align-items:center; border-radius:8px; background:{button_ground}; color:#ffffff; font-size:13px; font-weight:600; cursor:pointer;",
                        onclick: move |_| confirm(),
                        "{button}"
                    }
                }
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
            () if path.is_dir() => Typed::Go(path.to_path_buf()),
            () if opening && project_file(path) && path.is_file() => Typed::Open(path.to_path_buf()),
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
            style: "flex:1 1 0; min-width:0; height:36px; padding:0 10px; border:1px solid {RIM}; border-radius:8px; background:{PANEL}; color:{INK}; font-size:12px;",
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
    }
}
