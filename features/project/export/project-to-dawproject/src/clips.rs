//! Items as clips.

use audio_item::{AudioItem, ChannelMode};
use interchange::dawproject::{
    AudioContent, AutomationPoint, AutomationPoints, AutomationTarget, AutomationUnit, Clip, ClipContent, ContentType, ExpressionType,
    FileReference, Interpolation, LoopSettings, Note, TimeUnit, VideoContent, Warp, Warps,
};
use item::{FadeShape, Item};
use midi_item::{Body, CurveShape, Message, MidiItem, TICKS_PER_QUARTER};
use project::ProjectState;
use timebase::{Ruler, Timebase};
use video_item::VideoItem;

use crate::{Media, Notes, Place, What, colour, lanes};

/// How finely a curve between two controllers is written, in ticks.
const CURVE_STEP: i64 = TICKS_PER_QUARTER / 32;

/// `item`, on the `n`th track from the top, as a clip and what it holds.
pub(crate) fn of(
    project: &ProjectState,
    item: &Item,
    n: usize,
    media: &dyn Fn(&str) -> Option<Media>,
    notes: &mut Notes,
) -> Option<(Clip, ContentType)> {
    let place = Place::Item {
        track: n + 1,
        at: item.position,
    };
    let named = (!item.name.is_empty()).then(|| item.name.clone());
    let clip = Clip {
        id: format!("item-{}", item.id.0),
        time: item.position,
        duration: item.length,
        time_unit: None,
        content_time_unit: Some(TimeUnit::Seconds),
        name: named,
        color: item.color.map(colour),
        comment: (!item.notes.is_empty()).then(|| item.notes.clone()),
        fade_in_time: (item.fade_in.seconds > 0.0).then_some(item.fade_in.seconds),
        fade_out_time: (item.fade_out.seconds > 0.0).then_some(item.fade_out.seconds),
        fade_time_unit: Some(TimeUnit::Seconds),
        enabled: !item.muted,
        play_start: None,
        play_stop: None,
        reference: None,
        loop_settings: None,
        points: Vec::new(),
        content: ClipContent::Empty,
    };
    let mut settings = [item.fade_in, item.fade_out]
        .iter()
        .any(|fade| fade.seconds > 0.0 && (fade.shape != FadeShape::Linear || fade.curve != 0.0));
    let written = match item.kind.as_str() {
        audio_item::KIND => {
            let audio = AudioItem::from_data(&item.data)?;
            let facts = media(&audio.source.0);
            settings |= audio.channels != ChannelMode::Normal
                || audio_item::inverted(&item.data)
                || item.pitch != 0.0
                || (item.rate != 1.0 && !item.preserve_pitch)
                || item.stretch_markers.iter().any(|marker| marker.slope != 0.0)
                || (item.loop_source && facts.is_none());
            if item.reversed {
                notes.add(&place, What::Backwards);
            }
            if vocal_tuning::Tuning::from_data(&item.data).is_some_and(|tuning| tuning.is_heard()) {
                notes.add(&place, What::Tuning);
            }
            (audio_clip(clip, item, &audio, facts), ContentType::Audio)
        }
        midi_item::KIND => {
            let content = MidiItem::from_data(&item.data)?;
            settings |= item.pitch != 0.0;
            notes.count(&place, unwritten(&content), |count| What::MidiDetail { count });
            (midi_clip(clip, project, item, &content), ContentType::Notes)
        }
        video_item::KIND => {
            let video = VideoItem::from_data(&item.data)?;
            settings |= item.rate != 1.0;
            let clip = Clip {
                play_start: Some(item.offset),
                content: ClipContent::Video(VideoContent {
                    file: Some(file(&video.source.0)),
                    sample_rate: None,
                    channels: None,
                    duration: video.info.map(|info| info.seconds()).filter(|seconds| *seconds > 0.0),
                    algorithm: None,
                    warps: Warps::default(),
                }),
                ..clip
            };
            (clip, ContentType::Video)
        }
        kind => {
            notes.add(&place, What::Kind { kind: kind.to_owned() });
            return None;
        }
    };
    if settings {
        notes.add(&place, What::ItemSettings);
    }
    Some(written)
}

/// Media beside the file or anywhere else: never in the archive.
fn file(path: &str) -> FileReference {
    FileReference {
        path: path.to_owned(),
        external: true,
    }
}

/// A value that doesn't move, as a clip's expression.
fn constant(expression: ExpressionType, unit: AutomationUnit, value: f64) -> AutomationPoints {
    AutomationPoints {
        id: String::new(),
        target: AutomationTarget {
            expression: Some(expression),
            ..AutomationTarget::default()
        },
        unit: Some(unit),
        points: vec![AutomationPoint {
            time: 0.0,
            value,
            interpolation: Interpolation::Hold,
        }],
    }
}

fn audio_clip(clip: Clip, item: &Item, audio: &AudioItem, facts: Option<Media>) -> Clip {
    let mut points = Vec::new();
    if audio.gain != 1.0 {
        points.push(constant(ExpressionType::Gain, AutomationUnit::Linear, audio.gain));
    }
    if audio.pan != 0.0 {
        points.push(constant(
            ExpressionType::Pan,
            AutomationUnit::Normalized,
            lanes::normalized(audio.pan),
        ));
    }
    let warps = warps(item);
    let warped = !warps.warps.is_empty();
    let loop_settings = facts.filter(|_| item.loop_source && !warped).map(|facts| LoopSettings {
        loop_start: 0.0,
        loop_end: facts.seconds,
        play_start: item.offset,
    });
    Clip {
        // Warped, its content is the clip's own seconds.
        play_start: Some(if warped { 0.0 } else { item.offset }),
        loop_settings,
        points,
        content: ClipContent::Audio(AudioContent {
            file: Some(file(&audio.source.0)),
            sample_rate: facts.map(|facts| facts.sample_rate),
            channels: facts.map(|facts| facts.channels),
            duration: facts.map(|facts| facts.seconds),
            algorithm: None,
            warps,
        }),
        ..clip
    }
}

/// Where each second of the clip is in the file, when that isn't second for
/// second: its rate, and its stretch markers.
fn warps(item: &Item) -> Warps {
    let markers = &item.stretch_markers;
    if item.rate == 1.0 && markers.is_empty() {
        return Warps::default();
    }
    let warp = |position: f64, source: f64| Warp {
        time: position / item.rate,
        content_time: source,
    };
    let played = item.length * item.rate;
    let mut warps: Vec<Warp> = markers.iter().map(|marker| warp(marker.position, marker.source)).collect();
    // Before the first marker and after the last it plays at its own rate.
    match (markers.first(), markers.last()) {
        (Some(first), Some(last)) => {
            if first.position > 0.0 {
                warps.insert(0, warp(0.0, first.source - first.position));
            }
            if last.position < played {
                warps.push(warp(played, last.source + played - last.position));
            }
        }
        _ => warps = vec![warp(0.0, item.offset), warp(played, item.offset + played)],
    }
    Warps {
        content_time_unit: Some(TimeUnit::Seconds),
        warps,
    }
}

/// What a clip of notes has no place for, in `content`.
fn unwritten(content: &MidiItem) -> usize {
    let events = content
        .events
        .values()
        .filter(|event| !matches!(event.body, Body::Channel { .. }))
        .count();
    events + content.notation.len() + content.notes.values().filter(|note| note.muted).count()
}

/// The clip's content in quarter notes of the song, as every clip's is: one
/// of its own tempo, or played at another rate, has them scaled.
fn midi_clip(clip: Clip, project: &ProjectState, item: &Item, content: &MidiItem) -> Clip {
    let mut placed = item.placed(Timebase::Time);
    if placed.ruler == Ruler::Time {
        placed.ruler = Ruler::Project;
    }
    let tempo = &project.tempo;
    let at = |seconds: f64| {
        let inner = placed.content_beats_at(tempo, time::Seconds(seconds)).map_or(0.0, |beats| beats.0);
        (inner, tempo.beats_at(time::Seconds(seconds)).0)
    };
    let ((inner, outer), (inner_end, outer_end)) = (at(item.position), at(item.end()));
    let scale = if inner_end > inner {
        (outer_end - outer) / (inner_end - inner)
    } else {
        1.0
    };
    let beats = |ticks: i64| ticks as f64 / TICKS_PER_QUARTER as f64 * scale;
    let mut notes: Vec<Note> = content
        .notes
        .values()
        .filter(|note| !note.muted)
        .map(|note| Note {
            time: beats(note.start),
            duration: beats(note.length),
            channel: note.channel,
            key: note.pitch,
            velocity: f64::from(note.velocity) / 127.0,
            release_velocity: Some(f64::from(note.release) / 127.0),
        })
        .collect();
    notes.sort_by(|a, b| a.time.total_cmp(&b.time));
    Clip {
        content_time_unit: Some(TimeUnit::Beats),
        play_start: Some(inner * scale),
        loop_settings: (item.loop_source && content.length > 0).then(|| LoopSettings {
            loop_start: 0.0,
            loop_end: beats(content.length),
            play_start: inner * scale,
        }),
        points: controllers(content, beats),
        content: ClipContent::Notes(notes),
        ..clip
    }
}

/// `content`'s controllers, a list for each: straight lines and steps as
/// they are, another shape as the messages it passes through.
fn controllers(content: &MidiItem, beats: impl Fn(i64) -> f64) -> Vec<AutomationPoints> {
    let mut lists: Vec<(AutomationTarget, Vec<(i64, AutomationPoint)>)> = Vec::new();
    let mut add = |at: i64, channel: u8, message: Message, shape: CurveShape| {
        let (target, value) = expression(channel, message);
        let interpolation = if shape == CurveShape::Linear {
            Interpolation::Linear
        } else {
            Interpolation::Hold
        };
        let point = AutomationPoint {
            time: beats(at),
            value,
            interpolation,
        };
        let same = |other: &AutomationTarget| {
            (other.expression, other.channel, other.key, other.controller)
                == (target.expression, target.channel, target.key, target.controller)
        };
        match lists.iter_mut().find(|(other, _)| same(other)) {
            Some((_, points)) => points.push((at, point)),
            None => lists.push((target, vec![(at, point)])),
        }
    };
    let mut straight = content.clone();
    for event in content.events.values() {
        if let Body::Channel { channel, message, shape } = event.body {
            add(event.at, channel, message, shape);
        }
    }
    for event in straight.events.values_mut() {
        if let Body::Channel { shape, .. } = &mut event.body
            && *shape == CurveShape::Linear
        {
            *shape = CurveShape::Square;
        }
    }
    for (at, channel, message) in straight.curved(CURVE_STEP) {
        add(at, channel, message, CurveShape::Square);
    }
    lists
        .into_iter()
        .map(|(target, mut points)| {
            points.sort_by_key(|(at, _)| *at);
            AutomationPoints {
                id: String::new(),
                target,
                unit: Some(AutomationUnit::Normalized),
                points: points.into_iter().map(|(_, point)| point).collect(),
            }
        })
        .collect()
}

/// A message as the expression it moves, and its value, 0 to 1.
fn expression(channel: u8, message: Message) -> (AutomationTarget, f64) {
    let of = |expression, key, controller, value: u8| {
        let target = AutomationTarget {
            parameter: None,
            expression: Some(expression),
            channel: Some(channel),
            key,
            controller,
        };
        (target, f64::from(value) / 127.0)
    };
    match message {
        Message::Controller { controller, value } => of(ExpressionType::ChannelController, None, Some(controller), value),
        Message::Program { program } => of(ExpressionType::ProgramChange, None, None, program),
        Message::ChannelPressure { pressure } => of(ExpressionType::ChannelPressure, None, None, pressure),
        Message::PolyPressure { note, pressure } => of(ExpressionType::PolyPressure, Some(note), None, pressure),
        Message::PitchBend { value } => {
            let (target, _) = of(ExpressionType::PitchBend, None, None, 0);
            (target, (f64::from(value) + 8192.0) / 16384.0)
        }
    }
}
