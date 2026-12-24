//! Tools of yours in a window: every `.luau` (or `.lua`) and `.wasm` file
//! in the Tools folder beside your Keymaps folder is an editing tool
//! (`tool_script`), added to the arrangement's own and bound like a
//! behaviour in the mouse map (`session do key_bindings.bind_mouse
//! binding={place:"item", held:{alt:true}, does:"ext.splitter"}`, or the
//! Action List's Mouse Modifiers). What one asks for is named actions,
//! run as this window's person and traced as any other; a preview's are
//! applied only when they're a window's own (its view, its presence), so a
//! preview never writes the song. Read again when a file there changes.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use timeline_view_model::tools::Act;
use tool::{Geometry, Input, Mark, Out, Tool};
use tool_script::ScriptTool;

/// A tool file's name and what it holds.
pub type ToolFile = (String, Vec<u8>);

/// The Tools folder beside your Keymaps folder.
#[must_use]
pub fn folder(keymaps: &Path) -> PathBuf {
    keymaps.with_file_name("Tools")
}

/// Whether `name` is a tool's file by its extension.
#[must_use]
pub fn is_tool(name: &str) -> bool {
    [".luau", ".lua", ".wasm"].iter().any(|ending| name.ends_with(ending))
}

/// Every tool file in `folder`, by name (none: no folder).
#[must_use]
pub fn read(folder: &Path) -> Vec<ToolFile> {
    let Ok(listed) = std::fs::read_dir(folder) else { return Vec::new() };
    let mut files: Vec<ToolFile> = listed
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            is_tool(&name)
                .then(|| std::fs::read(entry.path()).ok().map(|bytes| (name, bytes)))
                .flatten()
        })
        .collect();
    files.sort_by(|a, b| a.0.cmp(&b.0));
    files
}

/// When a tool file in `folder` last changed (none: none there).
#[must_use]
pub fn changed(folder: &Path) -> Option<std::time::SystemTime> {
    std::fs::read_dir(folder)
        .ok()?
        .filter_map(Result::ok)
        .filter(|entry| is_tool(&entry.file_name().to_string_lossy()))
        .filter_map(|entry| entry.metadata().and_then(|meta| meta.modified()).ok())
        .max()
}

/// The ids of the tools in `files` (`ext.<name>`), what the mouse map
/// binds; one that doesn't load is left out.
#[must_use]
pub fn ids(files: &[ToolFile]) -> Vec<String> {
    files
        .iter()
        .filter_map(|(name, bytes)| ScriptTool::from_file(name, bytes).ok())
        .map(|tool| tool.id().to_owned())
        .collect()
}

/// What makes the tools in `files`, fresh each time, for the arrangement;
/// one that doesn't load is left out, and said.
#[must_use]
pub fn maker(files: Vec<ToolFile>) -> timeline_view_model::tools::MakeTools {
    Rc::new(move || {
        files
            .iter()
            .filter_map(|(name, bytes)| match YourTool::load(name, bytes) {
                Ok(tool) => Some(Box::new(tool) as Box<dyn Tool<Action = Act>>),
                Err(why) => {
                    tracing::warn!(file = %name, %why, "tools: a tool of yours didn't load");
                    None
                }
            })
            .collect()
    })
}

/// A tool of yours as the arrangement's: what it asks for, named calls
/// (a preview's live); a failure said.
pub struct YourTool(ScriptTool);

impl YourTool {
    /// The tool in the file `name` holding `bytes`.
    ///
    /// # Errors
    /// It isn't a tool's file, or it doesn't load.
    pub fn load(name: &str, bytes: &[u8]) -> Result<YourTool, tool_script::ScriptError> {
        ScriptTool::from_file(name, bytes).map(YourTool)
    }
}

impl Tool for YourTool {
    type Action = Act;

    fn id(&self) -> &str {
        self.0.id()
    }

    fn marks(&self, geometry: &Geometry) -> Vec<Mark> {
        self.0.marks(geometry)
    }

    fn input(&mut self, geometry: &Geometry, input: &Input) -> Out<Act> {
        let out = self.0.input(geometry, input);
        if let Some(why) = self.0.failed() {
            tracing::warn!(tool = self.0.id(), %why, "tools: a tool of yours failed");
        }
        acts(out)
    }
}

/// A tool's answer in the arrangement's acts: a preview's calls live, a
/// commit's not.
fn acts(out: Out<action_call::Call>) -> Out<Act> {
    let calls = |calls: Vec<action_call::Call>, live: bool| calls.into_iter().map(|call| Act::Call { call, live }).collect();
    match out {
        Out::Nothing => Out::Nothing,
        Out::Cursor(cursor) => Out::Cursor(cursor),
        Out::Preview { actions, readout } => Out::Preview {
            actions: calls(actions, true),
            readout,
        },
        Out::Commit(actions) => Out::Commit(calls(actions, false)),
        Out::Done(actions) => Out::Done(calls(actions, false)),
        Out::Cancel => Out::Cancel,
        Out::Pass => Out::Pass,
    }
}

/// Why a call a tool of yours asked for isn't run: a preview's that
/// isn't a window's own (it would write the song before the gesture is
/// let go); none when it may run.
#[must_use]
pub fn refused(action: &actions::Action, live: bool) -> Option<String> {
    let name = action.name();
    let entry = actions::CATALOG.iter().find(|entry| entry.name == name)?;
    (live && !action_surface::is_windows_own(entry))
        .then(|| format!("{name}: a preview may only change the view; commit it when the gesture is let go"))
}
