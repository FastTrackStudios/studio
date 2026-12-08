//! The rule for each action: done to a copy, the copy checked whole, kept
//! only if it holds.

use alloc::{collections::BTreeSet, vec::Vec};

use spelling::{KeySignature, Letter, Spelling};

use crate::{Address, Element, ElementId, NotationAction, NotationRefusal, Part, PartId, Placed, Score, Transposing, VOICES};

type Refused<T = ()> = Result<T, NotationRefusal>;

impl Score {
    /// Whether `action` can be done, or why not.
    ///
    /// # Errors
    ///
    /// The refusal [`Score::apply`] would give.
    pub fn check(&self, action: &NotationAction) -> Refused {
        self.clone().apply(action)
    }

    /// `action` done, or refused with nothing changed.
    ///
    /// # Errors
    ///
    /// What it names isn't there, or the score after it wouldn't hold
    /// (a bar too full, a voice with two things at once, a note out of
    /// its part's range…).
    pub fn apply(&mut self, action: &NotationAction) -> Refused {
        let mut next = self.clone();
        next.change(action)?;
        next.holds()?;
        *self = next;
        Ok(())
    }

    fn change(&mut self, action: &NotationAction) -> Refused {
        match action {
            NotationAction::Insert { id, element, at } => self.insert(*id, element.clone(), *at),
            NotationAction::Remove { ids } => {
                for id in ids {
                    self.placed(*id)?;
                }
                self.remove(ids.iter().copied().collect());
                Ok(())
            }
            NotationAction::SetPitch { id, pitch, spelling } => {
                let placed = self.note_mut(*id)?;
                if let Element::Note { pitch: p, spelling: s, .. } = &mut placed.element {
                    *p = *pitch;
                    *s = *spelling;
                }
                Ok(())
            }
            NotationAction::SetDuration { id, duration } => {
                let placed = self.placed_mut(*id)?;
                match &mut placed.element {
                    Element::Note { duration: d, .. } | Element::Rest { duration: d } | Element::Slash { duration: d } => *d = *duration,
                    _ => return Err(NotationRefusal::NotANote { id: *id }),
                }
                Ok(())
            }
            NotationAction::Move { ids, ticks } => {
                for id in ids {
                    let at = self.placed(*id)?.at;
                    let to = self.address_at(at, *ticks)?;
                    self.relocate(*id, to);
                }
                Ok(())
            }
            NotationAction::SetVoice { ids, voice } => {
                if *voice == 0 || *voice > VOICES {
                    return Err(NotationRefusal::NoSuchVoice { voice: *voice });
                }
                for id in ids {
                    let at = Address {
                        voice: *voice,
                        ..self.placed(*id)?.at
                    };
                    self.relocate(*id, at);
                }
                Ok(())
            }
            NotationAction::Tie { id, from, to } => {
                let (a, b) = (self.note(*from)?, self.note(*to)?);
                let pitch = |p: &Placed| match p.element {
                    Element::Note { pitch, .. } => Some(pitch),
                    _ => None,
                };
                let ends = self.absolute(a.at) + u64::from(a.element.duration().map_or(0, |d| d.ticks()));
                if a.at.part != b.at.part || a.at.voice != b.at.voice || pitch(a) != pitch(b) || ends != self.absolute(b.at) {
                    return Err(NotationRefusal::CannotTie { from: *from, to: *to });
                }
                let at = a.at;
                self.add(Placed {
                    id: *id,
                    at,
                    element: Element::Tie { to: *to },
                    on: Some(*from),
                })
            }
            NotationAction::Slur { id, from, to } => {
                let (a, b) = (self.note(*from)?, self.note(*to)?);
                if a.at.part != b.at.part || self.absolute(a.at) >= self.absolute(b.at) {
                    return Err(NotationRefusal::CannotSlur);
                }
                let at = a.at;
                self.add(Placed {
                    id: *id,
                    at,
                    element: Element::Slur { to: *to },
                    on: Some(*from),
                })
            }
            NotationAction::MakeTuplet { id, ids, actual, normal } => self.tuplet(*id, ids, *actual, *normal),
            NotationAction::SetBeam { id, on, breaks } => {
                let at = self.note(*on)?.at;
                self.elements.retain(|p| !(p.on == Some(*on) && p.element == Element::BeamBreak));
                if *breaks {
                    self.add(Placed {
                        id: *id,
                        at,
                        element: Element::BeamBreak,
                        on: Some(*on),
                    })?;
                }
                Ok(())
            }
            NotationAction::Attach { id, mark, to } => {
                if !matches!(
                    mark,
                    Element::Articulation { .. }
                        | Element::Dynamic { .. }
                        | Element::Hairpin { .. }
                        | Element::Text { .. }
                        | Element::Lyric { .. }
                ) {
                    return Err(NotationRefusal::CannotAttach);
                }
                let target = self.placed(*to)?;
                if target.element.duration().is_none() {
                    return Err(NotationRefusal::NotANote { id: *to });
                }
                let at = target.at;
                self.add(Placed {
                    id: *id,
                    at,
                    element: mark.clone(),
                    on: Some(*to),
                })
            }
            NotationAction::Respell { id, spelling } => {
                let placed = self.note_mut(*id)?;
                if let Element::Note { spelling: s, .. } = &mut placed.element {
                    *s = Some(*spelling);
                }
                Ok(())
            }
            NotationAction::Transpose { range, interval, mode } => {
                let parts: Vec<PartId> = if range.parts.is_empty() {
                    alloc::vec![range.from.part]
                } else {
                    range.parts.clone()
                };
                let (from, to) = (self.absolute(range.from), self.absolute(range.to));
                let notes: Vec<usize> = (0..self.elements.len())
                    .filter(|&i| {
                        let p = &self.elements[i];
                        let at = self.absolute(p.at);
                        matches!(p.element, Element::Note { .. }) && parts.contains(&p.at.part) && at >= from && at < to
                    })
                    .collect();
                for i in notes {
                    let key = self.key_at(self.elements[i].at.bar);
                    let instrument = self.part(self.elements[i].at.part).map(|p| p.name.clone()).unwrap_or_default();
                    if let Element::Note { pitch, spelling, .. } = &mut self.elements[i].element {
                        let (moved, spelt) = match mode {
                            Transposing::Chromatic => (i32::from(*pitch) + interval.semitones, spelling.map(|s| s.transposed(*interval))),
                            Transposing::Diatonic => {
                                let was = spelling.unwrap_or_else(|| key.spell(*pitch));
                                let index = was.letter.index() + interval.steps;
                                let letter = Letter::at(index);
                                let now = Spelling::new(letter, key.accidental_on(letter));
                                let semitones =
                                    letter.natural() + i32::from(now.accidental) - was.letter.natural() - i32::from(was.accidental)
                                        + 12 * index.div_euclid(7);
                                (i32::from(*pitch) + semitones, spelling.map(|_| now))
                            }
                        };
                        *pitch = u8::try_from(moved).ok().filter(|p| *p < 128).ok_or(NotationRefusal::OutOfRange {
                            instrument,
                            pitch: moved.clamp(0, 127) as u8,
                        })?;
                        *spelling = spelt;
                    }
                }
                Ok(())
            }
            NotationAction::Paste { at, clip, first } => {
                for (n, clipped) in clip.elements.iter().enumerate() {
                    let start = Address {
                        voice: clipped.voice,
                        ..*at
                    };
                    let place = self.address_at(start, i64::try_from(clipped.after).unwrap_or(i64::MAX))?;
                    self.insert(ElementId(first.0 + n as u64), clipped.element.clone(), place)?;
                }
                Ok(())
            }
            NotationAction::SetBreak { id, bar, kind } => {
                self.bar(*bar)?;
                self.elements
                    .retain(|p| !(p.at.bar == *bar && matches!(p.element, Element::LayoutBreak { .. })));
                if let Some(kind) = kind {
                    self.add(Placed {
                        id: *id,
                        at: Address::new(PartId::CHART, *bar, 1, 0),
                        element: Element::LayoutBreak { kind: *kind },
                        on: None,
                    })?;
                }
                Ok(())
            }
            NotationAction::InsertBars { after, count } => {
                if *after > 0 {
                    self.bar(*after)?;
                }
                for placed in &mut self.elements {
                    if placed.at.bar > *after {
                        placed.at.bar += count;
                    }
                }
                self.bars += count;
                Ok(())
            }
            NotationAction::DeleteBars { from, count } => {
                self.bar(*from)?;
                let last = from + count.saturating_sub(1);
                self.bar(last)?;
                if *count >= self.bars {
                    return Err(NotationRefusal::LastBar);
                }
                let gone = self
                    .elements
                    .iter()
                    .filter(|p| (*from..=last).contains(&p.at.bar))
                    .map(|p| p.id)
                    .collect();
                self.remove(gone);
                for placed in &mut self.elements {
                    if placed.at.bar > last {
                        placed.at.bar -= count;
                    }
                }
                self.bars -= count;
                Ok(())
            }
            NotationAction::AddPart { part } => {
                if self.part(part.id).is_some() {
                    return Err(NotationRefusal::PartTaken { part: part.id });
                }
                self.parts.push(part.clone());
                Ok(())
            }
            NotationAction::RemovePart { part } => {
                self.part_of(*part)?;
                if *part == PartId::CHART {
                    return Err(NotationRefusal::PartIsChartOnly { part: *part });
                }
                self.parts.retain(|p| p.id != *part);
                let gone = self.elements.iter().filter(|p| p.at.part == *part).map(|p| p.id).collect();
                self.remove(gone);
                Ok(())
            }
            NotationAction::SetTransposition { part, semitones } => {
                self.part_of(*part)?;
                if let Some(found) = self.parts.iter_mut().find(|p| p.id == *part) {
                    found.transposition = *semitones;
                }
                Ok(())
            }
        }
    }

    /// `element` put at `at`: where it may go, as it must be written.
    fn insert(&mut self, id: ElementId, element: Element, at: Address) -> Refused {
        if element.is_attached() {
            return Err(NotationRefusal::MustBeAttached);
        }
        let part = self.part_of(at.part)?;
        if element.is_chart_level() && at.part != PartId::CHART {
            return Err(NotationRefusal::BelongsToChart);
        }
        if matches!(element, Element::Note { .. } | Element::Clef { .. }) && part.chart_only {
            return Err(NotationRefusal::PartIsChartOnly { part: at.part });
        }
        if let Element::Meter { beats, unit } = element
            && (beats == 0 || !unit.is_power_of_two() || unit > 64)
        {
            return Err(NotationRefusal::NotAMeter { beats, unit });
        }
        if let Element::Meter { .. } | Element::Key { .. } | Element::LayoutBreak { .. } | Element::MultiRest { .. } = element
            && at.at != 0
        {
            return Err(NotationRefusal::NotInMeter { bar: at.bar, at: at.at });
        }
        self.add(Placed { id, at, element, on: None })
    }

    /// `placed` added, its id new.
    fn add(&mut self, placed: Placed) -> Refused {
        if self.element(placed.id).is_some() {
            return Err(NotationRefusal::IdTaken { id: placed.id });
        }
        self.elements.push(placed);
        Ok(())
    }

    /// `ids` gone, with what's attached to them or tied or slurred into them.
    fn remove(&mut self, mut ids: BTreeSet<ElementId>) {
        loop {
            let more: Vec<ElementId> = self
                .elements
                .iter()
                .filter(|p| !ids.contains(&p.id))
                .filter(|p| {
                    p.on.is_some_and(|on| ids.contains(&on))
                        || matches!(p.element, Element::Tie { to } | Element::Slur { to } if ids.contains(&to))
                })
                .map(|p| p.id)
                .collect();
            if more.is_empty() {
                break;
            }
            ids.extend(more);
        }
        self.elements.retain(|p| !ids.contains(&p.id));
    }

    /// Element `id` at `to`, and what's attached to it with it.
    fn relocate(&mut self, id: ElementId, to: Address) {
        for placed in &mut self.elements {
            if placed.id == id || placed.on == Some(id) {
                placed.at = to;
            }
        }
    }

    fn tuplet(&mut self, id: ElementId, ids: &[ElementId], actual: u8, normal: u8) -> Refused {
        let incomplete = NotationRefusal::TupletIncomplete { actual, normal };
        let first = *ids.first().ok_or(incomplete.clone())?;
        let at = self.placed(first)?.at;
        let mut voice: Vec<&Placed> = self.in_voice(at.part, at.bar, at.voice).collect();
        voice.sort_by_key(|p| p.at.at);
        let start = voice
            .iter()
            .position(|p| p.id == first)
            .ok_or(NotationRefusal::NotANote { id: first })?;
        let run = voice.get(start..start + ids.len()).ok_or(incomplete.clone())?;
        if ids.len() < 2 || normal == 0 || actual <= normal || run.iter().zip(ids).any(|(p, id)| p.id != *id) {
            return Err(incomplete);
        }
        let total: u32 = run.iter().filter_map(|p| p.element.duration()).map(|d| d.ticks()).sum();
        if !(total * u32::from(normal)).is_multiple_of(u32::from(actual)) {
            return Err(incomplete);
        }
        // The notes laid one after another at their tuplet lengths.
        let mut places = Vec::with_capacity(run.len());
        let mut place = at.at;
        for p in run {
            places.push((p.id, place));
            place += p.element.duration().map_or(0, |d| d.ticks()) * u32::from(normal) / u32::from(actual);
        }
        for (note, tick) in places {
            self.relocate(note, Address { at: tick, ..at });
        }
        self.add(Placed {
            id,
            at,
            element: Element::Tuplet {
                actual,
                normal,
                notes: ids.len() as u8,
            },
            on: Some(first),
        })
    }

    /// Whether the score holds: every place is in its bar, every bar's
    /// voices fit and never have two things at once, every note is one its
    /// part can play and is spelt as its pitch, every meter is one.
    fn holds(&self) -> Refused {
        for placed in &self.elements {
            let at = placed.at;
            let part = self.part_of(at.part)?;
            self.bar(at.bar)?;
            if at.voice == 0 || at.voice > VOICES {
                return Err(NotationRefusal::NoSuchVoice { voice: at.voice });
            }
            if at.at >= self.bar_ticks(at.bar) {
                return Err(NotationRefusal::NotInMeter { bar: at.bar, at: at.at });
            }
            if let Some(duration) = placed.element.duration()
                && !duration.is_valid()
            {
                return Err(NotationRefusal::NotADuration);
            }
            if let Element::Note { pitch, spelling, .. } = &placed.element {
                if *pitch > 127 || *pitch < part.range.0 || *pitch > part.range.1 {
                    return Err(NotationRefusal::OutOfRange {
                        instrument: part.name.clone(),
                        pitch: *pitch,
                    });
                }
                if let Some(spelling) = spelling
                    && !(spelling.is_valid() && spelling.names(*pitch))
                {
                    return Err(NotationRefusal::CannotSpell {
                        pitch: *pitch,
                        spelling: *spelling,
                    });
                }
            }
        }
        let staves: BTreeSet<(PartId, u32, u8)> = self.elements.iter().map(|p| (p.at.part, p.at.bar, p.at.voice)).collect();
        for (part, bar, voice) in staves {
            self.voice_fits(part, bar, voice)?;
        }
        Ok(())
    }

    /// One voice of one bar: everything in it inside the bar, nothing over
    /// anything else but a chord (notes starting together, as long).
    fn voice_fits(&self, part: PartId, bar: u32, voice: u8) -> Refused {
        let length = self.bar_ticks(bar);
        let mut spans: Vec<(u32, u32, &Placed)> = Vec::new();
        let mut voiced: Vec<&Placed> = self.in_voice(part, bar, voice).collect();
        voiced.sort_by_key(|p| p.at.at);
        // A tuplet's notes last `normal`/`actual` of what they're written.
        let mut scaled: Vec<(ElementId, u8, u8)> = Vec::new();
        let mut left = 0;
        let mut ratio = (1, 1);
        for p in &voiced {
            if let Some(Element::Tuplet { actual, normal, notes }) = self
                .elements
                .iter()
                .find(|t| t.on == Some(p.id) && matches!(t.element, Element::Tuplet { .. }))
                .map(|t| &t.element)
            {
                left = *notes;
                ratio = (*actual, *normal);
            }
            if left > 0 {
                scaled.push((p.id, ratio.0, ratio.1));
                left -= 1;
            }
        }
        for p in voiced {
            let written = p.element.duration().map_or(0, |d| d.ticks());
            let ticks = scaled
                .iter()
                .find(|(id, ..)| *id == p.id)
                .map_or(written, |(_, actual, normal)| written * u32::from(*normal) / u32::from(*actual));
            let end = p.at.at + ticks;
            if end > length {
                return Err(NotationRefusal::DoesNotFit {
                    bar,
                    over_by: end - length,
                });
            }
            let chord = |q: &Placed| matches!((&p.element, &q.element), (Element::Note { duration: a, .. }, Element::Note { duration: b, .. }) if a == b);
            if spans
                .iter()
                .any(|(start, stop, q)| p.at.at < *stop && *start < end && !(p.at.at == *start && chord(q)))
            {
                return Err(NotationRefusal::VoiceFull { bar, voice });
            }
            spans.push((p.at.at, end, p));
        }
        Ok(())
    }

    fn part_of(&self, id: PartId) -> Refused<&Part> {
        self.part(id).ok_or(NotationRefusal::NoSuchPart { part: id })
    }

    fn bar(&self, bar: u32) -> Refused {
        if bar == 0 || bar > self.bars {
            return Err(NotationRefusal::NoSuchBar { bar });
        }
        Ok(())
    }

    fn placed(&self, id: ElementId) -> Refused<&Placed> {
        self.element(id).ok_or(NotationRefusal::NoSuchElement { id })
    }

    fn placed_mut(&mut self, id: ElementId) -> Refused<&mut Placed> {
        self.elements
            .iter_mut()
            .find(|p| p.id == id)
            .ok_or(NotationRefusal::NoSuchElement { id })
    }

    fn note(&self, id: ElementId) -> Refused<&Placed> {
        let placed = self.placed(id)?;
        if matches!(placed.element, Element::Note { .. }) {
            Ok(placed)
        } else {
            Err(NotationRefusal::NotANote { id })
        }
    }

    fn note_mut(&mut self, id: ElementId) -> Refused<&mut Placed> {
        self.note(id)?;
        self.placed_mut(id)
    }

    /// Ticks from the start of bar 1 to `at`.
    fn absolute(&self, at: Address) -> u64 {
        self.bar_start(at.bar) + u64::from(at.at)
    }

    /// The place `ticks` after `at` (before, when negative), over barlines.
    fn address_at(&self, at: Address, ticks: i64) -> Refused<Address> {
        let target = i64::try_from(self.absolute(at)).unwrap_or(i64::MAX).saturating_add(ticks);
        let mut left = u64::try_from(target).map_err(|_| NotationRefusal::NoSuchBar { bar: 0 })?;
        for bar in 1..=self.bars {
            let length = u64::from(self.bar_ticks(bar));
            if left < length {
                return Ok(Address {
                    bar,
                    at: left as u32,
                    ..at
                });
            }
            left -= length;
        }
        Err(NotationRefusal::NoSuchBar { bar: self.bars + 1 })
    }

    /// The key at bar `bar`: the last key set at or before it, else C.
    fn key_at(&self, bar: u32) -> KeySignature {
        self.elements
            .iter()
            .filter(|p| p.at.bar <= bar)
            .filter_map(|p| match p.element {
                Element::Key { fifths, minor } => Some((p.at.bar, KeySignature::from_sharps(i32::from(fifths), minor))),
                _ => None,
            })
            .max_by_key(|(at, _)| *at)
            .map_or(KeySignature::from_sharps(0, false), |(_, key)| key)
    }
}
