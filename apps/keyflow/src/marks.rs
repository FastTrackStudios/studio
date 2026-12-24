//! A person's own marks over a chart, in a file of their name beside it.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use annotations::Annotations;

/// Held while a file of marks is read and written: two marks made one after
/// the other are written on threads of their own, in either order.
// layout:allow(static) one lock for every chart's marks file, for as long as the process runs
static WRITING: Mutex<()> = Mutex::new(());

/// Where `who`'s marks on the chart at `chart` are.
fn beside(chart: &Path, who: &str) -> Option<PathBuf> {
    let stem = chart.file_stem()?.to_string_lossy();
    Some(chart.with_file_name(annotations::file_name(&stem, who)))
}

/// `mine` brought together with `who`'s marks kept beside `chart`, written
/// when that is more than what was there. The marks as they are now.
///
/// # Errors
///
/// The file can't be read or written, or doesn't read as marks (it is left
/// as it is).
pub fn keep(chart: &Path, who: &str, mine: &Annotations) -> Result<Annotations, String> {
    let file = beside(chart, who).ok_or_else(|| "the chart has no file".to_owned())?;
    let _one = WRITING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let kept = match std::fs::read(&file) {
        Ok(json) => serde_json::from_slice(&json).map_err(|why| format!("{} doesn't read: {why}", file.display()))?,
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => Annotations::default(),
        Err(why) => return Err(why.to_string()),
    };
    let both = kept.merge(mine);
    if both != kept {
        let json = serde_json::to_vec(&both).map_err(|why| why.to_string())?;
        // Whole or not at all: written beside, then put in its place.
        let part = file.with_extension("json.part");
        std::fs::write(&part, json)
            .and_then(|()| std::fs::rename(&part, &file))
            .map_err(|why| why.to_string())?;
    }
    Ok(both)
}

#[cfg(test)]
mod tests {
    use annotations::{Anchor, AnnotationAction, Colour, Kind, Mark, Point};

    use super::*;

    fn drawn(on: &Annotations, id: u64) -> Annotations {
        let kind = Kind::Ink {
            points: vec![Point { across: 0.5, down: 0.0 }],
        };
        let mark = Mark {
            id,
            on: Anchor {
                section: "Verse".into(),
                bar: 1,
            },
            colour: Colour::Red,
            kind,
        };
        on.apply(&AnnotationAction::Draw { mark }).expect("drawn").annotations
    }

    #[test]
    fn marks_are_kept_beside_the_chart_under_the_persons_name_and_come_together() {
        let folder = tempfile::tempdir().expect("a folder");
        let chart = folder.path().join("Harbor Lights.kf");
        let none = Annotations::default();
        assert_eq!(keep(&chart, "Ann", &none), Ok(none.clone()));
        assert_eq!(
            std::fs::read_dir(folder.path()).expect("listed").count(),
            0,
            "reading writes nothing"
        );
        // Two windows, each with its own mark, neither having seen the other's.
        keep(&chart, "Ann", &drawn(&none, 1)).expect("kept");
        let both = keep(&chart, "Ann", &drawn(&none, 2)).expect("kept");
        assert_eq!(both.marks().iter().map(|mark| mark.id).collect::<Vec<_>>(), [1, 2]);
        assert_eq!(keep(&chart, "Ann", &none), Ok(both), "read back");
        assert_eq!(keep(&chart, "Ben", &none), Ok(none), "nobody else's");
        let names: Vec<_> = std::fs::read_dir(folder.path())
            .expect("listed")
            .map(|entry| entry.expect("a file").file_name())
            .collect();
        assert_eq!(names, ["Harbor Lights.Ann.annotations.json"]);
    }

    #[test]
    fn a_file_that_isnt_marks_is_never_written_over() {
        let folder = tempfile::tempdir().expect("a folder");
        let chart = folder.path().join("a.kf");
        let file = beside(&chart, "Ann").expect("a place");
        std::fs::write(&file, "not marks").expect("written");
        assert!(keep(&chart, "Ann", &drawn(&Annotations::default(), 1)).is_err());
        assert_eq!(std::fs::read_to_string(&file).expect("read"), "not marks");
    }
}
