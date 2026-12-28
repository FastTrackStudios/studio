//! One new recording per track. Publish the replacement only after a
//! durable recipe or a complete recording is on disk.
mod pending;
mod store;
use crate::EditingEngine;
use item::{Item, ItemAction, ItemEnvelopes};
use item_editing::{ArrangeError, Edited, On, Outcome, reached};
use media::{MediaId, MediaStore as _, MediaStoreRef};
use project::ProjectState;
use std::{collections::BTreeMap, fs::File, io::BufWriter, path::PathBuf, time::SystemTime};
pub use store::{GlueFiles, with_glue_files};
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
            let path = glue.save(&self.media, &played, &curves).map_err(|why| ArrangeError::NothingToDo {
                why: format!("Glue failed: {why}"),
            })?;
            // Start even if Undo lands before playback asks for the new item.
            if !path.exists()
                && let media::Loading::Failed { why } = self.media.load_later(MediaId(path.to_string_lossy().into_owned()))
            {
                return Err(ArrangeError::Media { why: why.to_string() });
            }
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
        if let Err(why) = print(self.rate, self.render, &file, media, row, curves, None) {
            drop(file);
            let _ = std::fs::remove_file(&path);
            return Err(why);
        }
        path.canonicalize().map_err(|e| e.to_string())
    }
}

fn print(
    rate: SampleRate,
    render: Render,
    file: &File,
    media: &MediaStoreRef,
    row: &[Item],
    curves: &ItemEnvelopes,
    jobs: Option<&jobs::JobsRef>,
) -> Result<(), String> {
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: rate.hz(),
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = audio_files::wave::Writer::new(BufWriter::new(file), spec).map_err(|e| e.to_string())?;
    use jobs::Jobs as _;
    let start = row.iter().map(|i| i.position).fold(f64::INFINITY, f64::min);
    let end = row.iter().map(Item::end).fold(0., f64::max);
    let total = ((end - start) * f64::from(rate.hz())).round() as u64;
    // The song already refers to this recording. Undo can take it out
    // while the file finishes for a later redo.
    let job = jobs.map(|jobs| (jobs, jobs.start("Writing glued audio".into(), total, false)));
    let mut done = 0u64;
    let rendered = render(media, rate, row, curves, &mut |left, right| {
        if let Some((jobs, id)) = job {
            let after = done + left.len() as u64;
            if after / 16384 != done / 16384 || after >= total {
                let _ = jobs.progress(id, after, total);
            }
            done = after;
        }
        for (&l, &r) in left.iter().zip(right) {
            writer
                .write_sample(l)
                .and_then(|()| writer.write_sample(r))
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    });
    if let Some((jobs, id)) = job {
        jobs.finish(id);
    }
    rendered?;
    writer.finalize().map_err(|e| e.to_string())?;
    file.sync_all().map_err(|e| e.to_string())
}
