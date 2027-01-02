//! Where each track's sound goes: audio that reaches nothing and what stops
//! it, tracks not meant for the mix that reach it, and sound arriving twice.

use std::collections::{BTreeMap, BTreeSet};

use audio_item::{AudioItem, ChannelMode};
use automation::Target;
use effect_chains::Owner;
use item::Item;
use mixer::MixerAction;
use project::ProjectState;
use routing::{Destination, RoutingAction, Send, Tap};
use track::TrackId;

use crate::{Finding, Fix, Kind, counted, db, fix, levels::held_at, listed, name};

/// What stops a track's sound.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Stop {
    Muted,
    /// By a VCA it follows.
    MutedByVca,
    MutedByAutomation,
    FaderDown,
    DownByAutomation,
    NoWayOut,
}

/// Why nothing comes out of `track`'s fader, if nothing does.
pub(crate) fn shut(project: &ProjectState, track: TrackId) -> Option<Stop> {
    let strip = project.mixer.strip(track);
    if strip.muted {
        Some(Stop::Muted)
    } else if project.vca_muted(track) {
        Some(Stop::MutedByVca)
    } else if held_at(project, Target::Mute(track)).is_some_and(|muted| muted >= 0.5) {
        Some(Stop::MutedByAutomation)
    } else if strip.gain == 0.0 {
        Some(Stop::FaderDown)
    } else if held_at(project, Target::Volume(track)) == Some(0.0) {
        Some(Stop::DownByAutomation)
    } else {
        None
    }
}

/// Whether `send` carries sound out of its track.
pub(crate) fn carries(project: &ProjectState, send: &Send) -> bool {
    send.audio.is_some()
        && !send.muted
        && send.gain > 0.0
        && held_at(project, Target::SendMute(send.id)).is_none_or(|muted| muted < 0.5)
        && (send.tap != Tap::PostFader || shut(project, send.from).is_none())
}

/// Whether a send lands where it's a key, not sound: past the first pair of a
/// track with an effect that takes one.
fn is_a_key(project: &ProjectState, send: &Send) -> bool {
    let Destination::Track { track, channels } = send.to else {
        return false;
    };
    let chain = project.effects.chain(Owner::Track(track));
    let blocks = chain.into_iter().flat_map(|chain| &chain.lanes).flat_map(|layer| &layer.blocks);
    channels.start >= effect_keying::ASIDE.start && blocks.into_iter().any(signal::Block::takes_a_key)
}

/// Whether `track`'s sound arrives at the master, or with `outputs` at any
/// output at all, whatever is soloed.
pub(crate) fn reaches(project: &ProjectState, track: TrackId, outputs: bool) -> bool {
    fn from(project: &ProjectState, track: TrackId, outputs: bool, seen: &mut BTreeSet<TrackId>) -> bool {
        if !seen.insert(track) || project.mixer.in_a_muted_folder(&project.tracks, track) {
            return false;
        }
        let up = project.routing.parent_send(track) && shut(project, track).is_none();
        let parent = project.tracks.get(track).and_then(|track| track.parent);
        if up && parent.is_none_or(|parent| from(project, parent, outputs, seen)) {
            return true;
        }
        let sends: Vec<&Send> = project.routing.sends_from(track).filter(|send| carries(project, send)).collect();
        sends.into_iter().any(|send| match send.to {
            Destination::Hardware { .. } => outputs,
            Destination::Track { track: to, .. } => !is_a_key(project, send) && from(project, to, outputs, seen),
        })
    }
    from(project, track, outputs, &mut BTreeSet::new())
}

/// The track whose mute, fader or missing way out stops `track`.
fn stopped_by(project: &ProjectState, track: TrackId) -> (TrackId, Stop) {
    let mut at = track;
    for _ in 0..=project.tracks.all().len() {
        let folders = core::iter::successors(project.tracks.get(at).and_then(|track| track.parent), |id| {
            project.tracks.get(*id)?.parent
        });
        if let Some(stop) = shut(project, at) {
            return (at, stop);
        }
        // The outermost: unmuted, one inside it may still be.
        let muted = folders
            .take(project.tracks.all().len())
            .filter(|id| project.mixer.strip(*id).muted)
            .last();
        if let Some(folder) = muted {
            return (folder, Stop::Muted);
        }
        let parent = project.tracks.get(at).and_then(|track| track.parent);
        let on = project.routing.sends_from(at).find_map(|send| match send.to {
            Destination::Track { track, .. } if carries(project, send) && !is_a_key(project, send) => Some(track),
            _ => None,
        });
        match (project.routing.parent_send(at), parent, on) {
            (true, Some(next), _) | (false, _, Some(next)) => at = next,
            _ => break,
        }
    }
    (at, Stop::NoWayOut)
}

/// The audio a track plays itself: not muted, and not a take left aside.
pub(crate) fn audio(project: &ProjectState) -> BTreeMap<TrackId, Vec<(&Item, AudioItem)>> {
    let mut all: BTreeMap<TrackId, Vec<(&Item, AudioItem)>> = BTreeMap::new();
    for item in project.items.all().iter().filter(|item| !item.muted) {
        let Some(audio) = AudioItem::from_data(&item.data).filter(|audio| audio.gain > 0.0) else {
            continue;
        };
        if project.is_heard(item) {
            all.entry(item.track).or_default().push((item, audio));
        }
    }
    all
}

/// The word in `name` that says it isn't for the mix. "Click" and "cue" only
/// as the whole name: a kick's click is a microphone.
fn not_for_the_mix(name: &str) -> Option<&'static str> {
    let name = name.to_lowercase();
    let mut words = name.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty());
    let whole: String = name.chars().filter(|c| c.is_alphabetic()).collect();
    match whole.as_str() {
        "click" | "clicktrack" | "metronome" => return Some("click"),
        "cue" | "cues" | "cuetrack" => return Some("cue"),
        "guide" | "guides" | "guidetrack" => return Some("guide"),
        _ => {}
    }
    words.find_map(|word| match word {
        "trigger" | "triggers" | "trig" | "trigs" => Some("trigger"),
        "guide" | "guides" => Some("guide"),
        _ => None,
    })
}

/// Whether `track`, or a folder it's in, is named as something kept beside the
/// mix: another take, an old one, a print, a reference to compare with.
fn set_aside(project: &ProjectState, track: TrackId) -> bool {
    const WORDS: [&str; 24] = [
        "alt",
        "alts",
        "alternate",
        "alternates",
        "alternative",
        "alternatives",
        "old",
        "unused",
        "spare",
        "spares",
        "backup",
        "backups",
        "scratch",
        "demo",
        "demos",
        "ref",
        "refs",
        "reference",
        "references",
        "print",
        "prints",
        "di",
        "dupe",
        "copy",
    ];
    let named = |name: &str| {
        let name = name.to_lowercase();
        name.split(|c: char| !c.is_alphanumeric()).any(|word| WORDS.contains(&word))
    };
    core::iter::successors(Some(track), |id| project.tracks.get(*id)?.parent)
        .take(project.tracks.all().len())
        .any(|id| project.tracks.get(id).is_some_and(|track| named(&track.name)))
}

/// Those with audio that isn't heard, in a line: they're not listed.
pub(crate) fn aside(project: &ProjectState) -> Option<String> {
    let audio = audio(project);
    let unheard = audio
        .into_keys()
        .filter(|id| set_aside(project, *id) && marked(project, *id).is_none() && !reaches(project, *id, true));
    let names: Vec<String> = unheard.map(|id| name(project, id)).collect();
    (!names.is_empty()).then(|| {
        format!(
            "Not heard, and not listed because they're named as set aside (alt, old, print, reference…): {}",
            listed(&names)
        )
    })
}

/// It, or a folder it's in, named so: the outermost.
pub(crate) fn marked(project: &ProjectState, track: TrackId) -> Option<(TrackId, &'static str)> {
    core::iter::successors(Some(track), |id| project.tracks.get(*id)?.parent)
        .take(project.tracks.all().len())
        .filter_map(|id| Some((id, not_for_the_mix(&project.tracks.get(id)?.name)?)))
        .last()
}

pub(crate) fn check(project: &ProjectState) -> Vec<Finding> {
    let audio = audio(project);
    let mut found: Vec<Finding> = solo(project).into_iter().collect();
    found.extend(unheard(project, &audio));
    found.extend(reached(project, &audio));
    found.extend(twice(project));
    found.extend(copies(project, &audio));
    found
}

fn solo(project: &ProjectState) -> Option<Finding> {
    let tracks = project.tracks.all().iter().map(|track| track.id);
    let soloed: Vec<TrackId> = tracks.filter(|id| project.mixer.strip(*id).soloed).collect();
    (!soloed.is_empty()).then(|| {
        let names: Vec<String> = soloed.iter().map(|id| name(project, *id)).collect();
        let off: Vec<_> = soloed
            .iter()
            .map(|id| MixerAction::SetSolo { id: *id, soloed: false }.into())
            .collect();
        Finding {
            key: "solo".into(),
            kind: Kind::SoloOn,
            slot: None,
            what: format!("Solo is on: {}", listed(&names)),
            why: "While anything is soloed, the rest of the mix isn't heard as it will be.".into(),
            fix: fix("Turn solo off", &off),
            tracks: soloed,
            intended: false,
        }
    })
}

/// Audio that reaches nothing, one finding for each thing that stops it.
fn unheard(project: &ProjectState, audio: &BTreeMap<TrackId, Vec<(&Item, AudioItem)>>) -> Vec<Finding> {
    let mut by: BTreeMap<(TrackId, Stop), Vec<TrackId>> = BTreeMap::new();
    for track in audio.keys().copied() {
        // Doing what its name says; or there to open a gate.
        let keys = || {
            project
                .routing
                .sends_from(track)
                .any(|send| carries(project, send) && is_a_key(project, send))
        };
        let of_the_players = project.routing.ears().tracks.contains(&track);
        if marked(project, track).is_some() || of_the_players || set_aside(project, track) || reaches(project, track, true) {
            continue;
        }
        let (at, stop) = stopped_by(project, track);
        if stop == Stop::NoWayOut && keys() {
            continue;
        }
        by.entry((at, stop)).or_default().push(track);
    }
    let one = |((at, stop), tracks): ((TrackId, Stop), Vec<TrackId>)| {
        let stopper = name(project, at);
        let alone = tracks == [at];
        let (is, open): (&str, Option<Fix>) = match stop {
            Stop::Muted => (
                "is muted",
                fix(
                    format!("Unmute {stopper}"),
                    &[MixerAction::SetMute {
                        id: at.into(),
                        muted: false,
                    }
                    .into()],
                ),
            ),
            Stop::MutedByVca => ("is muted by a VCA it follows", None),
            Stop::MutedByAutomation => ("is muted by its automation from start to end", None),
            // At what level it should be nobody here knows.
            Stop::FaderDown => ("has its fader all the way down", None),
            Stop::DownByAutomation => ("is held silent by its volume automation from start to end", None),
            Stop::NoWayOut => (
                "has no way out: it isn't sent to its folder or the master, nor anywhere that's heard",
                project
                    .routing
                    .sends_from(at)
                    .next()
                    .is_none()
                    .then(|| {
                        fix(
                            format!("Send {stopper} to its folder or the master"),
                            &[RoutingAction::SetParentSend { track: at, on: true }.into()],
                        )
                    })
                    .flatten(),
            ),
        };
        let what = if alone {
            format!("{stopper} isn't heard: it {is}")
        } else {
            let names: Vec<String> = tracks.iter().map(|id| name(project, *id)).collect();
            format!(
                "{} aren't heard, as {stopper} {is}: {}",
                counted(tracks.len(), "track"),
                listed(&names)
            )
        };
        // A way out that's missing says itself what's wrong; the rest may be
        // wanted so, and only who mixed it knows.
        let asks = if stop == Stop::NoWayOut { "" } else { ". Is that meant?" };
        let items: usize = tracks.iter().map(|id| audio[id].len()).sum();
        let mut all = vec![at];
        all.extend(tracks.iter().copied().filter(|id| *id != at));
        Finding {
            key: format!(
                "not_heard:{}:{}",
                at.0,
                tracks.iter().map(|id| id.0.to_string()).collect::<Vec<_>>().join(",")
            ),
            kind: Kind::NotHeard,
            slot: None,
            what: what.replace("1 track aren't", "1 track isn't") + asks,
            why: format!(
                "{} {} on it, and none of it arrives at the master or an output.",
                counted(items, "audio item"),
                if items == 1 { "plays" } else { "play" }
            ),
            fix: open,
            tracks: all,
            intended: false,
        }
    };
    by.into_iter().map(one).collect()
}

/// A trigger, a guide, a click or a cue that reaches the master.
fn reached(project: &ProjectState, audio: &BTreeMap<TrackId, Vec<(&Item, AudioItem)>>) -> Vec<Finding> {
    let mut by: BTreeMap<(TrackId, &str), Vec<TrackId>> = BTreeMap::new();
    let sounds = |id: TrackId| {
        let chain = project.effects.chain(Owner::Track(id));
        let blocks = chain.into_iter().flat_map(|chain| &chain.lanes).flat_map(|layer| &layer.blocks);
        // An instrument of ours that plays a click or a guide.
        audio.contains_key(&id)
            || blocks
                .into_iter()
                .any(|block| block.kind.processor().id == "guide" && !block.is_off())
    };
    for track in project.tracks.all().iter().map(|track| track.id).filter(|id| sounds(*id)) {
        if let Some(named) = marked(project, track)
            && reaches(project, track, false)
        {
            by.entry(named).or_default().push(track);
        }
    }
    let one = |((at, word), tracks): ((TrackId, &str), Vec<TrackId>)| {
        let named = name(project, at);
        // Off its folder or the master it still opens what it keys. Only where
        // that's its one way there.
        let cut: Vec<_> = tracks
            .iter()
            .map(|track| RoutingAction::SetParentSend { track: *track, on: false }.into())
            .collect();
        let works = project
            .apply_all(&cut)
            .is_ok_and(|then| tracks.iter().all(|track| !reaches(&then, *track, false)));
        Finding {
            key: format!("not_for_the_mix:{}", at.0),
            kind: Kind::NotForTheMix,
            slot: None,
            what: format!("{named} reaches the master"),
            why: format!(
                "It's named as a {word} track, and its sound is in the mix. Cut off from the master, it still does what it's sent elsewhere for."
            ),
            fix: works.then(|| fix(format!("Take {named} out of the mix"), &cut)).flatten(),
            tracks: core::iter::once(at).chain(tracks.into_iter().filter(|id| *id != at)).collect(),
            intended: false,
        }
    };
    by.into_iter().map(one).collect()
}

/// Whether nothing on `track` changes what goes through it.
pub(crate) fn is_plain(project: &ProjectState, track: TrackId) -> bool {
    project.effects.chain(Owner::Track(track)).is_none_or(|chain| {
        let mut blocks = chain
            .lanes
            .iter()
            .flat_map(|layer| layer.blocks.iter().map(move |block| (layer, block)));
        blocks.all(|(layer, block)| chain.is_block_off(layer, block))
    })
}

/// Two ways out of one track with the same sound on them, both in the mix.
fn twice(project: &ProjectState) -> Vec<Finding> {
    let mut found = Vec::new();
    for track in project.tracks.all() {
        let sends: Vec<(&Send, TrackId)> = project
            .routing
            .sends_from(track.id)
            .filter(|send| carries(project, send) && !is_a_key(project, send))
            .filter_map(|send| Some((send, send.to_track_id()?)))
            .filter(|(_, to)| reaches(project, *to, false))
            .collect();
        let up = project.routing.parent_send(track.id) && shut(project, track.id).is_none() && reaches(project, track.id, false);
        let from = name(project, track.id);
        let mut said: BTreeSet<routing::SendId> = BTreeSet::new();
        let mut say = |send: &Send, to: TrackId, other: String, why: String| {
            if !said.insert(send.id) {
                return;
            }
            let onto = name(project, to);
            found.push(Finding {
                key: format!("doubled:send:{}", send.id.0),
                kind: Kind::Doubled,
                tracks: vec![track.id, to],
                slot: None,
                what: format!("{from} arrives twice: {other}, and through its send to {onto}"),
                why,
                fix: None,
                intended: false,
            });
        };
        // An instrument's own output, on two tracks that are both heard.
        for (at, (send, to)) in sends.iter().enumerate() {
            let Some(channels) = send.audio.filter(|channels| channels.start > 0) else {
                continue;
            };
            let Some((_, first)) = sends[..at]
                .iter()
                .find(|(other, _)| other.audio.is_some_and(|other| other.meet(channels)))
            else {
                continue;
            };
            let pair = format!("{}-{}", channels.start + 1, channels.start + channels.count);
            say(
                send,
                *to,
                format!("its outputs {pair} through {}", name(project, *first)),
                "Both tracks play one output of the same instrument, so it's up to 6 dB louder than either fader says.".into(),
            );
        }
        // Beside its own way out, a copy nothing is done to: on the same
        // folder (or the master), straight or through a track with no effect.
        for (send, to) in sends
            .iter()
            .filter(|(send, _)| send.audio.is_some_and(|channels| channels.start == 0))
        {
            let folder = |id: TrackId| project.tracks.get(id).and_then(|track| track.parent);
            let above: Vec<TrackId> = core::iter::successors(folder(track.id), |id| folder(*id))
                .take(project.tracks.all().len())
                .collect();
            let onto_its_own = above.contains(to);
            let untouched = is_plain(project, *to) && (folder(*to).is_none() || above.contains(&folder(*to).expect("there")));
            if up && (onto_its_own || untouched) {
                say(
                    send,
                    *to,
                    "through its own output".into(),
                    if onto_its_own {
                        "It already plays into that folder, and the send adds the same sound there again, up to 6 dB louder.".into()
                    } else {
                        "No effect is on there to make it another sound, so the send only adds the same again, up to 6 dB louder.".into()
                    },
                );
            }
        }
    }
    found
}

/// The same recording on two tracks at the same moment, nothing done to
/// either.
fn copies(project: &ProjectState, audio: &BTreeMap<TrackId, Vec<(&Item, AudioItem)>>) -> Vec<Finding> {
    /// Apart by less than this, seconds, they add up as one.
    const TOGETHER: f64 = 0.001;
    let heard: Vec<TrackId> = audio
        .keys()
        .copied()
        .filter(|id| is_plain(project, *id) && marked(project, *id).is_none() && reaches(project, *id, false))
        .collect();
    // Of each recording: where its start is on the song's line, and who plays it.
    let mut by: BTreeMap<(&str, i64), Vec<(TrackId, &Item, ChannelMode)>> = BTreeMap::new();
    for id in heard {
        for (item, sound) in &audio[&id] {
            let start = item.position - item.offset / item.rate.max(1e-6);
            let side = sound.channels;
            by.entry((sound_source(item), (start / TOGETHER).round() as i64))
                .or_default()
                .push((id, item, side));
        }
    }
    // Every set of tracks playing one recording together, once, however many
    // times they do.
    let mut sets: BTreeMap<BTreeSet<TrackId>, (usize, String)> = BTreeMap::new();
    for ((source, _), plays) in &by {
        let mut groups: Vec<Vec<&(TrackId, &Item, ChannelMode)>> = Vec::new();
        for one in plays {
            let (_, item, side) = one;
            let joins = |(_, first, other): &(TrackId, &Item, ChannelMode)| {
                let over = first.position < item.end() && item.position < first.end();
                let alike = first.rate == item.rate && first.pitch == item.pitch && first.reversed == item.reversed && side == other;
                over && alike && audio_item::inverted(&first.data) == audio_item::inverted(&item.data)
            };
            match groups.iter_mut().find(|group| joins(group[0])) {
                Some(group) => group.push(one),
                None => groups.push(vec![one]),
            }
        }
        for group in groups {
            let tracks: BTreeSet<TrackId> = group.iter().map(|(track, ..)| *track).collect();
            if tracks.len() > 1 {
                let file = source.rsplit(['/', '\\']).next().unwrap_or(source).to_owned();
                sets.entry(tracks).or_insert((0, file)).0 += 1;
            }
        }
    }
    let one = |(tracks, (times, file)): (BTreeSet<TrackId>, (usize, String))| {
        let names: Vec<String> = tracks.iter().map(|id| name(project, *id)).collect();
        let louder = db(tracks.len() as f64);
        Finding {
            key: format!(
                "doubled:audio:{}",
                tracks.iter().map(|id| id.0.to_string()).collect::<Vec<_>>().join(":")
            ),
            kind: Kind::Doubled,
            slot: None,
            what: match names.as_slice() {
                [a, b] => format!("{a} and {b} play the same recording at the same time"),
                all => format!("{} tracks play the same recording at the same time: {}", all.len(), listed(all)),
            },
            why: format!(
                "{} on each ({file}), none with an effect on, so together it's up to {louder:.0} dB louder than one.",
                counted(times, "item")
            ),
            fix: None,
            tracks: tracks.into_iter().collect(),
            intended: false,
        }
    };
    sets.into_iter().map(one).collect()
}

/// What an audio item plays.
fn sound_source(item: &Item) -> &str {
    match item.data.get(audio_item::SOURCE) {
        Some(item::KindValue::Text(source)) => source,
        _ => "",
    }
}
