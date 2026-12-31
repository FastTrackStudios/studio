//! Clips as items. A clip is a window on its content, which may be a file,
//! notes, or clips of its own (how some programs write one file cut in a
//! warped clip); its content may start again (a loop). Each time through is
//! a [`Pass`], and an item is made of each, unless the whole file goes
//! round, which an item can do itself.

use audio_item::AudioItem;
use automation::Target;
use curve::{Point, Shape};
use interchange::dawproject::{
    AudioContent, AutomationPoints, Clip, ClipContent, ExpressionType, FileReference, Interpolation, Note as Played, TimeUnit, Warps,
};
use item::{Fade, Item, ItemId, StretchMarker};
use midi_item::{Body, CurveShape, Event, EventId, Message, MidiItem, Note, NoteId, TICKS_PER_QUARTER};
use track::TrackId;
use video_item::VideoItem;

use crate::{Clock, Files, Notes, Place, What, colour, points, push_envelope};

/// The most times a loop is followed.
const MOST_PASSES: usize = 10_000;
/// Two times closer than this are the same.
const SAME: f64 = 1e-6;

/// A stretch of the song playing a stretch of a clip's content.
#[derive(Debug, Clone, Copy)]
struct Pass {
    /// Where on the timeline, in seconds.
    start: f64,
    end: f64,
    /// Where in the content it begins, in `unit`.
    from: f64,
    unit: TimeUnit,
}

impl Pass {
    /// The second of the song at which the content's `at` plays.
    fn time_of(&self, clock: &Clock, at: f64) -> f64 {
        match self.unit {
            TimeUnit::Seconds => self.start + at - self.from,
            TimeUnit::Beats => clock.seconds(clock.beats(self.start) + at - self.from, TimeUnit::Beats),
        }
    }

    /// What of the content plays at `time`.
    fn content_at(&self, clock: &Clock, time: f64) -> f64 {
        match self.unit {
            TimeUnit::Seconds => self.from + time - self.start,
            TimeUnit::Beats => self.from + clock.beats(time) - clock.beats(self.start),
        }
    }

    /// The part of it inside `outer`, if any is.
    fn within(self, clock: &Clock, outer: &Pass) -> Option<Pass> {
        let (start, end) = (self.start.max(outer.start), self.end.min(outer.end));
        (end - start > SAME).then(|| Pass {
            from: self.content_at(clock, start),
            start,
            end,
            ..self
        })
    }
}

/// Makes items of one track's clips.
pub(crate) struct Reader<'a> {
    pub clock: &'a Clock,
    pub files: Files<'a>,
    pub track: TrackId,
    pub number: usize,
    pub items: &'a mut Vec<Item>,
    pub envelopes: &'a mut Vec<automation::Envelope>,
    pub notes: &'a mut Notes,
}

/// `content` from the song's start to `end`, as a clip.
pub(crate) fn whole(end: f64, unit: TimeUnit, content: ClipContent) -> Clip {
    Clip {
        id: String::new(),
        time: 0.0,
        duration: end,
        time_unit: Some(unit),
        content_time_unit: Some(unit),
        name: None,
        color: None,
        comment: None,
        fade_in_time: None,
        fade_out_time: None,
        fade_time_unit: None,
        enabled: true,
        play_start: None,
        play_stop: None,
        reference: None,
        loop_settings: None,
        points: Vec::new(),
        content,
    }
}

impl Reader<'_> {
    /// A clip of a lane in `unit`.
    pub fn clip(&mut self, clip: &Clip, unit: TimeUnit) {
        let song = Pass {
            start: 0.0,
            end: f64::INFINITY,
            from: 0.0,
            unit,
        };
        let made = self.items.len();
        self.inside(clip, &song);
        if self.items.len() == made {
            let at = self.clock.seconds(clip.time, clip.time_unit.unwrap_or(unit));
            let place = Place::Clip { track: self.number, at };
            self.notes.add(&place, What::EmptyClip);
        }
    }

    /// `clip`, timed in the content of `outer`'s clip.
    fn inside(&mut self, clip: &Clip, outer: &Pass) {
        let unit = clip.time_unit.unwrap_or(outer.unit);
        let outer = &Pass { unit, ..*outer };
        let length = if clip.duration > 0.0 { clip.duration } else { natural(clip) };
        let inner = clip.content_time_unit.unwrap_or(unit);
        let from = clip.play_start.unwrap_or(0.0);
        let played = Pass {
            start: outer.time_of(self.clock, clip.time),
            end: outer.time_of(self.clock, clip.time + length),
            from,
            unit: inner,
        };
        let goes_round = clip
            .loop_settings
            .filter(|round| round.loop_end - round.loop_start > SAME && played.time_of(self.clock, round.loop_end) < played.end - SAME);
        let own_loop = goes_round.is_some_and(|round| round.loop_start.abs() < SAME && loops_whole(clip, inner, round.loop_end));
        let mut passes = vec![played];
        if let Some(round) = goes_round.filter(|_| !own_loop) {
            passes.clear();
            let mut next = played;
            while next.start < played.end - SAME && passes.len() < MOST_PASSES {
                let end = next.time_of(self.clock, round.loop_end).min(played.end);
                if end > next.start + SAME {
                    passes.push(Pass { end, ..next });
                }
                next = Pass {
                    start: end.max(next.start),
                    from: round.loop_start,
                    ..next
                };
            }
        }
        let first = self.items.len();
        for pass in passes.iter().filter_map(|pass| pass.within(self.clock, outer)) {
            match &clip.content {
                ClipContent::Clips(clips) => {
                    for inner in clips {
                        self.inside(inner, &pass);
                    }
                }
                ClipContent::Audio(audio) => self.audio(clip, audio, &pass, own_loop),
                ClipContent::Notes(played) => self.midi(clip, played, &pass, own_loop),
                ClipContent::Video(video) => {
                    let Some(file) = &video.file else { continue };
                    let source = VideoItem::new((self.files.media)(file));
                    let mut item = source.item(self.next(), self.track, pass.start, pass.end - pass.start);
                    self.sourced(&mut item, &video.warps, &pass);
                    self.items.push(item);
                }
                // Controllers alone, as some programs write a part with no notes.
                ClipContent::Empty if clip.points.iter().any(|list| controllers(list, |_| 0).is_some()) => {
                    self.midi(clip, &[], &pass, own_loop);
                }
                ClipContent::Empty => {}
            }
        }
        self.dress(clip, first, unit);
    }

    /// The clip's own looks on the items made of it, from the `first`.
    fn dress(&mut self, clip: &Clip, first: usize, unit: TimeUnit) {
        let made = &mut self.items[first..];
        for item in made.iter_mut() {
            item.muted |= !clip.enabled;
            if let Some(name) = clip.name.as_ref().filter(|_| item.name.is_empty()) {
                item.name.clone_from(name);
            }
            if let Some(said) = clip.comment.as_ref().filter(|_| item.notes.is_empty()) {
                item.notes.clone_from(said);
            }
            item.color = item.color.or_else(|| clip.color.as_deref().and_then(colour));
        }
        let fade = |time: Option<f64>, at: f64| {
            let time = time.filter(|time| *time > 0.0)?;
            Some(match clip.fade_time_unit.unwrap_or(unit) {
                TimeUnit::Seconds => time,
                TimeUnit::Beats => time * 60.0 / self.clock.tempo.tempo_at(time::Seconds(at)),
            })
        };
        let faded = |seconds: f64, item: &Item| Fade {
            seconds: seconds.min(item.length),
            ..Fade::default()
        };
        if let Some(item) = made.first_mut()
            && let Some(seconds) = fade(clip.fade_in_time, item.position)
        {
            item.fade_in = faded(seconds, item);
        }
        if let Some(item) = made.last_mut()
            && let Some(seconds) = fade(clip.fade_out_time, item.position)
        {
            let left = item.length - item.fade_in.seconds;
            item.fade_out = faded(seconds.min(left.max(0.0)), item);
        }
    }

    fn next(&self) -> ItemId {
        ItemId(self.items.len() as u64 + 1)
    }

    fn audio(&mut self, clip: &Clip, audio: &AudioContent, pass: &Pass, round: bool) {
        let Some(file) = &audio.file else { return };
        let mut content = AudioItem::new(self.path(file));
        let id = self.next();
        let mut unlike = 0;
        let mut ride = None;
        for list in &clip.points {
            let pan = match list.target.expression {
                Some(ExpressionType::Gain) => false,
                Some(ExpressionType::Pan) => true,
                _ => {
                    unlike += 1;
                    continue;
                }
            };
            let read = points(list, |at| pass.time_of(self.clock, at), pan);
            let still = read.first().filter(|first| read.iter().all(|point| point.value == first.value));
            match (still, pan) {
                (Some(point), false) => content.gain = point.value,
                (Some(point), true) => content.pan = point.value,
                (None, false) if !read.is_empty() => ride = Some(cut(&read, pass.start, pass.end)),
                (None, true) if !read.is_empty() => unlike += 1,
                (None, _) => {}
            }
        }
        let place = Place::Clip {
            track: self.number,
            at: pass.start,
        };
        self.notes.count(&place, unlike, |count| What::ClipExpression { count });
        let mut item = content.item(id, self.track, pass.start, pass.end - pass.start);
        self.sourced(&mut item, &audio.warps, pass);
        item.loop_source = round;
        self.items.push(item);
        if let Some(ride) = ride {
            push_envelope(self.envelopes, Target::ItemVolume(id), ride);
        }
    }

    fn path(&self, file: &FileReference) -> String {
        (self.files.media)(file)
    }

    /// Where `item`, which is `pass` of a file, is in it: straight, at a
    /// steady rate, or by stretch markers.
    fn sourced(&self, item: &mut Item, warps: &Warps, pass: &Pass) {
        let mut pins: Vec<(f64, f64)> = warps
            .warps
            .iter()
            .filter(|warp| warp.time.is_finite() && warp.content_time.is_finite())
            .map(|warp| {
                let source = match warps.content_time_unit.unwrap_or(TimeUnit::Seconds) {
                    TimeUnit::Seconds => warp.content_time,
                    TimeUnit::Beats => self.clock.seconds(warp.content_time, TimeUnit::Beats),
                };
                (pass.time_of(self.clock, warp.time) - pass.start, source)
            })
            .collect();
        pins.sort_by(|a, b| a.0.total_cmp(&b.0));
        pins.dedup_by(|b, a| b.0 - a.0 < SAME);
        if pins.len() < 2 {
            // Unwarped, it plays as recorded: only where it starts counts.
            let starts = match pass.unit {
                TimeUnit::Seconds => pass.from,
                TimeUnit::Beats => pass.from * 60.0 / self.clock.tempo.tempo_at(time::Seconds(pass.start)),
            };
            let moved = pins.first().map_or(starts, |(time, source)| source - time);
            item.offset = moved.max(0.0);
            return;
        }
        // Past the outer pins, as between the two next to them.
        let source = |time: f64| {
            let after = pins.partition_point(|pin| pin.0 <= time).clamp(1, pins.len() - 1);
            let (a, b) = (pins[after - 1], pins[after]);
            a.1 + (time - a.0) * (b.1 - a.1) / (b.0 - a.0)
        };
        let heard: Vec<f64> = std::iter::once(0.0)
            .chain(pins.iter().map(|pin| pin.0).filter(|at| *at > SAME && *at < item.length - SAME))
            .chain([item.length])
            .collect();
        let rates: Vec<f64> = heard
            .windows(2)
            .map(|pair| (source(pair[1]) - source(pair[0])) / (pair[1] - pair[0]))
            .collect();
        item.offset = source(0.0).max(0.0);
        let steady = rates.iter().all(|rate| (rate - rates[0]).abs() < SAME * rates[0].abs().max(1.0));
        if steady {
            if (rates[0] - 1.0).abs() > SAME && rates[0] > 0.0 {
                // To the figure a person set, past what the file's rounding did.
                item.rate = (rates[0] * 1e9).round() / 1e9;
            }
            return;
        }
        item.stretch_markers = heard
            .iter()
            .map(|at| StretchMarker {
                position: *at,
                source: source(*at),
                slope: 0.0,
            })
            .collect();
    }

    fn midi(&mut self, clip: &Clip, played: &[Played], pass: &Pass, round: bool) {
        // In quarter notes of the content; content in seconds is counted
        // from where the pass begins.
        let start = self.clock.beats(pass.start);
        let beat = |at: f64| match pass.unit {
            TimeUnit::Beats => at,
            TimeUnit::Seconds => self.clock.beats(pass.time_of(self.clock, at)) - start,
        };
        let from = match pass.unit {
            TimeUnit::Beats => pass.from,
            TimeUnit::Seconds => 0.0,
        };
        let ticks = |beats: f64| (beats * TICKS_PER_QUARTER as f64).round() as i64;
        let seven = |value: f64| (value.clamp(0.0, 1.0) * 127.0).round() as u8;
        let mut content = MidiItem::new();
        for note in played {
            let (starts, ends) = (ticks(beat(note.time)), ticks(beat(note.time + note.duration)));
            // One the clip begins after, or that starts before its content.
            if ends <= 0 || note.key > 127 {
                continue;
            }
            let starts = starts.max(0);
            let id = NoteId(content.notes.len() as u64 + 1);
            let made = Note::new(starts, (ends - starts).max(1), note.key, seven(note.velocity).max(1));
            content.notes.insert(
                id,
                Note {
                    channel: note.channel.min(15),
                    release: note.release_velocity.map_or(made.release, seven),
                    ..made
                },
            );
        }
        let mut unlike = 0;
        for list in &clip.points {
            let events = controllers(list, |at| ticks(beat(at)));
            unlike += usize::from(events.is_none());
            for event in events.into_iter().flatten().filter(|event| event.at >= 0) {
                content.events.insert(EventId(content.events.len() as u64 + 1), event);
            }
        }
        let place = Place::Clip {
            track: self.number,
            at: pass.start,
        };
        self.notes.count(&place, unlike, |count| What::ClipExpression { count });
        if let Some(settings) = clip.loop_settings.filter(|_| round) {
            content.length = ticks(settings.loop_end);
        }
        let mut item = content.item(self.next(), self.track, pass.start, pass.end - pass.start);
        // Its offset is seconds of content, at the tempo where it starts.
        item.offset = from.max(0.0) * 60.0 / self.clock.tempo.tempo_at(time::Seconds(pass.start));
        item.loop_source = round;
        self.items.push(item);
    }
}

/// How long a clip that doesn't say goes on: to its content's end.
fn natural(clip: &Clip) -> f64 {
    let end = match &clip.content {
        ClipContent::Audio(audio) => audio.duration.unwrap_or(0.0),
        ClipContent::Video(video) => video.duration.unwrap_or(0.0),
        ClipContent::Notes(notes) => notes.iter().fold(0.0, |end, note| f64::max(end, note.time + note.duration)),
        ClipContent::Clips(clips) => clips.iter().fold(0.0, |end, clip| f64::max(end, clip.time + clip.duration)),
        ClipContent::Empty => clip
            .points
            .iter()
            .flat_map(|list| &list.points)
            .fold(0.0, |end, point| f64::max(end, point.time)),
    };
    (end - clip.play_start.unwrap_or(0.0)).max(0.0)
}

/// Whether a loop of `clip`'s first `end` is one an item makes itself: all
/// of an unwarped file, or notes in quarter notes.
fn loops_whole(clip: &Clip, unit: TimeUnit, end: f64) -> bool {
    match &clip.content {
        ClipContent::Audio(audio) => {
            unit == TimeUnit::Seconds && audio.warps.warps.is_empty() && audio.duration.is_some_and(|whole| (whole - end).abs() < SAME)
        }
        ClipContent::Notes(_) => unit == TimeUnit::Beats,
        ClipContent::Video(_) | ClipContent::Clips(_) | ClipContent::Empty => false,
    }
}

/// `list` as the messages it is; `None` for expression MIDI has none like.
fn controllers(list: &AutomationPoints, at: impl Fn(f64) -> i64) -> Option<Vec<Event>> {
    let target = &list.target;
    let seven = |value: f64| (value.clamp(0.0, 1.0) * 127.0).round() as u8;
    let message = |value: f64| {
        Some(match target.expression? {
            ExpressionType::ChannelController => Message::Controller {
                controller: target.controller.filter(|number| *number < 128)?,
                value: seven(value),
            },
            ExpressionType::ProgramChange => Message::Program { program: seven(value) },
            ExpressionType::ChannelPressure => Message::ChannelPressure { pressure: seven(value) },
            ExpressionType::PolyPressure => Message::PolyPressure {
                note: target.key.filter(|key| *key < 128)?,
                pressure: seven(value),
            },
            ExpressionType::PitchBend => Message::PitchBend {
                value: (value.clamp(0.0, 1.0) * 16384.0 - 8192.0).round().min(8191.0) as i16,
            },
            _ => return None,
        })
    };
    let events = list.points.iter().map(|point| {
        Some(Event {
            at: at(point.time),
            body: Body::Channel {
                channel: target.channel.unwrap_or(0).min(15),
                message: message(point.value)?,
                shape: match point.interpolation {
                    Interpolation::Hold | Interpolation::Jump => CurveShape::Square,
                    Interpolation::Linear => CurveShape::Linear,
                    Interpolation::Cubic => CurveShape::SlowStartEnd,
                },
            },
        })
    });
    events.collect()
}

/// `ride`, timed in the song, as it is from `start` to `end`: timed from
/// `start`, with a point there when it is already going.
pub(crate) fn cut(ride: &[Point], start: f64, end: f64) -> Vec<Point> {
    let mut own: Vec<Point> = ride
        .iter()
        .filter(|point| point.at > start - SAME && point.at < end - SAME)
        .map(|point| Point {
            at: (point.at - start).max(0.0),
            ..*point
        })
        .collect();
    let before = ride.partition_point(|point| point.at <= start - SAME);
    let goes_on = before.checked_sub(1).map(|n| ride[n]);
    if let Some(going) = goes_on.filter(|_| own.first().is_none_or(|first| first.at > SAME)) {
        let value = match (going.shape, ride.get(before)) {
            (Shape::Square, _) | (_, None) => going.value,
            (_, Some(next)) => going.value + (next.value - going.value) * (start - going.at) / (next.at - going.at),
        };
        own.insert(0, Point { at: 0.0, value, ..going });
    }
    own
}
