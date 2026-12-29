//! An edit group made from a folder of a song: every track under it that
//! holds anything, each a source for the class its name and folders say
//! (`Trig` under `Snare` is the snare's key), read against a preset.

use editing::{ClassLabel, EditGroup, EditGroupId, GroupTrack, KitKind, Preset, kit_kind_of};
use track::{Track, TrackId, Tracks};

use crate::{class_of_any_token, class_of_name, is_group_folder, is_key_name, is_parked_name, lane_of_track, presets, score_group};

/// `track`'s folders, nearest first, up to `top` (left out).
fn folders<'a>(tracks: &'a Tracks, track: TrackId, top: TrackId) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut at = tracks.get(track).and_then(|t| t.parent);
    // A song's tree is no deeper than its tracks are many.
    for _ in 0..tracks.all().len() {
        let Some(parent) = at.filter(|id| *id != top).and_then(|id| tracks.get(id)) else {
            break;
        };
        out.push(parent.name.as_str());
        at = parent.parent;
    }
    out
}

fn is_under(tracks: &Tracks, track: TrackId, folder: TrackId) -> bool {
    core::iter::successors(tracks.get(track), |t| tracks.get(t.parent?))
        .skip(1)
        .take(tracks.all().len())
        .any(|t| t.id == folder)
}

/// The class a track is a source for: the one its lane's, named by the
/// track (`T1 Trig` under `Toms` is tom 1's), else by its nearest folder.
fn class_of_track(preset: &Preset, name: &str, folders: &[&str]) -> Option<ClassLabel> {
    let lane = lane_of_track(preset, name, folders)?;
    core::iter::once(name)
        .chain(folders.iter().copied())
        .flat_map(|name| [class_of_any_token(preset, name), class_of_name(preset, name)])
        .flatten()
        .find(|class| preset.lane_of(&class.label) == lane)
        .map_or_else(|| Some(lane.clone()), |class| Some(class.label.clone()))
}

/// Whether a folder's name says it's percussion, however many there are of
/// them (`Percussion 2`, `Aux Perc`), and nothing of a kit.
#[must_use]
pub fn is_percussion_folder(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let is_any = |of: &[&str]| name.split(|c: char| !c.is_alphanumeric()).any(|word| of.contains(&word));
    is_any(&["perc", "percs", "percussion"]) && !is_any(&["drum", "drums", "kit", "drumkit"])
}

/// Whether a word for a kit's drum is in `name`: a clap beside its snare is
/// the snare's, one by itself is clapped by hand; and a stomp is no tom.
fn is_a_drums(drums: &Preset, name: &str) -> bool {
    let mut name = name.to_ascii_lowercase();
    for hidden in ["clap", "stomp", "bottom"] {
        name = name.replace(hidden, "");
    }
    let mut words = drums.classes.iter().flat_map(|class| &class.contains);
    words.any(|word| name.contains(word.as_str()))
}

/// Whether a name is of what's played over a kit, not in it: percussion, a
/// shaker, a tambourine, hands. (A cowbell or a block may be on the kit.)
fn is_overdubbed(name: &str) -> bool {
    let by_hand = ["Shaker", "Tambourine", "Claps", "Congas", "Bongos", "Djembe", "Cajon", "Stomps"];
    let class = class_of_name(&presets::percussion(), name).is_some_and(|class| by_hand.contains(&class.label.as_str()));
    is_percussion_folder(name) || (class && !is_a_drums(&presets::drums(), name) && !made_of_a_kit(name))
}

/// The folders `track` is in, nearest first.
fn above(tracks: &Tracks, track: TrackId) -> Vec<&Track> {
    let up = |t: &&Track| tracks.get(t.parent?);
    std::iter::successors(tracks.get(track), up)
        .skip(1)
        .take(tracks.all().len())
        .collect()
}

/// Whether `track` is a part of one of a kit's drums (a snare's clap) or of
/// what is made of them, by the folders between it and the kit's. In no
/// kit, a folder's name (the song's, say) tells nothing.
fn is_of_a_drum(tracks: &Tracks, track: TrackId) -> bool {
    let drums = presets::drums();
    let above = above(tracks, track);
    let is_kit = |t: &&Track| {
        let last = t.name.split_whitespace().next_back().map(str::to_ascii_lowercase);
        last.is_some_and(|word| ["kit", "drumkit", "drums"].contains(&word.as_str()))
    };
    let kit = above.iter().position(|t| is_group_folder(&drums, &t.name));
    let within = &above[..kit.or_else(|| above.iter().rposition(is_kit)).unwrap_or(0)];
    let is_drum = |t: &&Track| !is_percussion_folder(&t.name) && (is_a_drums(&drums, &t.name) || made_of_a_kit(&t.name));
    within.iter().any(is_drum)
}

/// Whether `track` (or a folder) was played over a kit whose folder it may
/// be in: by its own name, unless it's a part of one of the kit's drums.
fn is_overdub(tracks: &Tracks, track: TrackId) -> bool {
    tracks.get(track).is_some_and(|t| is_overdubbed(&t.name)) && !is_of_a_drum(tracks, track)
}

/// Whether `track` was played over a kit, not in it, by its name or a
/// folder's it's in.
#[must_use]
pub fn is_played_over(tracks: &Tracks, track: TrackId) -> bool {
    is_overdub(tracks, track) || above(tracks, track).iter().any(|t| is_overdub(tracks, t.id))
}

/// Whether `track` is percussion by its own name or a folder it's in: also
/// what may be on a kit, a cowbell.
#[must_use]
pub fn is_percussion(tracks: &Tracks, track: TrackId) -> bool {
    let named = |t: &Track| {
        class_of_name(&presets::percussion(), &t.name).is_some() && !is_a_drums(&presets::drums(), &t.name) && !made_of_a_kit(&t.name)
    };
    is_played_over(tracks, track) || (tracks.get(track).is_some_and(named) && !is_of_a_drum(tracks, track))
}

/// Whether a name says it's made of a kit's performance (its samples, its
/// triggers) or hears it whole (its rooms).
fn made_of_a_kit(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let of = |word: &str| ["room", "rooms", "samples", "triggers"].contains(&word);
    kit_kind_of(&name, false) != KitKind::Mic || name.split(|c: char| !c.is_alphanumeric()).any(of)
}

/// `mics` by performance: those recorded in one pass (an item of each
/// starts and ends with one of the other's) stay together, in their order;
/// what was overdubbed is by itself. `spans` is from where to where each
/// item of a track is.
#[must_use]
pub fn performances(mics: &[GroupTrack], spans: &dyn Fn(TrackId) -> Vec<(f64, f64)>) -> Vec<Vec<GroupTrack>> {
    let mut out: Vec<(Vec<GroupTrack>, Vec<(f64, f64)>)> = Vec::new();
    for mic in mics {
        let of_it = spans(mic.track);
        let together = |spans: &[(f64, f64)]| of_it.iter().any(|a| spans.iter().any(|b| is_one_pass(*a, *b)));
        let (with, apart): (Vec<_>, Vec<_>) = out.into_iter().partition(|(_, spans)| together(spans));
        out = apart;
        let mut joined = (Vec::new(), Vec::new());
        for (mics, spans) in with {
            joined.0.extend(mics);
            joined.1.extend(spans);
        }
        joined.0.push(mic.clone());
        joined.1.extend(of_it);
        out.push(joined);
    }
    out.sort_by_key(|(of, _)| of.first().and_then(|first| mics.iter().position(|mic| mic.track == first.track)));
    out.into_iter().map(|(mics, _)| mics).collect()
}

/// Two items recorded together start and end together.
fn is_one_pass(a: (f64, f64), b: (f64, f64)) -> bool {
    const SAME: f64 = 0.010;
    (a.0 - b.0).abs() < SAME && (a.1 - b.1).abs() < SAME
}

/// The folder of `tracks` that is the whole kit, if there is one: named so
/// by the preset, the one with the most detected classes under it.
#[must_use]
pub fn kit_folder(preset: &Preset, tracks: &Tracks) -> Option<TrackId> {
    let is_folder = |id: TrackId| tracks.all().iter().any(|t| t.parent == Some(id));
    tracks
        .all()
        .iter()
        .filter(|t| is_group_folder(preset, &t.name) && is_folder(t.id))
        .map(|folder| {
            let under: Vec<(&str, bool)> = tracks
                .all()
                .iter()
                .filter(|t| is_under(tracks, t.id, folder.id))
                .map(|t| (t.name.as_str(), is_folder(t.id)))
                .collect();
            (folder.id, score_group(preset, &under))
        })
        .filter(|(_, score)| score.lanes > 0)
        .max_by_key(|(_, score)| (score.lanes, score.sub_folders, score.members))
        .map(|(id, _)| id)
}

/// The folders whose hits are found and cut as one: a drum kit's (named one,
/// or with a kick, a snare or a tom right in it) and percussion's. A drum's
/// own folder inside a kit's isn't one, and nor is the band's around it.
#[must_use]
pub fn hit_folders(tracks: &Tracks) -> Vec<TrackId> {
    let (drums, percussion) = (presets::drums(), presets::percussion());
    let is_named = |t: &Track| is_group_folder(&drums, &t.name);
    let is_drum = |t: &Track| {
        let is_of = |preset| class_of_name(preset, &t.name).is_some_and(|class| class.detects);
        !is_named(t) && !is_percussion_folder(&t.name) && is_of(&drums) && !is_of(&percussion)
    };
    let mut found: Vec<TrackId> = Vec::new();
    // A folder comes before what's in it.
    for track in tracks.all() {
        let mut inside = tracks.all().iter().filter(|t| t.parent == Some(track.id)).peekable();
        if inside.peek().is_none() {
            continue;
        }
        let in_a_kit = || found.iter().any(|kit| is_under(tracks, track.id, *kit));
        if is_percussion_folder(&track.name) || !in_a_kit() && (is_named(track) || inside.any(is_drum)) {
            found.push(track.id);
        }
    }
    found
}

/// What `folder` (a track on its own as well) is edited as: a drum kit when
/// it's named one or has a kick, a snare or a tom in it, else (or when it's
/// named percussion) percussion.
#[must_use]
pub fn preset_of(tracks: &Tracks, folder: TrackId) -> Preset {
    let (drums, percussion) = (presets::drums(), presets::percussion());
    let within = || tracks.all().iter().filter(|t| t.id == folder || is_under(tracks, t.id, folder));
    let named = |preset: &Preset, name: &str| class_of_name(preset, name).is_some_and(|class| class.detects);
    // A clap is a snare's in a kit, its own instrument out of one.
    if tracks.get(folder).is_some_and(|t| is_percussion_folder(&t.name)) {
        return percussion;
    }
    let is_kit = tracks.get(folder).is_some_and(|t| is_group_folder(&drums, &t.name));
    let kit = is_kit || within().any(|t| named(&drums, &t.name) && !named(&percussion, &t.name));
    if kit { drums } else { percussion }
}

/// The folders and tracks under a drum kit's `folder` that aren't its mics:
/// percussion, played apart from the kit, and every played kit but the first of those
/// with the most drums (an electronic one beside the real one). A kit of
/// samples, triggers or rooms is the same performance, and stays.
fn not_its_own(preset: &Preset, tracks: &Tracks, folder: TrackId) -> Vec<TrackId> {
    if preset.name != "drums" {
        return Vec::new();
    }
    let is_folder = |id: TrackId| tracks.all().iter().any(|t| t.parent == Some(id));
    let overdubs = tracks
        .all()
        .iter()
        .filter(|t| is_under(tracks, t.id, folder) && is_overdub(tracks, t.id));
    let under = || tracks.all().iter().filter(|t| is_folder(t.id) && is_under(tracks, t.id, folder));
    let is_kit = |name: &str| {
        name.to_ascii_lowercase()
            .split_whitespace()
            .next_back()
            .is_some_and(|word| word == "kit" || word == "drumkit")
    };
    let drums_in = |kit: TrackId| {
        let inside: Vec<(&str, bool)> = tracks
            .all()
            .iter()
            .filter(|t| is_under(tracks, t.id, kit))
            .map(|t| (t.name.as_str(), is_folder(t.id)))
            .collect();
        score_group(preset, &inside).lanes
    };
    let played = |kit: &Track| {
        let mut drums = tracks.all().iter().filter(|t| !is_folder(t.id) && is_under(tracks, t.id, kit.id));
        let struck = |name: &str| class_of_name(preset, name).is_some_and(|class| class.detects);
        !made_of_a_kit(&kit.name) && drums.any(|t| struck(&t.name) && !made_of_a_kit(&t.name))
    };
    let kits: Vec<(TrackId, usize)> = under()
        .filter(|t| is_kit(&t.name) && played(t))
        .map(|t| (t.id, drums_in(t.id)))
        .collect();
    let most = kits.iter().map(|(_, drums)| *drums).max();
    let first = kits.iter().find(|(_, drums)| Some(*drums) == most).map(|(id, _)| *id);
    let others = kits.iter().map(|(id, _)| *id).filter(|id| Some(*id) != first);
    // One inside the first is a part of it.
    let others = others.filter(|id| first.is_none_or(|first| !is_under(tracks, *id, first) && !is_under(tracks, first, *id)));
    overdubs.map(|t| t.id).chain(others).collect()
}

/// The folder `group`'s tracks are all in, the nearest.
#[must_use]
pub fn folder_of(group: &EditGroup, tracks: &Tracks) -> Option<TrackId> {
    let first = group.tracks.first()?.track;
    let holds_all = |folder: &TrackId| group.tracks.iter().all(|member| is_under(tracks, member.track, *folder));
    above(tracks, first).iter().map(|folder| folder.id).find(holds_all)
}

/// The tracks under `folder` that `holds` says join `group`: as
/// [`group_of_folder`] would choose them, but beside a track of the group's
/// already, in percussion or another kit too.
#[must_use]
pub fn joining(group: &EditGroup, tracks: &Tracks, folder: TrackId, holds: &dyn Fn(TrackId) -> bool) -> Vec<GroupTrack> {
    let mut apart = not_its_own(&group.preset, tracks, folder);
    let parent = |track| tracks.get(track).and_then(|t| t.parent);
    apart.retain(|other| {
        // One in it already, or a part beside percussion that is.
        let in_it = |member: &GroupTrack| member.track == *other || is_under(tracks, member.track, *other);
        let beside = |member: &GroupTrack| parent(member.track) == parent(*other) && is_played_over(tracks, member.track);
        !group
            .tracks
            .iter()
            .any(|member| in_it(member) || (is_played_over(tracks, *other) && beside(member)))
    });
    mics(&group.preset, tracks, folder, &apart, holds)
}

/// The tracks under `folder`, not a folder and not under any of `apart`,
/// that hold anything, with their classes, keys and kinds.
fn mics(preset: &Preset, tracks: &Tracks, folder: TrackId, apart: &[TrackId], holds: &dyn Fn(TrackId) -> bool) -> Vec<GroupTrack> {
    let is_folder = |id: TrackId| tracks.all().iter().any(|t| t.parent == Some(id));
    tracks
        .all()
        .iter()
        .filter(|t| !is_folder(t.id) && (t.id == folder || is_under(tracks, t.id, folder)))
        .filter(|t| !apart.iter().any(|other| t.id == *other || is_under(tracks, t.id, *other)))
        .filter(|t| holds(t.id))
        .map(|t| {
            let class = class_of_track(preset, &t.name, &folders(tracks, t.id, folder)).filter(|_| !is_parked_name(preset, &t.name));
            GroupTrack {
                key: is_key_name(preset, &t.name),
                kind: Some(kit_kind_of(&t.name, false)),
                ..GroupTrack::new(t.id, class)
            }
        })
        .collect()
}

/// The edit group of everything under `folder`: its tracks that hold
/// anything (`holds`) and aren't folders, with their classes, keys and
/// kinds. A drum kit's leaves out percussion and other kits in folders of
/// their own. Its lanes aren't set up, and it's quantized as an editor
/// would: to the planned lines, on sixteenths where told a grid.
#[must_use]
pub fn group_of_folder(id: EditGroupId, preset: Preset, tracks: &Tracks, folder: TrackId, holds: &dyn Fn(TrackId) -> bool) -> EditGroup {
    let members = mics(&preset, tracks, folder, &not_its_own(&preset, tracks, folder), holds);
    let name = tracks.get(folder).map_or_else(String::new, |t| t.name.clone());
    let group = EditGroup::new(id, name, preset);
    EditGroup {
        tracks: members,
        settings: group.settings.with(&editing::Patch {
            target: Some(editing::Target::Planned),
            grid: Some(16),
            ..editing::Patch::default()
        }),
        ..group
    }
}
