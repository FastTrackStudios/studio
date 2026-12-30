//! An item correction changes the media under the cut, leaving the track chain alone.
use super::*;
use item::{Item, ItemAction};

fn source(song: &ProjectState, track: TrackId, at: f64) -> Result<&Item, String> {
    let mut sounding = song
        .items
        .on(track)
        .filter(|item| !item.muted && item.position <= at && at < item.end() && item.kind == audio_item::KIND);
    let item = sounding
        .next()
        .ok_or_else(|| format!("No audio item at the measured hit on {}", label(song, track)))?;
    if sounding.next().is_some()
        || item.lane.is_some()
        || !item.takes.is_empty()
        || item.group.is_some()
        || item.locked
        || item.reversed
        || item.loop_source
        || !item.stretch_markers.is_empty()
        || item.rate != 1.0
    {
        return Err(format!(
            "{} needs one unlocked, ungrouped audio item at normal speed. Use track delay instead.",
            label(song, track)
        ));
    }
    Ok(item)
}

impl Kit {
    pub(super) fn item_edits(&self, song: &ProjectState, from: f64) -> Result<Vec<actions::Action>, String> {
        let reference = &self.mics[self.reference];
        let mut edits = Vec::new();
        for (index, mic) in self.mics.iter().enumerate().filter(|(_, m)| m.apply && m.old != m.proposed) {
            let at = self.at(index);
            let score = correlation(reference, mic, mic.proposed, at);
            if index == self.reference || score < 0.3 || mic.proposed.samples.abs() >= LIMIT - 4 || ambiguous(reference, mic, at, score) {
                return Err(format!(
                    "No unique item offset for {}. Check the match or use track delay.",
                    mic.name
                ));
            }
            let item = source(song, mic.id, from + at as f64 / RATE as f64)?;
            let id = item.id;
            // The existing track correction is still in circuit. An advance
            // plays later source samples at the same project time.
            if mic.old.samples != mic.proposed.samples {
                let offset = item.offset + f64::from(mic.old.samples - mic.proposed.samples) / RATE as f64;
                if offset < 0. {
                    return Err(format!("{} needs audio before the start of its source. Use track delay.", mic.name));
                }
                edits.push(actions::Action::Item(ItemAction::SetItemOffset { id, offset }));
            }
            if mic.old.flip != mic.proposed.flip {
                let flip = audio_item::AudioItemAction::SetItemPolarity {
                    id,
                    inverted: !audio_item::inverted(&item.data),
                };
                edits.push(actions::Action::Item(
                    flip.to_item_action(&song.items).map_err(|error| error.to_string())?,
                ));
            }
        }
        if edits.is_empty() && self.mics.iter().any(|m| m.reason == "Check match") {
            return Err("No unambiguous item correction. Choose a clearer passage.".into());
        }
        Ok(edits)
    }
}

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub(super) struct Anchor {
    pub source: f64,
    pub reference: f64,
    pub confidence: f64,
}

/// Relative to the measured passage. Only onset pairs are musical evidence;
/// the two end points of every path are synthetic.
pub(super) fn anchors(reference: &Mic, target: &Mic) -> Vec<Anchor> {
    let features = |mic: &Mic| {
        let audio = mic.audio.iter().copied().map(f64::from).collect::<Vec<_>>();
        alignment_dsp::extract(&audio, RATE as f64, 256, 1024, Default::default())
    };
    let Some(path) = alignment_dsp::align(&features(reference), &features(target), &Default::default()) else {
        return Vec::new();
    };
    path.anchors
        .iter()
        .filter(|point| point.kind == alignment_dsp::AnchorKind::Onset)
        .map(|point| Anchor {
            source: point.dub as f64 / path.frame_rate,
            reference: point.reference / path.frame_rate,
            confidence: point.confidence,
        })
        .collect()
}
