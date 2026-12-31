//! Macros: yours with this device's settings, and those in files in the
//! song's folder and this device's own. Running and recording one is a
//! window's: it's what's selected there it's done to.

use std::path::Path;
use std::sync::PoisonError;

use device_settings::DeviceAction;
use macros::{Found, Macro, MacroAction, MacroError, Place};

use crate::Engine;

type Answer = Result<Option<serde_json::Value>, actions::Refusal>;

/// Every macro here, the one a name means first, and the files that hold none.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Macros {
    pub found: Vec<Found>,
    /// Each file, and why it isn't one.
    pub unreadable: Vec<(String, String)>,
}

fn checked(one: &Macro) -> Result<Macro, MacroError> {
    let check = |call| actions::Action::from_call(call).map(|_| ()).map_err(|why| why.to_string());
    macros::checked(one, &check)
}

fn said(file: &Path) -> String {
    file.display().to_string()
}

impl Engine {
    pub(crate) fn run_macros(&self, asked: &MacroAction) -> Answer {
        match asked {
            MacroAction::ListMacros => Ok(Some(self.listed_macros())),
            MacroAction::SaveMacro { saved } => {
                self.change_settings(DeviceAction::SaveMacro(checked(saved)?))?;
                Ok(Some(self.listed_macros()))
            }
            MacroAction::DeleteMacro { name } => self.delete_macro(name),
            MacroAction::ExportMacro { name, to } => self.export_macro(name, to),
            MacroAction::ImportMacro { file } => self.import_macro(Path::new(file)),
            MacroAction::RunMacro { .. } | MacroAction::RecordMacro { .. } | MacroAction::ReviewMacro { .. } => {
                Err(actions::Refusal::Action(actions::ActionError::WindowsOwn {
                    name: actions::Action::Macros(asked.clone()).name().to_string(),
                }))
            }
        }
    }

    fn macros_folder(&self) -> Option<std::path::PathBuf> {
        self.macro_folder.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// The macros here now, the files read again.
    pub fn macros(&self) -> Macros {
        let settings = self.device_settings();
        let kept = |made, place| Found {
            made,
            place,
            file: None,
            unread: false,
        };
        let mut all = Macros {
            found: settings.macros.into_iter().map(|made| kept(made, Place::Yours)).collect(),
            unreadable: Vec::new(),
        };
        let song = self.session_folder().map(|folder| folder.join(macro_files::FOLDER));
        for (folder, place) in [(self.macros_folder(), Place::Folder), (song, Place::Song)] {
            let Some(folder) = folder else { continue };
            for (file, read) in macro_files::folder(&folder) {
                match read.and_then(|made| checked(&made).map_err(|why| why.to_string())) {
                    Ok(made) => all.found.push(Found {
                        unread: !settings.read_macros.contains(&made),
                        file: Some(said(&file)),
                        made,
                        place,
                    }),
                    Err(why) => all.unreadable.push((said(&file), why)),
                }
            }
        }
        all.found
            .extend(macros::shipped().into_iter().map(|made| kept(made, Place::Shipped)));
        all
    }

    fn listed_macros(&self) -> serde_json::Value {
        let all = self.macros();
        let of = |place| -> Vec<&Macro> { all.found.iter().filter(|one| one.place == place).map(|one| &one.made).collect() };
        let files: Vec<&Found> = all.found.iter().filter(|one| one.file.is_some()).collect();
        let unreadable: Vec<_> = all
            .unreadable
            .iter()
            .map(|(file, why)| serde_json::json!({ "file": file, "why": why }))
            .collect();
        serde_json::json!({ "yours": of(Place::Yours), "shipped": of(Place::Shipped), "files": files, "unreadable": unreadable })
    }

    fn found_macro(&self, name: &str) -> Result<Found, MacroError> {
        let found = self.macros().found.into_iter().find(|one| one.made.is_called(name));
        found.ok_or_else(|| MacroError::NoSuchMacro { name: name.into() })
    }

    fn delete_macro(&self, name: &str) -> Answer {
        let one = self.found_macro(name)?;
        match (one.place, one.file) {
            (Place::Shipped, _) => return Err(MacroError::Shipped { name: one.made.name }.into()),
            (_, Some(file)) => {
                std::fs::remove_file(&file).map_err(|why| MacroError::NotWritten {
                    file,
                    why: why.to_string(),
                })?;
            }
            (_, None) => drop(self.change_settings(DeviceAction::DeleteMacro(one.made.name))?),
        }
        Ok(Some(self.listed_macros()))
    }

    fn export_macro(&self, name: &str, to: &str) -> Answer {
        let one = self.found_macro(name)?;
        let folder = match to {
            "song" => self.session_folder().map(|folder| folder.join(macro_files::FOLDER)),
            "folder" => self.macros_folder(),
            path => Some(std::path::PathBuf::from(path)).filter(|path| path.is_absolute() && path.is_dir()),
        };
        let file = write(&folder.ok_or(MacroError::NoFolder)?, &one.made)?;
        // What runs here runs from its file too.
        if !one.unread {
            self.change_settings(DeviceAction::ReadMacro(one.made))?;
        }
        Ok(Some(serde_json::json!({ "file": said(&file) })))
    }

    fn import_macro(&self, file: &Path) -> Answer {
        let read = macro_files::read(file).map_err(|why| MacroError::BadFile { file: said(file), why })?;
        let made = checked(&read)?;
        if let Ok(other) = self.found_macro(&made.name)
            && other.made != made
        {
            return Err(MacroError::NameTaken { name: made.name }.into());
        }
        let folder = self.macros_folder().ok_or(MacroError::NoFolder)?;
        write(&folder, &made)?;
        Ok(Some(self.listed_macros()))
    }
}

fn write(folder: &Path, one: &Macro) -> Result<std::path::PathBuf, MacroError> {
    macro_files::write(folder, one).map_err(|why| match why {
        macro_files::WriteError::Taken(file) => MacroError::FileTaken { file: said(&file) },
        macro_files::WriteError::Io(file, why) => MacroError::NotWritten {
            file: said(&file),
            why: why.to_string(),
        },
    })
}
