//! Native Home supplies these controls. Paths never come from another device.
use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;

use dioxus::prelude::*;

#[derive(Default)]
pub struct FolderList {
    pub members: HashMap<String, (String, PathBuf)>,
    pub problems: Vec<String>,
    pub unavailable: Vec<(String, PathBuf, String)>,
}

pub enum Change {
    Add(String, Vec<PathBuf>),
    Remove(String, PathBuf),
    Refresh,
}

#[derive(Clone, Copy)]
pub struct Editor {
    pub list: Signal<FolderList>,
    pub edit: Callback<Change, Result<(), String>>,
}

#[component]
pub(crate) fn AddSessions(current: String, added: EventHandler<String>) -> Element {
    let Some(editor) = try_use_context::<Editor>() else {
        return rsx! {};
    };
    let mut open = use_signal(|| false);
    let mut name = use_signal(String::new);
    let mut paths = use_signal(String::new);
    let mut error = use_signal(String::new);
    let list = editor.list.read();
    let names: BTreeSet<_> = list
        .members
        .values()
        .map(|(folder, _)| folder.clone())
        .chain(list.unavailable.iter().map(|(folder, _, _)| folder.clone()))
        .collect();
    rsx! {
        for problem in &list.problems {
            div { class: "ss-location", role: "status", "{problem}" }
        }
        for (folder, original, why) in list.unavailable.clone() {
            div { class: "ss-location", role: "status",
                "{folder} · {why} ({original.display()})"
                button { class: "ss-choice", onclick: move |_| {
                    if let Err(why) = editor.edit.call(Change::Remove(folder.clone(),original.clone())) {
                        error.set(why);
                        open.set(true);
                    }
                }, "Remove from folder" }
            }
        }
        if !open() {
            button { class: "ss-choice", "data-folder-add": "true", onclick: move |_| {
                name.set(current.clone());
                open.set(true);
            }, "Add existing sessions…" }
        } else {
            div { class: "ss-collect",
                label { "Folder name"
                    input { placeholder: "New or existing folder", value: "{name}", oninput: move |e| name.set(e.value()) }
                }
                if !names.is_empty() {
                    div { class: "ss-sets",
                        for folder in names {
                            button { class: "ss-set", onclick: move |_| name.set(folder.clone()), "{folder}" }
                        }
                    }
                }
                label { "Choose .session files or paste full paths below, one per line."
                    input { r#type: "file", accept: ".session", multiple: true, onchange: move |e| {
                        for file in e.files() {
                            let mut text = paths.write();
                            if !text.is_empty() { text.push('\n'); }
                            text.push_str(&file.path().display().to_string());
                        }
                    } }
                }
                textarea { "data-folder-paths": "true", aria_label: "Session paths", rows: "3", value: "{paths}", oninput: move |e| paths.set(e.value()) }
                "Paired editors can open these sessions. Removing a session from a folder leaves its files in place."
                if !error().is_empty() { div { role: "alert", "{error}" } }
                div {
                    button { class: "ln-new", onclick: move |_| {
                        let selected = paths.read().lines().map(str::trim).filter(|s| !s.is_empty()).map(PathBuf::from).collect();
                        let folder = name().trim().to_owned();
                        match editor.edit.call(Change::Add(folder.clone(),selected)) {
                            Ok(()) => {
                                added.call(folder);
                                paths.set(String::new());
                                error.set(String::new());
                                open.set(false);
                            }
                            Err(why) => error.set(why),
                        }
                    }, "Add to folder" }
                    button { class: "ss-choice", onclick: move |_| {
                        error.set(String::new());
                        paths.set(String::new());
                        open.set(false);
                    }, "Cancel" }
                    button { class: "ss-choice", onclick: move |_| { let _ = editor.edit.call(Change::Refresh); }, "Refresh folders" }
                }
            }
        }
    }
}
