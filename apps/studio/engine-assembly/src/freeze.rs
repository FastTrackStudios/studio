//! A freeze adds one audio item. The song keeps its entire editable track.
//! Only the graph's copy substitutes the file for the signal at the fader.
//! Removing the item (also by undo) reconnects the original. Keep the file
//! for redo and other saved versions.
use audio_item::AudioItem;
use effect_chains::Owner;
use item::{Item, ItemAction, ItemId, Items};
use project::{Project, ProjectState};
use render::Mixdown;
use std::{
    collections::BTreeSet,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};
use track::TrackId;

const MARK: &str = "freeze_post_fx";

fn cache(item: &Item) -> bool {
    item.kind == audio_item::KIND && item.data.get(MARK) == Some(&item::KindValue::Flag(true))
}

pub fn frozen(song: &ProjectState, track: TrackId) -> Option<ItemId> {
    song.items.all().iter().find(|i| i.track == track && cache(i)).map(|i| i.id)
}

/// A cache may include a folder sum or receives. Keep those sources
/// playing on their other paths, and keep every post-FX send and ride.
pub(crate) fn playback(song: &ProjectState, folder: Option<&Path>) -> Option<ProjectState> {
    // An absent file or a muted freeze item reconnects the original.
    let cached: BTreeSet<_> = song
        .items
        .all()
        .iter()
        .filter(|i| cache(i) && !i.muted)
        .filter_map(|i| {
            let source = AudioItem::from_data(&i.data)?.source;
            let path = folder.unwrap_or(Path::new(".")).join(source.0);
            path.is_file().then_some(i.track)
        })
        .collect();
    if cached.is_empty() {
        return None;
    }
    let mut heard = song.clone();
    heard.items = Items::from_items(song.items.all().iter().filter(|i| !cached.contains(&i.track) || cache(i)).cloned());
    heard.effects = song.effects.with_owners(|owner| match owner {
        Owner::Track(t) => !cached.contains(&t),
        Owner::Item(id) => heard.items.get(id).is_some(),
        _ => true,
    });
    let children = song
        .tracks
        .all()
        .iter()
        .filter(|t| t.parent.is_some_and(|p| cached.contains(&p)))
        .map(|t| t.id);
    let off = song.routing.parent_send_off().iter().copied().chain(children);
    let routes = song
        .routing
        .sends()
        .iter()
        .filter(|s| !s.to_track_id().is_some_and(|t| cached.contains(&t)))
        .cloned();
    heard.routing = routing::Routing::from_parts(routes, off, &song.tracks);
    for id in cached {
        heard.mixer = heard
            .mixer
            .apply(&song.tracks, &mixer::MixerAction::SetTrim { id, db: 0.0 })
            .expect("a track in the song");
    }
    heard.automation = song.automation.retain_targets(|target| heard.has_target(target));
    Some(heard)
}

impl crate::Engine {
    /// Render on the engine's own offline copy. Only the aligned post-FX
    /// tap is written. An unavailable tap never falls back to a solo render.
    pub fn freeze_track(&self, track: TrackId, tail: f64) -> Result<ItemAction, String> {
        let folder = self.session_folder().ok_or("Save the song before freezing a track")?;
        self.freeze_in(track, tail, &folder)
    }

    pub(crate) fn freeze_in(&self, track: TrackId, tail: f64, folder: &Path) -> Result<ItemAction, String> {
        let song = self.project.state();
        let strip = song.mixer.strip(track);
        if song.tracks.get(track).is_none() {
            return Err("No such track".into());
        }
        if frozen(&song, track).is_some() {
            return Err("Unfreeze this track first".into());
        }
        if strip.armed || song.pre_fx_automated(track) || song.routing.sends_from(track).any(|s| s.tap == routing::Tap::PreFx) {
            return Err("Disarm the track and resolve pre-FX rides or sends before freezing".into());
        }
        if !tail.is_finite() || tail < 0.0 {
            return Err("Tail length must be non-negative".into());
        }
        let rate = self.mixdown.rate();
        let end = song.items.all().iter().filter(|i| !cache(i)).map(Item::end).fold(0.0, f64::max);
        let frames = ((end + tail) * f64::from(rate)).round() as u64;
        if end <= 0.0 || frames == 0 || frames > u64::from(u32::MAX - 128) / 8 {
            return Err("Freeze needs audio within the WAV length limit".into());
        }
        self.wait_for_media();
        self.wait_for_plugins(std::time::Duration::from_secs(30))
            .map_err(|e| e.to_string())?;
        for report in self.effects() {
            if matches!(report.status, crate::EffectStatus::Unavailable { .. })
                && match report.node {
                    crate::Effect::Chain(owner) => owner == Owner::Track(track),
                    crate::Effect::Block(id) => song
                        .effects
                        .block(id)
                        .is_some_and(|(owner, _, block)| owner == Owner::Track(track) && !block.bypass),
                }
            {
                return Err(format!("{} is unavailable on this track", report.effect));
            }
        }
        let next = song
            .items
            .all()
            .iter()
            .map(|i| i.id.0)
            .max()
            .unwrap_or(0)
            .checked_add(1)
            .ok_or("No free item number")?;
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|e| e.to_string())?.as_nanos();
        let name = format!("Freeze-{}-{stamp}.wav", track.0);
        let path = folder.join("Media").join("Freeze").join(&name);
        let point = render::Point {
            track,
            at: render::Tap::PostFx,
        };
        if !render_engine::files::tapped(&*self.mixdown, &[point], 0.0, frames, std::slice::from_ref(&path), None)
            .map_err(|e| e.to_string())?
        {
            return Err("No aligned pre-fader tap".into());
        }
        let mut file = hound::WavReader::open(&path).map_err(|e| e.to_string())?;
        if u64::from(file.duration()) != frames || file.spec().sample_rate != rate || file.spec().channels != 2 {
            return Err("Incomplete freeze file".into());
        }
        let mut audible = false;
        for sample in file.samples::<f32>() {
            let x = sample.map_err(|e| e.to_string())?;
            if !x.is_finite() {
                return Err("Invalid samples in freeze file".into());
            }
            audible |= x != 0.0;
        }
        if !audible {
            return Err("The pre-fader tap was silent".into());
        }
        if self.project.state() != song {
            return Err("Song changed during freeze. Original kept".into());
        }
        let mut item = AudioItem::new(format!("Media/Freeze/{name}")).item(ItemId(next), track, 0.0, frames as f64 / f64::from(rate));
        item.data.insert(MARK.into(), item::KindValue::Flag(true));
        item.timebase = Some(Default::default());
        Ok(ItemAction::AddItem { item })
    }
}
