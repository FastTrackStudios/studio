//! One new recording per track. Publish the replacement actions only
//! after every file has been finalized and flushed.
use crate::EditingEngine;
use item::{Item, ItemAction, ItemEnvelopes};
use item_editing::{ArrangeError, Edited, On, Outcome, reached};
use media::MediaStoreRef;
use project::ProjectState;
use std::{collections::BTreeMap, fs::File, io::BufWriter, path::PathBuf, time::SystemTime};
use time::SampleRate;

pub type Render =
    fn(&MediaStoreRef, SampleRate, &[Item], &ItemEnvelopes, &mut dyn FnMut(&[f32], &[f32]) -> Result<(), String>) -> Result<(), String>;

#[derive(Clone)]
pub(super) struct Glue {
    rate: SampleRate,
    folder: PathBuf,
    curves: fn(&ProjectState) -> ItemEnvelopes,
    render: Render,
}

impl EditingEngine {
    /// Wire the song's recording destination and pre-strip item player.
    #[must_use]
    pub fn with_glue(self, rate: SampleRate, folder: PathBuf, curves: fn(&ProjectState) -> ItemEnvelopes, render: Render) -> Self {
        Self {
            glue: Some(Glue {
                rate,
                folder,
                curves,
                render,
            }),
            ..self
        }
    }

    pub(super) fn glue(&self, project: &ProjectState, on: &On) -> Result<Outcome, ArrangeError> {
        let glue = self.glue.as_ref().ok_or(ArrangeError::Listens)?;
        let mut rows = BTreeMap::new();
        let mut to = Edited::new(project);
        let items = reached(project, on)?;
        to.remove(items.iter().map(|i| i.id).collect())?;
        for item in items {
            rows.entry(item.track).or_insert_with(Vec::new).push(item);
        }
        let curves = (glue.curves)(project);
        for (track, mut row) in rows {
            row.sort_by(|a, b| a.position.total_cmp(&b.position));
            let first = &row[0];
            if row.iter().any(|i| i.kind != audio_item::KIND || i.muted || i.lane != first.lane) {
                return Err(ArrangeError::NothingToDo {
                    why: "Select unmuted audio from one lane per track".into(),
                });
            }
            let start = first.position;
            let end = row.iter().map(Item::end).fold(start, f64::max);
            let takes = |id| project.compings.get(project::lanes::Owner::Item(id));
            let played = audio_item::comp::pieces(&row, None, takes);
            if played.is_empty() {
                return Err(ArrangeError::NothingThere);
            }
            let path = glue.write(&self.media, &played, &curves).map_err(|why| ArrangeError::NothingToDo {
                why: format!("Glue failed: {why}"),
            })?;
            let id = to.fresh();
            let mut item = audio_item::AudioItem::new(path.to_string_lossy()).item(id, track, start, end - start);
            item.lane = first.lane;
            if row.iter().all(|i| i.group == first.group) {
                item.group = first.group;
            }
            to.make(ItemAction::AddItem { item })?;
            to.report.made.push(id);
        }
        Ok(to.outcome())
    }
}

impl Glue {
    fn write(&self, media: &MediaStoreRef, row: &[Item], curves: &ItemEnvelopes) -> Result<PathBuf, String> {
        let stamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_nanos();
        std::fs::create_dir_all(&self.folder).map_err(|e| e.to_string())?;
        let path = self.folder.join(format!("Glue-{}-{stamp}.wav", row[0].track.0));
        let file = File::create_new(&path).map_err(|e| e.to_string())?;
        if let Err(why) = self.print(&file, media, row, curves) {
            drop(file);
            let _ = std::fs::remove_file(&path);
            return Err(why);
        }
        path.canonicalize().map_err(|e| e.to_string())
    }
    fn print(&self, file: &File, media: &MediaStoreRef, row: &[Item], curves: &ItemEnvelopes) -> Result<(), String> {
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: self.rate.hz(),
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let mut writer = audio_files::wave::Writer::new(BufWriter::new(file), spec).map_err(|e| e.to_string())?;
        (self.render)(media, self.rate, row, curves, &mut |left, right| {
            for (&l, &r) in left.iter().zip(right) {
                writer
                    .write_sample(l)
                    .and_then(|()| writer.write_sample(r))
                    .map_err(|e| e.to_string())?;
            }
            Ok(())
        })?;
        writer.finalize().map_err(|e| e.to_string())?;
        file.sync_all().map_err(|e| e.to_string())
    }
}
