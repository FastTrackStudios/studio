//! The performer's moves within the song it's in ([`crate::moves`] has the
//! sums): what an action queues, putting the move to the engine for its
//! frame when that's near, and what's so once it has landed.

use set_playback::{SetAction, SongId as PlayingId};
use setlist::{EntryId, MoveTo, PerformAction, PerformError, Performance, Piece, QueuedMove, StopWhen, When};

use crate::{
    Engine, Held, Inner, Performer, Playhead,
    moves::{self, End, Here, Section},
    set_refused, stage_error,
};

/// How long before it lands a move is put to the engine, seconds: time to
/// read what's there, and to be called off till then.
pub(crate) const LEAD: f64 = 0.5;

/// A queued move's part that isn't the performance's: the engine's.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Moving {
    /// The frame of the engine's clock it was put to the engine for.
    pub(crate) frame: Option<u64>,
    /// That frame is what was asked for (a stop so long from now), not the
    /// place the playhead is by then.
    pub(crate) fixed: bool,
    /// Where the bars counted in end.
    pub(crate) counted_to: Option<f64>,
}

/// What [`Performer::keep_moves`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Kept {
    #[default]
    Nothing,
    /// The queued stop was made: the set isn't playing.
    Stopped,
}

fn to_section(section: &Section) -> MoveTo {
    MoveTo::Section {
        section: section.region,
        name: section.name.clone(),
        start: section.start,
    }
}

const NONE_THERE: PerformError = PerformError::NoSuchSection { section: None };

impl<E: Engine> Performer<E> {
    pub(crate) fn here(&self, head: &Playhead) -> Here {
        let project = self.engine.project();
        let mut sections: Vec<Section> = song_base::sections(&project.marks)
            .into_iter()
            .map(|region| Section {
                region: region.id.0,
                name: region.name.clone(),
                start: region.start,
                end: region.end,
            })
            .collect();
        sections.sort_by(|a, b| a.start.total_cmp(&b.start));
        Here {
            sections,
            end: project.end(),
            tempo: project.tempo,
            at: head.seconds,
            margin: self.in_song(head, head.margin),
            round: head.round,
        }
    }

    /// How much of the song goes by in `frames`, seconds.
    fn in_song(&self, head: &Playhead, frames: u64) -> f64 {
        frames as f64 / f64::from(self.engine.rate()) * head.rate
    }

    /// How many frames until `seconds` of the song have gone by.
    pub(crate) fn frames(&self, head: &Playhead, seconds: f64) -> u64 {
        (seconds / head.rate.max(f64::EPSILON) * f64::from(self.engine.rate())).round() as u64
    }

    fn head(&self) -> Result<Playhead, PerformError> {
        self.engine
            .playhead()
            .ok_or_else(|| stage_error("")("this engine doesn't say where it plays".into()))
    }

    /// `action`, one of the moves within the song, allowed by the rule
    /// already (`performance` is what that made of it).
    pub(crate) fn within(
        &self,
        inner: &mut Inner,
        action: &PerformAction,
        mut performance: Performance,
    ) -> Result<Performance, PerformError> {
        let head = self.head()?;
        let here = self.here(&head);
        let playing = self.engine.playing();
        let must_play = || if playing { Ok(()) } else { Err(PerformError::NotPlaying) };
        match action {
            PerformAction::VampSection => {
                let section = here.section().ok_or(NONE_THERE)?;
                self.go_round(Some((section.start, section.end)))?;
                performance.vamping = Some(section.region);
                self.queue_again(inner, &performance)?;
            }
            PerformAction::ReleaseVamp => {
                self.go_round(None)?;
                performance.vamping = None;
                self.queue_again(inner, &performance)?;
            }
            PerformAction::JumpToSection { section, when } => {
                let to = here
                    .of_region(*section)
                    .ok_or(PerformError::NoSuchSection { section: Some(*section) })?;
                self.jump(inner, &mut performance, &here, to, *when, playing)?;
            }
            PerformAction::NextSection { when } => {
                let to = here.next().ok_or(NONE_THERE)?;
                self.jump(inner, &mut performance, &here, to, *when, playing)?;
            }
            PerformAction::PreviousSection { when } => {
                let to = here.previous().ok_or(NONE_THERE)?;
                self.jump(inner, &mut performance, &here, to, *when, playing)?;
            }
            PerformAction::RepeatSection => {
                must_play()?;
                let now = here.section_at(here.at).ok_or(NONE_THERE)?;
                let landing = here.landing(End::Section);
                self.queue(inner, &mut performance, to_section(&here.sections[now]), landing)?;
            }
            PerformAction::SkipSection => {
                must_play()?;
                let ends = here
                    .section_at(here.at)
                    .map(|now| here.sections[now].end)
                    .or_else(|| here.next().map(|next| next.start))
                    .ok_or(NONE_THERE)?;
                let (after, start) = here.past_the_next(ends).ok_or(NONE_THERE)?;
                let to = after.map_or(MoveTo::End { start }, to_section);
                let landing = here.landing(End::Section);
                self.queue(inner, &mut performance, to, landing)?;
                // The next song comes in right there: not gone round first.
                if self.ends_at(inner, &performance).is_some() && !landing.late && performance.vamping.take().is_some() {
                    self.go_round(None)?;
                }
            }
            PerformAction::StopSetAt { when, fade_ms } => {
                must_play()?;
                let to = MoveTo::Stop { fade_ms: *fade_ms };
                let end = match when {
                    StopWhen::Now => {
                        let fade = u64::from(*fade_ms) * u64::from(self.engine.rate()) / 1000;
                        let frames = fade.max(head.margin);
                        let place = here.at + self.in_song(&head, frames);
                        let at = moves::round(place, here.at, here.round);
                        self.queue(inner, &mut performance, to, moves::Landing { at, late: false })?;
                        inner.moving.fixed = true;
                        self.put(inner, &performance, &head, head.clock + frames)?;
                        return Ok(performance);
                    }
                    StopWhen::EndOfBar => End::Bar,
                    StopWhen::EndOfSection => End::Section,
                    StopWhen::EndOfSong => End::Song,
                };
                self.queue(inner, &mut performance, to, here.landing(end))?;
            }
            PerformAction::CountIn { bars } => match performance.queued.as_mut() {
                Some(queued) => {
                    let from = here.bars_before(queued.lands_at, *bars);
                    queued.count_in = *bars;
                    self.count(inner, from, queued.lands_at);
                }
                None if playing => return Err(PerformError::NothingQueued),
                None => {
                    let place = here.at.max(render::song_start(&self.engine.project().marks));
                    let from = here.bars_before(place, *bars);
                    if place - from < here.margin.max(1e-6) {
                        return Err(PerformError::NoBarToCount);
                    }
                    self.count(inner, from, place);
                    inner.set = inner
                        .set
                        .apply(
                            &SetAction::PlaySong {
                                song: PlayingId(performance.current.0),
                                from,
                            },
                            inner.now,
                            self.engine.rate(),
                        )
                        .map_err(set_refused)?;
                    self.engine.locate(from, true).map_err(stage_error(""))?;
                    self.queue_again(inner, &performance)?;
                }
            },
            PerformAction::CancelQueued => {
                self.call_off(inner);
                performance.queued = None;
                self.queue_again(inner, &performance)?;
            }
            PerformAction::OpenSetlist { .. }
            | PerformAction::CloseSetlist
            | PerformAction::PlaySetlist
            | PerformAction::StopSetlist
            | PerformAction::NextSong
            | PerformAction::PreviousSong
            | PerformAction::GoToSong { .. }
            | PerformAction::SetLive { .. }
            | PerformAction::Hear { .. }
            | PerformAction::SetStemMute { .. }
            | PerformAction::SetStemLevel { .. }
            | PerformAction::ResetStems
            | PerformAction::StartPad
            | PerformAction::StopPad { .. }
            | PerformAction::SetPadLevel { .. }
            | PerformAction::NudgeTempo { .. }
            | PerformAction::ResetTempo => {}
        }
        self.put_if_near(inner, &performance)?;
        Ok(performance)
    }

    /// To `to`: queued for `when`; there at once, stopped.
    fn jump(
        &self,
        inner: &mut Inner,
        performance: &mut Performance,
        here: &Here,
        to: &Section,
        when: When,
        playing: bool,
    ) -> Result<(), PerformError> {
        if !playing {
            self.drop_moves(inner, performance);
            return self.engine.locate(to.start, false).map_err(stage_error(""));
        }
        let landing = match when {
            When::Now => moves::Landing {
                at: moves::round(here.at + here.margin, here.at, here.round),
                late: false,
            },
            When::EndOfBar => here.landing(End::Bar),
            When::EndOfSection => here.landing(End::Section),
        };
        self.queue(inner, performance, to_section(to), landing)
    }

    /// Queue a move, in place of the one queued.
    fn queue(&self, inner: &mut Inner, performance: &mut Performance, to: MoveTo, landing: moves::Landing) -> Result<(), PerformError> {
        self.call_off(inner);
        performance.queued = Some(QueuedMove {
            to,
            lands_at: landing.at,
            late: landing.late,
            count_in: 0,
        });
        self.queue_again(inner, performance)
    }

    fn go_round(&self, stretch: Option<(f64, f64)>) -> Result<(), PerformError> {
        self.engine.go_round(stretch).map_err(stage_error(""))
    }

    pub(crate) fn count(&self, inner: &mut Inner, from: f64, to: f64) {
        self.engine.count(Some((from, to)));
        inner.moving.counted_to = Some(to);
    }

    /// What was put to the engine for the move queued, taken back.
    fn call_off(&self, inner: &mut Inner) {
        let was = std::mem::take(&mut inner.moving);
        if was.frame.is_some() {
            self.engine.call_off();
        }
        if was.counted_to.is_some() {
            self.engine.count(None);
        }
    }

    /// The song is left, or stopped: nothing is queued in it, and no
    /// section goes round.
    pub(crate) fn drop_moves(&self, inner: &mut Inner, performance: &mut Performance) {
        self.call_off(inner);
        performance.queued = None;
        if performance.vamping.take().is_some() {
            // One that can't turn its loop off says so when it's asked to.
            let _ = self.engine.go_round(None);
        }
    }

    /// Where the song now ends sooner: its last section left out, in a set
    /// that rolls on into the next.
    pub(crate) fn ends_at(&self, inner: &Inner, performance: &Performance) -> Option<f64> {
        let queued = performance.queued.as_ref()?;
        let rolls = performance.next().is_some() && Self::rolls_on(inner, performance, performance.current);
        (rolls && matches!(queued.to, MoveTo::End { .. })).then_some(queued.lands_at)
    }

    /// Where the set rolls on, offline, worked out again from where it
    /// plays now: nowhere while a move is to come or a section goes round.
    pub(crate) fn queue_again(&self, inner: &mut Inner, performance: &Performance) -> Result<(), PerformError> {
        let Some(playing) = inner.set.playing else { return Ok(()) };
        if let Some(head) = self.engine.playhead() {
            inner.set.playing = Some(set_playback::Playing {
                from: head.seconds,
                since: inner.now,
                speed: head.rate,
                ..playing
            });
        }
        let ends = self.ends_at(inner, performance);
        let waits = performance.vamping.is_some() || performance.queued.is_some() && ends.is_none();
        if waits {
            if inner.set.queued.is_some() {
                inner.set = inner
                    .set
                    .apply(&SetAction::Unqueue, inner.now, self.engine.rate())
                    .map_err(set_refused)?;
            }
            return Ok(());
        }
        let end = ends.unwrap_or_else(|| self.span_of(inner, performance.current).end);
        self.queue_after(inner, performance, end)
    }

    /// Put the queued move to the engine if it's near.
    fn put_if_near(&self, inner: &mut Inner, performance: &Performance) -> Result<(), PerformError> {
        let Some(queued) = &performance.queued else { return Ok(()) };
        let head = self.head()?;
        // A nudge on its way waits: it's asked for again after.
        if inner.live.put.is_none() && head.moving || inner.moving.frame.is_some() || self.ends_at(inner, performance).is_some() {
            return Ok(());
        }
        let Some(left) = moves::until(head.seconds, head.round, queued.lands_at) else {
            return Ok(());
        };
        let fade = match queued.to {
            MoveTo::Stop { fade_ms } => f64::from(fade_ms) / 1000.0,
            MoveTo::Section { .. } | MoveTo::End { .. } => 0.0,
        };
        if left / head.rate.max(f64::EPSILON) > LEAD + fade {
            return Ok(());
        }
        if inner.live.put.take().is_some() {
            self.engine.call_off();
        }
        let frame = head.clock + self.frames(&head, left);
        self.put(inner, performance, &head, frame)
    }

    /// Put the queued move to the engine, for `frame` of its clock.
    fn put(&self, inner: &mut Inner, performance: &Performance, head: &Playhead, frame: u64) -> Result<(), PerformError> {
        let Some(queued) = &performance.queued else { return Ok(()) };
        match queued.to {
            MoveTo::Section { start, .. } | MoveTo::End { start } => self.engine.locate_at(start, frame),
            MoveTo::Stop { fade_ms } => {
                // No longer than there's left.
                let fade = u64::from(fade_ms) * u64::from(self.engine.rate()) / 1000;
                self.engine.stop_at(frame, fade.min(frame.saturating_sub(head.clock)))
            }
        }
        .map_err(stage_error(""))?;
        inner.moving.frame = Some(frame);
        Ok(())
    }

    /// Once every few milliseconds while the set plays: the queued move put
    /// to the engine as it nears, moved with the playhead, and done with
    /// once it's made or its place has gone by. Waits for nothing: a song
    /// being opened is left to it.
    ///
    /// # Errors
    ///
    /// The engine couldn't make the move: it's off.
    pub fn keep_moves(&self) -> Result<Kept, PerformError> {
        let Ok(inner) = self.inner.try_lock() else {
            return Ok(Kept::Nothing);
        };
        let mut inner = Held {
            inner,
            published: &self.published,
        };
        self.keep(&mut inner)
    }

    /// Have `queued` as the move that's coming, or none: another computer's,
    /// which plays the same song at the same place, so both make it on the
    /// same bar line. Nothing while this one doesn't play.
    ///
    /// # Errors
    ///
    /// The engine couldn't make it.
    pub fn mirror(&self, queued: Option<QueuedMove>) -> Result<(), PerformError> {
        let mut inner = self.lock();
        let playing = self.engine.playing();
        let Some(mut performance) = inner.stage.performance.clone().filter(|_| playing) else {
            return Ok(());
        };
        self.call_off(&mut inner);
        performance.queued = queued;
        inner.stage.performance = Some(performance.clone());
        if let Some(queued) = performance.queued.as_ref().filter(|queued| queued.count_in > 0) {
            let from = self.here(&self.head()?).bars_before(queued.lands_at, queued.count_in);
            self.count(&mut inner, from, queued.lands_at);
        }
        self.queue_again(&mut inner, &performance)?;
        self.put_if_near(&mut inner, &performance)
    }

    /// The frame the move queued is made on, once it's put to the engine.
    pub(crate) fn moves_on(inner: &Inner) -> Option<u64> {
        inner.moving.frame
    }

    pub(crate) fn keep(&self, inner: &mut Inner) -> Result<Kept, PerformError> {
        self.keep_live(inner)?;
        let Some(mut performance) = inner.stage.performance.clone() else {
            return Ok(Kept::Nothing);
        };
        if performance.queued.is_none() && performance.vamping.is_none() && inner.moving.counted_to.is_none() {
            return Ok(Kept::Nothing);
        }
        let Some(head) = self.engine.playhead() else {
            return Ok(Kept::Nothing);
        };
        let made = inner.moving.frame.is_some_and(|frame| head.clock >= frame);
        let playing = self.engine.playing();
        let stops = performance
            .queued
            .as_ref()
            .is_some_and(|queued| matches!(queued.to, MoveTo::Stop { .. }));
        if !playing || made && stops {
            // Stopped by the move, or by hand.
            if made {
                inner.moving.frame = None;
            }
            self.drop_moves(inner, &mut performance);
            inner.stage.performance = Some(performance);
            if inner.set.playing.is_some() {
                inner.set = inner
                    .set
                    .apply(&SetAction::StopSong, inner.now, self.engine.rate())
                    .map_err(set_refused)?;
            }
            return Ok(if made && stops { Kept::Stopped } else { Kept::Nothing });
        }
        if made {
            inner.moving = Moving::default();
            self.engine.count(None);
            performance.queued = None;
            // Out of the section it went round in.
            if performance.vamping.take().is_some() {
                self.go_round(None)?;
            }
            inner.stage.performance = Some(performance.clone());
            self.queue_again(inner, &performance)?;
            return Ok(Kept::Nothing);
        }
        // Its loop turned off by hand: it's played round no more.
        if performance.vamping.is_some() && head.round.is_none() {
            performance.vamping = None;
            inner.stage.performance = Some(performance.clone());
            self.queue_again(inner, &performance)?;
        }
        if performance.queued.is_none() && inner.moving.counted_to.is_some_and(|to| head.seconds >= to) {
            inner.moving.counted_to = None;
            self.engine.count(None);
        }
        let Some(queued) = &performance.queued else {
            return Ok(Kept::Nothing);
        };
        // On its way, or another move is: seen once it has landed.
        let landing = inner.moving.frame.is_some_and(|frame| head.clock + head.margin >= frame);
        if inner.moving.fixed || landing || head.moving && inner.moving.frame.is_none() {
            return Ok(Kept::Nothing);
        }
        match (moves::until(head.seconds, head.round, queued.lands_at), inner.moving.frame) {
            // Moved past it by hand.
            (None, _) => {
                self.call_off(inner);
                performance.queued = None;
                inner.stage.performance = Some(performance.clone());
                self.queue_again(inner, &performance)?;
            }
            // Moved, or played at another speed, since.
            (Some(left), Some(frame)) if (head.clock + self.frames(&head, left)).abs_diff(frame) > u64::from(self.engine.rate()) / 1000 => {
                self.engine.call_off();
                inner.moving.frame = None;
            }
            (Some(_), _) => {}
        }
        if let Err(why) = self.put_if_near(inner, &performance) {
            self.call_off(inner);
            performance.queued = None;
            inner.stage.performance = Some(performance);
            return Err(why);
        }
        Ok(Kept::Nothing)
    }

    /// Where `entry`'s song is played from: its beginning, or as many bars
    /// before the song in it as its plan counts in (as many as there are).
    pub(crate) fn plays_from(&self, inner: &mut Inner, entry: EntryId, start: f64) -> f64 {
        let bars = inner
            .resolved
            .as_ref()
            .and_then(|resolved| resolved.find(entry))
            .and_then(|(entry, _)| match &entry.piece {
                Piece::Song { plan, part: None, .. } => plan.count_in,
                _ => None,
            })
            .unwrap_or(0);
        if bars == 0 {
            return start;
        }
        let project = self.engine.project();
        let begins = render::song_start(&project.marks);
        let here = Here {
            sections: Vec::new(),
            end: begins,
            tempo: project.tempo,
            at: begins,
            margin: 0.0,
            round: None,
        };
        let from = here.bars_before(begins, bars).max(start);
        if from >= begins {
            return start;
        }
        self.count(inner, from, begins);
        from
    }
}
