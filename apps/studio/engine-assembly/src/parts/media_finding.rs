//! A song's media that isn't where the song says, looked for by its name
//! (`media_finding.find_missing`), and looked for once as a song opens.

#[allow(unused_imports)]
use crate::*;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use ::media_finding::{Finding, Found, MediaFindingAction, Refused};

/// What makes `state`'s items and takes play each of `found`.
#[must_use]
pub fn relinked(state: &ProjectState, found: &[Found]) -> Vec<project::ProjectAction> {
    let to: std::collections::HashMap<&str, &str> = found.iter().map(|found| (found.from.as_str(), found.to.as_str())).collect();
    audio_item::sources_changed(state.items.all(), |source| to.get(source).map(|to| (*to).to_owned()))
        .into_iter()
        .map(Into::into)
        .collect()
}

impl Engine {
    /// [`run`](Self::run)'s media-finding actions.
    pub(crate) fn run_media_finding(&self, action: &actions::Action) -> Result<Option<serde_json::Value>, actions::Refusal> {
        let actions::Action::MediaFinding(MediaFindingAction::FindMissing { folder, dry_run }) = action else {
            unreachable!("routed here by `run`")
        };
        let finding = self
            .find_missing(folder.as_deref().map(Path::new))
            .map_err(actions::Refusal::MediaFinding)?;
        if !dry_run {
            self.play_found(&finding)?;
            self.media_found(finding.clone());
        }
        Ok(Some(serde_json::to_value(finding).expect("our own values serialize")))
    }

    /// The sources of the open song that aren't here, nor a proxy of them.
    pub(crate) fn missing_media(&self) -> BTreeSet<String> {
        let state = self.project.state();
        let sources: BTreeSet<&str> = audio_item::sources(state.items.all()).filter(|source| !source.is_empty()).collect();
        sources
            .into_iter()
            .filter(|source| self.media.availability(media::MediaId((*source).to_owned())) == media::Availability::Offline)
            .map(str::to_owned)
            .collect()
    }

    /// Every missing file looked for in `folder`, else beside the song and
    /// in the folders next to it. Changes nothing.
    fn find_missing(&self, folder: Option<&Path>) -> Result<Finding, Refused> {
        let missing = self.missing_media();
        let song = PathBuf::from(self.media_folder.lock().unwrap_or_else(PoisonError::into_inner).clone());
        let (within, beside) = match folder {
            Some(folder) if !folder.is_dir() => {
                return Err(Refused::NoFolder {
                    folder: folder.display().to_string(),
                });
            }
            Some(folder) => (folder, false),
            None if missing.is_empty() => return Ok(Finding::default()),
            None if song == Path::new(".") => return Err(Refused::NoSongFolder),
            None => (song.as_path(), true),
        };
        let names: HashSet<String> = missing.iter().map(|path| ::media_finding::name_of(path)).collect();
        let places = media_store::finding::places(within, beside, &names).unwrap_or_else(|media_store::finding::CutShort| {
            tracing::warn!(folder = %within.display(), "too much to look through for the song's media: choose its folder");
            HashMap::new()
        });
        // What the song plays already: another file found by its name alone
        // isn't played for it.
        let state = self.project.state();
        let playing: HashSet<PathBuf> = audio_item::sources(state.items.all())
            .filter(|source| !missing.contains(*source))
            .map(|source| song.join(source))
            .collect();
        Ok(::media_finding::find(
            missing.iter().map(String::as_str),
            |name| places.get(name).cloned().unwrap_or_default(),
            media_store::finding::same_contents(),
            |path| playing.contains(Path::new(path)),
        ))
    }

    /// Every item playing a file of `finding`'s plays it where it was found:
    /// one step.
    fn play_found(&self, finding: &Finding) -> Result<(), actions::Refusal> {
        let actions = relinked(&self.project.state(), &finding.found);
        if !actions.is_empty() {
            self.project.execute_all(actions)?;
        }
        Ok(())
    }

    /// A song just opened: is all its media here? An imported project's
    /// is looked for and played where it's found, as REAPER does as it opens
    /// one; what the import had `moved` already is counted with it. A
    /// session's (`None`) is only counted: other people's copies share it,
    /// and a file not here yet may be on its way.
    pub(crate) fn find_opened_media(&self, moved: Option<BTreeMap<String, String>>) {
        let finding = if let Some(moved) = moved {
            let mut finding = self.find_missing(None).unwrap_or_else(|_| Finding {
                missing: self.missing_media().into_iter().collect(),
                ..Finding::default()
            });
            finding.found.extend(moved.into_iter().map(|(from, to)| Found { from, to }));
            finding
        } else {
            Finding {
                missing: self.missing_media().into_iter().collect(),
                ..Finding::default()
            }
        };
        for gone in &finding.missing {
            self.loading.problem_once(
                loading::Stage::Media,
                &crate::load_feed::file_name(&media::MediaId(gone.clone())),
                loading::ProblemKind::Missing,
                gone.clone(),
            );
        }
        if let Err(why) = self.play_found(&finding) {
            tracing::warn!(%why, "the song's media was found and couldn't be relinked");
        }
        self.media_found(finding);
    }

    fn media_found(&self, finding: Finding) {
        let mut last = self.media_finding.lock().unwrap_or_else(PoisonError::into_inner);
        *last = (last.0 + 1, finding);
    }

    /// What the last look for missing media came to, and which look it was,
    /// when that isn't `seen`: a window shows each once.
    pub fn media_finding_after(&self, seen: u64) -> Option<(u64, Finding)> {
        let last = self.media_finding.lock().unwrap_or_else(PoisonError::into_inner);
        (last.0 != seen).then(|| last.clone())
    }

    /// The project file the open song was imported from; none once it is
    /// saved in a folder of its own.
    pub fn imported_from(&self) -> Option<PathBuf> {
        if self.session.folder().is_some() {
            return None;
        }
        self.imported_from.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// What the file imported, while that is what's open, holds that the
    /// project doesn't: a line each.
    pub fn not_imported(&self) -> Arc<Vec<String>> {
        if self.imported_from().is_none() {
            return Arc::default();
        }
        self.not_imported.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}
