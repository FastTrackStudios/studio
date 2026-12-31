//! Track templates of your own: each a file (`.json`, a
//! `track_template::TrackTemplate`) in the Track templates folder beside
//! your Keymaps folder, offered on the Organize Tracks page and saved from
//! it. One that can't be read or used is left out, and said.

use std::path::{Path, PathBuf};

use track_template::TrackTemplate;

/// The largest file read, bytes: a template keeps its effects' settings.
const MOST: u64 = 64 << 20;

/// The Track templates folder beside your Keymaps folder.
#[must_use]
pub fn folder(keymaps: &Path) -> PathBuf {
    keymaps.with_file_name("Track templates")
}

/// Every template in `folder`, by name (none: no folder).
#[must_use]
pub fn read(folder: &Path) -> Vec<TrackTemplate> {
    let Ok(listed) = std::fs::read_dir(folder) else { return Vec::new() };
    let mut templates: Vec<TrackTemplate> = listed
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|kind| kind == "json"))
        .filter_map(|path| {
            one(&path)
                .inspect_err(|why| tracing::warn!(file = %path.display(), %why, "track templates: one wasn't read"))
                .ok()
        })
        .collect();
    templates.sort_by_key(|template| template.name.to_lowercase());
    templates
}

fn one(path: &Path) -> Result<TrackTemplate, String> {
    let size = path.metadata().map_err(|why| why.to_string())?.len();
    if size > MOST {
        return Err(format!("it's {size} bytes, more than {MOST}"));
    }
    let text = std::fs::read_to_string(path).map_err(|why| why.to_string())?;
    let template: TrackTemplate = serde_json::from_str(&text).map_err(|why| why.to_string())?;
    template.check().map_err(|why| why.to_string())?;
    Ok(template)
}

/// `template` kept in `folder`, in a file of its own. A name one there has
/// is refused, so nothing is written over.
///
/// # Errors
/// In words.
pub fn save(folder: &Path, template: &TrackTemplate) -> Result<(), String> {
    let taken = read(folder).iter().any(|there| there.name.eq_ignore_ascii_case(&template.name));
    if taken {
        return Err(format!("There's a template called {} already.", template.name));
    }
    let plain: String = template
        .name
        .chars()
        .map(|letter| {
            if letter.is_alphanumeric() || " -_".contains(letter) {
                letter
            } else {
                '-'
            }
        })
        .take(80)
        .collect();
    let text = serde_json::to_string_pretty(template).map_err(|why| why.to_string())?;
    let failed = |why: std::io::Error| format!("The template wasn't saved: {why}");
    std::fs::create_dir_all(folder).map_err(failed)?;
    for n in 1.. {
        let file = match n {
            1 => format!("{plain}.json"),
            n => format!("{plain} {n}.json"),
        };
        match std::fs::File::create_new(folder.join(file)) {
            Ok(mut to) => return std::io::Write::write_all(&mut to, text.as_bytes()).map_err(failed),
            Err(why) if why.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(why) => return Err(failed(why)),
        }
    }
    unreachable!("a free number is found")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn template(name: &str) -> TrackTemplate {
        TrackTemplate {
            name: name.into(),
            tracks: vec![track_template::TemplateTrack::new("Kick")],
            metadata: Vec::new(),
        }
    }

    #[test]
    fn a_template_saved_is_read_back_and_a_name_taken_is_refused() {
        let room = tempfile::tempdir().expect("a folder");
        let folder = folder(&room.path().join("Keymaps"));
        assert!(read(&folder).is_empty(), "no folder yet");
        // Names that make the same file name are both kept.
        for name in ["../Live: A", "../Live? A", "band"] {
            save(&folder, &template(name)).expect("saved");
        }
        std::fs::write(folder.join("broken.json"), "{").expect("written");
        let names: Vec<String> = read(&folder).into_iter().map(|template| template.name).collect();
        assert_eq!(names, ["../Live: A", "../Live? A", "band"]);
        assert!(save(&folder, &template("Band")).is_err(), "taken, however it's capitalised");
        assert_eq!(
            std::fs::read_dir(room.path()).expect("listed").count(),
            1,
            "nothing outside its folder"
        );
    }
}
