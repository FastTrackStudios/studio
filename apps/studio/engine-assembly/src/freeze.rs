//! A freeze adds one audio item. The song keeps its entire editable track.
//! Only the graph's copy substitutes the file for the signal at the fader.
//! Removing the item (also by undo) reconnects the original. Keep the file
//! for redo and other saved versions.
use audio_item::AudioItem;
use effect_chains::Owner;
use item::{Item, ItemAction, ItemId, Items};
use project::{Project, ProjectAction, ProjectState};
use render::Mixdown;
use routing::RoutingAction;
use std::{
    collections::BTreeSet,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};
use track::TrackId;

const MARK: &str = "freeze_post_fx";

pub(crate) fn cache(item: &Item) -> bool {
    item.kind == audio_item::KIND && item.data.get(MARK) == Some(&item::KindValue::Flag(true))
}

pub fn frozen(song: &ProjectState, track: TrackId) -> Option<ItemId> {
    song.items.all().iter().find(|i| i.track == track && cache(i)).map(|i| i.id)
}

const INPUTS: &str = "freeze_inputs";
const PRINT: &str = "supplied_print";

/// A supplied post-insert file is an explicit source choice. It does not
/// claim to reproduce the editable track, so edits cannot invalidate it.
pub fn supplied_print(source: String, id: ItemId, track: TrackId, length: f64) -> ItemAction {
    let mut item = AudioItem::new(source).item(id, track, 0., length);
    item.data.insert(MARK.into(), item::KindValue::Flag(true));
    item.data.insert(PRINT.into(), item::KindValue::Flag(true));
    item.timebase = Some(Default::default());
    ItemAction::AddItem { item }
}

/// Include the upstream sum, but leave this track's fader and downstream mix live.
/// A changed representation in a later build can only reconnect the original.
fn inputs(song: &ProjectState, item: &Item) -> Option<item::KindValue> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hash = DefaultHasher::new();
    let mut descriptor = item.clone();
    descriptor.data.remove(INPUTS);
    descriptor.data.remove("live_from");
    descriptor.data.remove("print_stale");
    serde_json::to_vec(&(
        &descriptor,
        &song.tempo,
        &song.automation,
        &song.automation_items,
        &song.groups,
        &song.comp_holds,
    ))
    .ok()?
    .hash(&mut hash);
    let mut queue = vec![item.track];
    let mut visited = BTreeSet::new();
    while let Some(id) = queue.pop() {
        if !visited.insert(id) {
            continue;
        }
        let strip = song.mixer.strip(id);
        let upstream = (id != item.track).then_some(&strip);
        let incoming = song.routing.receives(id).collect::<Vec<_>>();
        queue.extend(incoming.iter().map(|s| s.from));
        queue.extend(
            song.tracks
                .all()
                .iter()
                .filter(|t| t.parent == Some(id) && song.routing.parent_send(t.id))
                .map(|t| t.id),
        );
        let fx = song.effects.chain(Owner::Track(id));
        let lanes = song.compings.get(project::lanes::Owner::Track(id));
        serde_json::to_vec(&(id, strip.trim, upstream, incoming, fx, lanes))
            .ok()?
            .hash(&mut hash);
        for original in song.items.on(id).filter(|i| !cache(i)) {
            let takes = song.compings.get(project::lanes::Owner::Item(original.id));
            let inserts = song.effects.chain(Owner::Item(original.id));
            serde_json::to_vec(&(original, takes, inserts)).ok()?.hash(&mut hash);
        }
    }
    Some(item::KindValue::Text(format!("{:016x}", hash.finish())))
}

/// A cache may include a folder sum or receives. Keep those sources
/// playing on their other paths, and keep every post-FX send and ride.
#[cfg(test)]
pub(crate) fn playback(song: &ProjectState, folder: Option<&Path>) -> Option<ProjectState> {
    playback_for_mix(song, folder, &mut Files::default())
}

/// Only supplied prints are independent of all upstream fader settings.
/// Check their availability again even for a fader-only edit.
#[derive(Clone, Default)]
pub(crate) struct Files {
    dependent: bool,
    supplied: std::collections::BTreeMap<std::path::PathBuf, bool>,
}

impl Files {
    pub(crate) fn unchanged(&self) -> bool {
        !self.dependent && self.supplied.iter().all(|(path, present)| path.is_file() == *present)
    }
}

#[test]
fn a_thousand_print_slices_check_one_path_and_notice_a_missing_file() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("print.wav");
    let track = TrackId(1);
    let song = ProjectState::from_parts(
        [track::Track::new(track, "Kit")],
        (1..=1000).map(|id| {
            let ItemAction::AddItem { item } = supplied_print("print.wav".into(), ItemId(id), track, 1.) else {
                unreachable!()
            };
            item
        }),
    );
    let check = || {
        let mut files = Files::default();
        let playback = playback_for_mix(&song, Some(folder.path()), &mut files).unwrap();
        assert_eq!(files.supplied.len(), 1);
        assert!(files.unchanged());
        (playback, files)
    };
    let (missing, files) = check();
    assert!(missing.items.all().is_empty());
    std::fs::write(&path, []).unwrap();
    assert!(!files.unchanged());
    let (present, files) = check();
    assert_eq!(present.items.all().len(), 1000);
    let retained = files.clone();
    std::fs::remove_file(path).unwrap();
    assert!(!files.unchanged());
    assert!(!retained.unchanged());
}

pub(crate) fn playback_for_mix(song: &ProjectState, folder: Option<&Path>, files: &mut Files) -> Option<ProjectState> {
    // An absent file or a muted freeze item reconnects the original.
    if !song.items.all().iter().any(cache) {
        return None;
    }
    // The last available choice still wins. A supplied recording may
    // have been cut into many items, each with its own fades and offset.
    // A generated freeze is valid only for its checked descriptor.
    enum Choice {
        Supplied(media::MediaId),
        Freeze(ItemId),
    }
    let cached: std::collections::BTreeMap<_, _> = song
        .items
        .all()
        .iter()
        .filter(|i| cache(i) && !i.muted)
        .filter_map(|i| {
            let source = AudioItem::from_data(&i.data)?.source;
            let path = folder.unwrap_or(Path::new(".")).join(&source.0);
            let supplied = i.data.get(PRINT) == Some(&item::KindValue::Flag(true));
            // A cut can leave thousands of slices referring to one
            // print. Check each path once for this projection and once
            // per later validation, even for missing media.
            let present = if supplied {
                *files.supplied.entry(path).or_insert_with_key(|path| path.is_file())
            } else {
                files.dependent = true;
                path.is_file()
            };
            if !present || (!supplied && i.data.get(INPUTS)? != &inputs(song, i)?) {
                return None;
            }
            Some((i.track, if supplied { Choice::Supplied(source) } else { Choice::Freeze(i.id) }))
        })
        .collect();

    let mut heard = song.clone();
    heard.items = Items::from_items(
        song.items
            .all()
            .iter()
            .filter(|i| match cached.get(&i.track) {
                None => !cache(i),
                Some(Choice::Freeze(id)) => *id == i.id,
                Some(Choice::Supplied(source)) => {
                    !i.muted
                        && cache(i)
                        && i.data.get(PRINT) == Some(&item::KindValue::Flag(true))
                        && AudioItem::from_data(&i.data).is_some_and(|audio| audio.source == *source)
                }
            })
            .cloned(),
    );
    heard.effects = song.effects.with_owners(|owner| match owner {
        Owner::Track(t) => !cached.contains_key(&t),
        Owner::Item(id) => heard.items.get(id).is_some(),
        _ => true,
    });
    let children = song
        .tracks
        .all()
        .iter()
        .filter(|t| t.parent.is_some_and(|p| cached.contains_key(&p)))
        .map(|t| t.id);
    let off = song.routing.parent_send_off().iter().copied().chain(children);
    let routes = song
        .routing
        .sends()
        .iter()
        .filter(|s| !s.to_track_id().is_some_and(|t| cached.contains_key(&t)))
        .cloned();
    heard.routing = routing::Routing::from_parts(routes, off, &song.tracks);
    for id in cached.into_keys() {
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
        let _job = crate::Activity::start(&self.jobs, "Freezing track");
        let folder = self.session_folder().ok_or("Save the song before freezing a track")?;
        self.freeze_in(track, tail, &folder)
    }

    pub(crate) fn freeze_in(&self, track: TrackId, tail: f64, folder: &Path) -> Result<ItemAction, String> {
        let song = self.project.state();
        let mut item = self.captured(&song, track, tail, folder, render::Tap::PostFx)?;
        item.data.insert(MARK.into(), item::KindValue::Flag(true));
        let source = inputs(&song, &item).ok_or("Cannot identify the freeze inputs")?;
        item.data.insert(INPUTS.into(), source);
        Ok(ItemAction::AddItem { item })
    }

    /// Print a track or a bus, as it leaves its own fader, onto a new track
    /// below it. What is heard stays the same: with `mute_original` the print
    /// takes the track's place on every way out it has, else the print is the
    /// muted one.
    ///
    /// # Errors
    ///
    /// As [`Self::freeze_track`].
    pub fn print_track(&self, track: TrackId, tail: f64, mute_original: bool) -> Result<Vec<ProjectAction>, String> {
        let _job = crate::Activity::start(&self.jobs, "Printing track");
        let folder = self.session_folder().ok_or("Save the song before printing a track")?;
        let song = self.project.state();
        let item = self.captured(&song, track, tail, &folder, render::Tap::PostFader)?;
        printed(&song, track, item, mute_original)
    }

    /// `track` at `at`, from the song's start to its last item's end and
    /// `tail` seconds on, as an item of its own on it.
    fn captured(&self, song: &ProjectState, track: TrackId, tail: f64, folder: &Path, at: render::Tap) -> Result<Item, String> {
        let strip = song.mixer.strip(track);
        if song.tracks.get(track).is_none() {
            return Err("No such track".into());
        }
        if frozen(song, track).is_some() {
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
        let (kind, what) = if at == render::Tap::PostFx {
            ("Freeze", "pre-fader")
        } else {
            ("Print", "post-fader")
        };
        let name = format!("{kind}-{}-{stamp}.wav", track.0);
        let path = folder.join("Media").join(kind).join(&name);
        let point = render::Point { track, at };
        self.session.check_media_folder(folder).map_err(|why| why.to_string())?;
        // The job is the caller's (`Activity`), which can't be stopped.
        let mut work = render_engine::Work::start(None, String::new());
        let printed = render_engine::files::tapped(&*self.mixdown, &[point], 0.0, frames, std::slice::from_ref(&path), None, &mut work);
        if let render_engine::files::OnePass::Cant { why } = printed.map_err(|e| e.to_string())? {
            return Err(format!("No aligned {what} tap: {why}"));
        }
        let mut file = audio_files::wave::Reader::open(&path).map_err(|e| e.to_string())?;
        if file.duration() != frames || file.spec().sample_rate != rate || file.spec().channels != 2 {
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
            return Err(format!("The {what} tap was silent"));
        }
        if self.project.state() != *song {
            return Err("Song changed during freeze. Original kept".into());
        }
        let mut item = AudioItem::new(format!("Media/{kind}/{name}")).item(ItemId(next), track, 0.0, frames as f64 / f64::from(rate));
        if let Ok(losses) = std::fs::read_to_string(path.with_extension("wav.losses.txt")) {
            item.data.insert("freeze_losses".into(), item::KindValue::Text(losses));
        }
        item.timebase = Some(Default::default());
        Ok(item)
    }
}

/// The edits that put `item`, a print of `of` after its fader, on a new
/// track under it (after all that's inside it), in the same folder.
fn printed(song: &ProjectState, of: TrackId, mut item: Item, mute_original: bool) -> Result<Vec<ProjectAction>, String> {
    let tracks = song.tracks.all();
    let original = song.tracks.get(of).ok_or("No such track")?;
    let next = |last: Option<u64>| last.unwrap_or(0).checked_add(1).ok_or("No free number");
    let id = TrackId(next(tracks.iter().map(|track| track.id.0).max())?);
    let mut track = track::Track::new(id, format!("{} print", original.name));
    track.parent = original.parent;
    let inside = |track: TrackId| track == of || song.tracks.is_within(track, of);
    let below = tracks
        .iter()
        .rposition(|track| inside(track.id))
        .map_or(tracks.len(), |last| last + 1);
    let to = u32::try_from(below).map_err(|e| e.to_string())?;
    let parent = track.parent;
    item.track = id;
    let mute = |id| mixer::MixerAction::SetMute {
        id: mixer::StripId::Track(id),
        muted: true,
    };
    let mut edits: Vec<ProjectAction> = vec![
        track::TrackAction::AddTrack { track }.into(),
        track::TrackAction::MoveTrack { id, to, parent }.into(),
        ItemAction::AddItem { item }.into(),
    ];
    if !song.routing.parent_send(of) {
        edits.push(RoutingAction::SetParentSend { track: id, on: false }.into());
    }
    if !mute_original {
        edits.push(mute(id).into());
        return Ok(edits);
    }
    // Its own post-fader sends carry what was printed: the print has them now.
    // (One of channels past the stereo pair isn't in it, and stays.)
    let own = |send: &&routing::Send| {
        send.from == of && send.tap == routing::Tap::PostFader && send.audio.is_some_and(|audio| audio.start == 0 && audio.count <= 2)
    };
    let mut last = song.routing.sends().iter().map(|send| send.id.0).max();
    for send in song.routing.sends().iter().filter(own) {
        if song
            .automation
            .envelopes()
            .iter()
            .any(|envelope| envelope.target.holder == parameters::Holder::Send(send.id.0))
        {
            return Err("A send of this track has automation. Print it muted, or remove the send's automation".into());
        }
        let number = next(last)?;
        last = Some(number);
        let send = routing::Send {
            id: routing::SendId(number),
            from: id,
            ..send.clone()
        };
        edits.push(RoutingAction::AddSend { send }.into());
    }
    // A mute would also silence what leaves from inside a folder, or before
    // its fader (a snare's own reverb): then only the printed ways out close.
    let elsewhere = song
        .routing
        .sends()
        .iter()
        .any(|send| !send.muted && inside(send.from) && !own(&send) && send.to_track_id().is_none_or(|to| !inside(to)));
    if elsewhere {
        edits.push(RoutingAction::SetParentSend { track: of, on: false }.into());
        let open = song.routing.sends().iter().filter(own).filter(|send| !send.muted);
        edits.extend(open.map(|send| RoutingAction::SetSendMute { id: send.id, muted: true }.into()));
    } else {
        edits.push(mute(of).into());
    }
    Ok(edits)
}

#[test]
fn choose_the_last_available_print_then_all_its_unmuted_pieces_on_that_track() {
    let dir = tempfile::tempdir().unwrap();
    for file in ["one.wav", "two.wav"] {
        std::fs::write(dir.path().join(file), []).unwrap();
    }
    let track = TrackId(1);
    let items = [
        (1, "one.wav"),
        (2, "two.wav"),
        (3, "one.wav"),
        (4, "one.wav"),
        (5, "gone.wav"),
        (6, "two.wav"),
    ]
    .map(|(id, file)| {
        let ItemAction::AddItem { mut item } = supplied_print(file.into(), ItemId(id), track, 1.) else {
            unreachable!()
        };
        item.muted = id == 4 || id == 6;
        item.position = id as f64;
        item
    });
    let project = ProjectState::from_parts([track::Track::new(track, "Drums")], items);
    let playing = playback(&project, Some(dir.path())).unwrap();
    assert_eq!(playing.items.on(track).map(|i| i.id).collect::<Vec<_>>(), [ItemId(1), ItemId(3)]);
}
