//! Levels that aren't where they appear: a fader or a pan its automation
//! holds elsewhere from start to end, and a kit's sample outputs away from
//! the balance their preset plays.

use automation::{Mode, Target};
use effect_chains::Owner;
use parameters::{Address, Holder, strip};
use project::ProjectState;
use routing::{Destination, Send};
use track::TrackId;

use crate::{Finding, Kind, db, listed, name, ways::carries};

/// Less than this from where it appears, dB, isn't worth a line.
const AWAY_DB: f64 = 0.5;
/// A pan moved by less, −1 to 1, isn't heard.
const AWAY_PAN: f64 = 0.05;
/// How far a sample output is from its preset before it's said, dB.
const SAMPLE_AWAY_DB: f64 = 6.0;

/// The one value the envelope at `target` plays from start to end; none when
/// it has none that plays, or one that moves.
pub(crate) fn held_at(project: &ProjectState, target: Target) -> Option<f64> {
    held_on(project, &target.address())
}

fn held_on(project: &ProjectState, address: &Address) -> Option<f64> {
    let envelope = project.automation.on(address).filter(|envelope| project.plays(envelope))?;
    // Automation items play something of their own over it.
    if project.automation_items.on(envelope.id).next().is_some() {
        return None;
    }
    let first = envelope.points.first()?.value;
    envelope
        .points
        .iter()
        .all(|point| (point.value - first).abs() < 1e-6)
        .then_some(first)
}

pub(crate) fn check(project: &ProjectState) -> Vec<Finding> {
    let mut found = Vec::new();
    for track in project.tracks.all() {
        let called = name(project, track.id);
        found.extend(fader(
            project,
            Holder::Track(track.id.0),
            &called,
            project.mixer.strip(track.id).gain,
        ));
        found.extend(pan(project, track.id, &called));
    }
    found.extend(samples(project));
    found
}

/// A fader that stays where it's put while its envelope holds the level at
/// another: only in trim/read, as in the other modes the fader shows both.
fn fader(project: &ProjectState, holder: Holder, called: &str, set: f64) -> Option<Finding> {
    let address = Address::new(holder, strip::VOLUME);
    let held = held_on(project, &address)?;
    // All the way down is its own finding.
    if project.mode_for(&address) != Mode::TrimRead || held == 0.0 || set == 0.0 || db(held).abs() < AWAY_DB {
        return None;
    }
    let Holder::Track(id) = holder else { return None };
    let way = if held > 1.0 { "above" } else { "below" };
    Some(Finding {
        key: format!("held:volume:{id}"),
        kind: Kind::HeldByAutomation,
        tracks: vec![TrackId(id)],
        slot: None,
        what: format!(
            "{called} plays at {:+.1} dB, and its fader shows {:+.1} dB",
            db(held * set),
            db(set)
        ),
        why: format!(
            "Its volume automation holds one level from start to end, {:.1} dB {way} the fader, so what's heard isn't what the fader says. Put the level on the fader and take the automation off, and it sounds the same.",
            db(held).abs()
        ),
        fix: None,
        intended: false,
    })
}

fn pan(project: &ProjectState, track: TrackId, called: &str) -> Option<Finding> {
    let held = held_at(project, Target::Pan(track))?;
    // In trim/read it's added to the knob, which stays; else the knob follows it.
    if project.mode_for(&Target::Pan(track).address()) != Mode::TrimRead || held.abs() < AWAY_PAN {
        return None;
    }
    let side = |pan: f64| match (pan * 100.0).round() {
        0.0 => "centre".to_owned(),
        left if left < 0.0 => format!("{:.0} % left", -left),
        right => format!("{right:.0} % right"),
    };
    let set = project.mixer.strip(track).pan;
    Some(Finding {
        key: format!("held:pan:{}", track.0),
        kind: Kind::HeldByAutomation,
        tracks: vec![track],
        slot: None,
        what: format!(
            "{called} plays {}, and its pan shows {}",
            side((set + held).clamp(-1.0, 1.0)),
            side(set)
        ),
        why: "Its pan automation holds one place from start to end, added to the pan control, so what's heard isn't what the control says."
            .into(),
        fix: None,
        intended: false,
    })
}

/// Each sampler playing a kit's preset onto tracks of its own: all its
/// outputs at one gain are the balance the preset plays, so each is read
/// against the first.
fn samples(project: &ProjectState) -> Vec<Finding> {
    let mut found = Vec::new();
    for owned in project.effects.chains() {
        let Owner::Track(track) = owned.owner else { continue };
        let blocks = owned
            .chain
            .lanes
            .iter()
            .flat_map(|layer| layer.blocks.iter().map(move |block| (layer, block)));
        let preset = blocks
            .filter(|(layer, block)| block.kind.processor().id == "sampler" && !owned.chain.is_block_off(layer, block))
            .find_map(|(_, block)| block.state.as_deref()?.strip_suffix(".signalpreset"));
        let Some(preset) = preset else { continue };
        let preset = preset.rsplit(['/', '\\']).next().unwrap_or(preset);
        let mut outputs: Vec<(u32, TrackId, f64)> = project
            .routing
            .sends_from(track)
            .filter(|send| carries(project, send))
            .filter_map(|send| output(project, send))
            .collect();
        outputs.sort_by_key(|(start, ..)| *start);
        let Some((_, against, first)) = outputs.first().copied() else {
            continue;
        };
        let away: Vec<(TrackId, f64)> = outputs[1..]
            .iter()
            .map(|(_, to, level)| (*to, level - first))
            .filter(|(_, apart)| apart.abs() >= SAMPLE_AWAY_DB - 0.05)
            .collect();
        if away.is_empty() {
            continue;
        }
        let each: Vec<String> = away
            .iter()
            .map(|(to, apart)| format!("{} {apart:+.1} dB", name(project, *to)))
            .collect();
        found.push(Finding {
            key: format!("sample_level:{}", track.0),
            kind: Kind::SampleLevel,
            tracks: core::iter::once(track).chain(away.iter().map(|(to, _)| *to)).collect(),
            slot: None,
            what: format!("{} plays samples away from their preset's balance: {}", name(project, track), listed(&each)),
            why: format!(
                "The preset {preset} plays its microphones in balance with every output at one level. Read with each send and the fader it arrives at, these are that far from {}, the first output.",
                name(project, against)
            ),
            fix: None,
            intended: false,
        });
    }
    found
}

/// Which output `send` takes, where it goes, and how loud it arrives there.
fn output(project: &ProjectState, send: &Send) -> Option<(u32, TrackId, f64)> {
    let Destination::Track { track, .. } = send.to else { return None };
    let gain = project.mixer.strip(track).gain;
    (gain > 0.0).then(|| (send.audio.map_or(0, |channels| channels.start), track, db(send.gain) + db(gain)))
}
