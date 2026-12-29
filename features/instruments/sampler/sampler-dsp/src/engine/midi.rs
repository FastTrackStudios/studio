//! MIDI input for `SampleEngine` — note-on/off, CC dispatch, articulation
//! selection. Split out of `engine/mod.rs`; same impl, separate file.

use super::*;

/// The mode message that puts the controllers back.
const RESET_ALL_CONTROLLERS: u8 = 121;

impl SampleEngine {
    /// Process a MIDI note-on event.
    /// Note-on with a per-trigger articulation override (percussion routing).
    /// `articulation` fires only the matching articulation's zones for this
    /// hit, ignoring key — letting one shared drum pack serve many routed
    /// notes. `None` behaves like [`note_on`](Self::note_on).
    pub fn note_on_articulated(&mut self, note: u8, velocity: u8, articulation: Option<&str>) {
        let prev = self.trigger_articulation.take();
        self.trigger_articulation = articulation.filter(|s| !s.is_empty()).map(std::string::ToString::to_string);
        self.note_on(note, velocity);
        self.trigger_articulation = prev;
    }

    /// Play a pre-resolved route without copying its articulation on the
    /// audio thread. The route owns its name again when the note starts.
    pub fn note_on_routed(&mut self, note: u8, velocity: u8, articulation: &mut Option<String>) {
        std::mem::swap(&mut self.trigger_articulation, articulation);
        self.note_on(note, velocity);
        std::mem::swap(&mut self.trigger_articulation, articulation);
    }

    /// Resolve a pending CC58 velocity-GROUP (Trills → HTrills/WTrills, Marcato
    /// overlay variants → Marcato) to its concrete articulation using THIS
    /// note's velocity — identical to striking the equivalent keyswitch note.
    /// No-op unless the last CC58 selected a velocity-split group. Skipped for
    /// keyswitch notes (they select, not sound).
    pub(crate) fn resolve_pending_cc58(&mut self, velocity: u8) {
        let Some(gi) = self.pending_cc58_group else {
            return;
        };
        if let Some(v) = self
            .patch
            .spec
            .keyswitch
            .as_ref()
            .and_then(|ks| ks.notes.get(gi))
            .and_then(|kn| kn.value_for(velocity))
            .map(std::string::ToString::to_string)
        {
            self.apply_keyswitch_value(&v);
        }
    }

    /// Whether `artic` uses the monophonic legato-transition machinery. TRUE for
    /// a Legato-kind articulation, or a main sustain that has a *reciprocal* CC2
    /// vibrato pair (Nonvib↔Vibsus). FALSE for Tremolo/Harmonics/Col Legno/
    /// Trills/Marcato — `Sustain`/`Trill` kind with no reciprocal pair and no
    /// legato transitions, so in CSS every note is a fresh attack even while the
    /// global legato toggle is on. (Reciprocity is what rejects the false
    /// `find_vibrato_pair_id` matches: Tremolo→Nonvib, but Nonvib→Vibsus.)
    pub(crate) fn is_legato_capable_artic(&self, artic: &str) -> bool {
        // CSS marcato plays legato through its own two-stage transition.
        if self
            .patch
            .spec
            .articulation(artic)
            .is_some_and(|a| a.marcato_transition.is_some() || a.simple_transition.is_some())
        {
            return true;
        }
        let kind = self.patch.spec.articulation(artic).map(|a| a.kind.clone());
        if matches!(kind, Some(ArticulationKind::Legato)) {
            return true;
        }
        if !matches!(kind, Some(ArticulationKind::Sustain | ArticulationKind::Looped)) {
            return false;
        }
        // Pacific-style libraries have no CC2 vibrato pairs at all — any main
        // sustain is legato-capable when transition zones exist.
        if self.patch.spec.legato_cfg().style == crate::spec::LegatoStyle::Pacific {
            return true;
        }
        // Neither has any library without a CC2 vibrato dimension (Cinematic
        // Brass, a plain legato library): the reciprocity test below needs a
        // `vibrato_controller` and so answered "no" for EVERY sustain, and
        // such a library never played a transition — live or from a document,
        // whose annotator had scheduled them (it takes a declared legato
        // engine as the capability, `document::annotate`). Reciprocity exists
        // to tell Tremolo from Nonvib among CC2 pairs; with no pairs there is
        // nothing to tell apart.
        let no_vibrato_dimension = self.patch.spec.dynamics.vibrato_controller.as_deref().is_none_or(str::is_empty);
        if no_vibrato_dimension && self.patch.spec.legato_engine.is_some() {
            return true;
        }
        self.find_vibrato_pair_id(artic)
            .and_then(|p| self.find_vibrato_pair_id(&p))
            .as_deref()
            == Some(artic)
    }

    pub fn note_on(&mut self, note: u8, velocity: u8) {
        let turn = self.take_turn(note);
        self.in_turn(turn, note, |engine| engine.struck(note, velocity));
    }

    fn struck(&mut self, note: u8, velocity: u8) {
        // NI-piano Color / Dynamic Range, before anything looks at velocity.
        // Color is a velocity offset (r[keys.piano.color.velocity-offset]), so
        // it has to land here or zone selection, the per-velocity volume and
        // the filter cutoff all see the wrong number. A keyswitch is a command,
        // not a note, and must not be re-aimed by a tone control.
        let velocity = match self.piano_voice {
            Some(pv) if velocity > 0 && !self.keyswitch_notes.contains_key(&note) => {
                // The knobs as changes from the snapshot: the snapshot's own
                // Color — the library's offset included — is already in its
                // law, so it must not be applied a second time here.
                let mut delta = pv;
                delta.offsets.color = 0;
                let shift = delta.apply(velocity);
                // Then the script's voicing at the snapshot: the velocity the
                // note plays at, its velocity table and key term.
                let law = crate::piano_note_law::NoteOnLaw::of(pv.offsets.piano, pv.snapshot);
                let (played, law_db) = law.play(note, shift.velocity);
                let levels = crate::piano_release::SnapshotLevels::of(pv.offsets.piano, pv.snapshot);
                self.piano_trim_db = law_db + shift.trim_db + crate::piano_release::DRY_GROUP_DB + levels.instrument_db;
                played
            }
            _ => {
                self.piano_trim_db = 0.0;
                velocity
            }
        };
        // Polyphony: make room before the new note's voices spawn.
        if let Some(max) = self.max_notes
            && velocity > 0
            && !self.keyswitch_notes.contains_key(&note)
        {
            let repeats = self
                .patch
                .spec
                .performance
                .max_repeat_strikes
                .map_or(voice::MAX_REPEAT_STRIKES, |n| n as usize);
            self.voices.make_room_for_note_with(note, max, repeats);
        }

        // A pending CC58 velocity-group resolves to its concrete articulation
        // from THIS note's velocity before any routing decision — so the live
        // auto-divisi gate below and every downstream path see the real artic
        // (a playable note; keyswitch notes select via `try_keyswitch` instead).
        // (A generated trill note keeps the articulation its pair chose.)
        if velocity > 0 && !self.trill_bypass && !self.keyswitch_notes.contains_key(&note) {
            self.resolve_pending_cc58(velocity);
        }

        // Trills from key pairs (see `PerformanceSpec::trill_pair`), read
        // through a second handle on the patch: no copy of the spec
        let patch = std::sync::Arc::clone(&self.patch);
        if velocity > 0
            && !self.trill_bypass
            && !self.keyswitch_notes.contains_key(&note)
            && let Some(tp) = patch.spec.performance.trill_pair.as_ref()
            && (self.articulation.eq_ignore_ascii_case(&tp.half) || self.articulation.eq_ignore_ascii_case(&tp.whole))
        {
            let now = self.frames_rendered;
            let window = ms_to_frames_f(tp.window_ms, self.sample_rate) as u64;
            match self.trill_first.take() {
                Some((first, vel, at)) if now.saturating_sub(at) <= window && matches!(note.abs_diff(first), 1 | 2) => {
                    let artic = name(if note.abs_diff(first) == 1 { &tp.half } else { &tp.whole });
                    let due = at + ms_to_frames_f(tp.delay_ms, self.sample_rate) as u64;
                    self.trill_due = Some((due, note.min(first), vel, artic));
                    self.trill_silent[usize::from(note.max(first) & 127)] = true;
                }
                _ => {
                    if let Some((lone, ..)) = self.trill_first {
                        self.trill_silent[usize::from(lone & 127)] = true;
                    }
                    self.trill_first = Some((note, velocity, now));
                }
            }
            return;
        }

        // Live auto-divisi (StrictLive + mono-legato patch): the greedy line
        // allocator decides which mono line the note belongs to and whether
        // it may legato — see `live_divisi_note_on`. Lookahead mode has no
        // such gates (the document knows the actual voice-leading), and
        // non-legato material (shorts, percussion, pianos) is line-agnostic.
        if velocity > 0
            && self.play_mode == PlayMode::StrictLive
            && self.live_divisi_applicable()
            && !self.keyswitch_notes.contains_key(&note)
        {
            self.live_divisi_note_on(note, velocity);
            return;
        }
        self.note_on_line(0, note, velocity);
    }

    /// Whether the live auto-divisi allocator governs note-ons right now:
    /// zoned patch, legato enabled, and a sustain-family articulation
    /// selected (the mono-legato branch of `note_on_line`).
    pub(crate) fn live_divisi_applicable(&self) -> bool {
        self.patch.is_zoned() && self.legato_enabled && self.is_legato_capable_artic(&self.articulation)
    }

    /// Live auto-divisi with legato gating (see `docs/plan/document-mode.md`,
    /// "Auto-divisi" → live gating). Greedy, reactive, deterministic given
    /// the same input event stream:
    ///
    /// - **Simultaneity gate**: notes within `live_chord_window_ms` of the
    ///   previous onset are a chord — fresh sustain attacks on separate
    ///   lines (allocated in arrival order; a zero-latency engine cannot
    ///   buffer to rank a chord it hasn't finished hearing), never legato.
    /// - **Interval gate**: a note continues an existing line as LEGATO only
    ///   if within `live_legato_interval_max` semitones of that line's
    ///   sounding note (nearest line wins; ties → lowest line id), or of a
    ///   line's just-released note (abutment within the chord window).
    ///   Transitions run through the reactive countdown, which `StrictLive`
    ///   times from the `low_latency` tables.
    /// - Otherwise: fresh attack on a free line (LRU-silent first; if every
    ///   line is sounding, the least-recently-active line is retagged).
    pub(crate) fn live_divisi_note_on(&mut self, note: u8, velocity: u8) {
        // The same per-note bookkeeping `note_on_line` does. Without it the
        // velocity zone of a fresh live note came from the PREVIOUS note (90 at
        // startup), so a soft first note took the zone-2 attack swap —
        // body muted 40 ms and a Legzero attack voice on top — where Kontakt
        // plays the plain body (probe null test).
        self.voices.begin_strike();
        self.last_velocity = velocity;
        self.recent_velocity = (((self.recent_velocity as u16 * 3 + velocity as u16) / 4) as u8).max(1);
        self.note_strike_vel[note as usize] = velocity;
        let now = self.frames_rendered;
        let window = ms_to_frames(self.patch.spec.live_chord_window_ms.max(0.0).round() as u32, self.sample_rate) as u64;
        // The live version's gate, per articulation (`LiveSpec::legato_interval_max`).
        let interval_max = i16::from(self.live_version(&self.articulation).legato_interval_max);
        let chord = self.live_last_onset.is_some_and(|f| now.saturating_sub(f) <= window);
        self.live_last_onset = Some(now);

        // Legato continuation target: nearest sounding line within the
        // interval gate, else a just-released line whose note abuts.
        // `(interval, line, released-from)`; ascending line order breaks ties.
        let mut target: Option<(i16, LineId, Option<u8>)> = None;
        if !chord {
            for (li, l) in self.lines.iter().enumerate() {
                if let Some(cur) = l.note {
                    let iv = (cur as i16 - note as i16).abs();
                    if iv <= interval_max && target.is_none_or(|(best, _, _)| iv < best) {
                        target = Some((iv, li, None));
                    }
                }
            }
            if target.is_none() {
                for (li, l) in self.lines.iter().enumerate() {
                    if l.note.is_some() || now.saturating_sub(l.last_release_frame) > window {
                        continue;
                    }
                    if let Some(rel) = l.released_note {
                        let iv = (rel as i16 - note as i16).abs();
                        if iv <= interval_max && target.is_none_or(|(best, _, _)| iv < best) {
                            target = Some((iv, li, Some(rel)));
                        }
                    }
                }
            }
        }

        let li = match target {
            Some((_, li, _)) => li,
            None => self.alloc_free_line(),
        };
        self.set_active_line(li);
        self.deferred_note_off_velocities.remove(&note);
        self.held_notes.insert(note, velocity);
        self.note_on_frame.insert(note, self.frames_rendered);
        self.strike[usize::from(note & 127)] = (velocity, self.piano_trim_db);
        let l = self.line_mut();
        l.order.retain(|&n| n != note);
        l.order.push(note);
        l.last_activity = now;
        l.released_note = None;

        match target {
            // Continue the line: reactive transition (low_latency-timed).
            Some((_, _, None)) => {
                let cur = self.line().note.expect("sounding target line");
                self.start_legato_transition(cur, note, velocity);
            }
            // Abutting re-entry on a just-released line: transition from the
            // released note (the recorded slur carries the connection).
            Some((_, _, Some(rel))) => {
                self.start_legato_transition(rel, note, velocity);
            }
            // Fresh sustain attack on its own line — the first-note branch of
            // `note_on_line`, line for line.
            None => {
                self.play_direction = "up";
                self.trigger_zoned_sustain(note);
                self.spawn_attack_layer(note);
                self.spawn_marcato_overlay(note, velocity);
                self.ab_anchor_frame = now;
                let l = self.line_mut();
                l.note = Some(note);
                l.last_onset_frame = now;
                l.marcato_ioi = None;
                l.connected = false;
            }
        }
    }

    /// Pick a line for a fresh live attack: the least-recently-active SILENT
    /// line (fresh lines have activity 0, so from silence a chord fans out
    /// as line 0, 1, 2, …). If every line is sounding, retag the
    /// least-recently-active one (its old voices ring on until their own
    /// note-offs; the global fallback in `note_off` still finds them).
    pub(crate) fn alloc_free_line(&mut self) -> LineId {
        let mut best_free: Option<(u64, LineId)> = None;
        let mut best_any: Option<(u64, LineId)> = None;
        for (li, l) in self.lines.iter().enumerate() {
            let free = l.note.is_none() && matches!(l.state, LegatoState::Idle);
            if free && best_free.is_none_or(|(k, _)| l.last_activity < k) {
                best_free = Some((l.last_activity, li));
            }
            if best_any.is_none_or(|(k, _)| l.last_activity < k) {
                best_any = Some((l.last_activity, li));
            }
        }
        let li = best_free.or(best_any).map_or(0, |(_, li)| li);
        // Stealing a sounding line: clear its bookkeeping so the new note
        // owns it (the old note's voices release via the global fallback).
        let l = &mut self.lines[li];
        if let Some(note) = l.note.take() {
            // No line owns it now: its key-up looks for it on every one.
            self.stolen[usize::from(note & 127)] = true;
        }
        l.order.clear();
        l.state = LegatoState::Idle;
        li
    }

    /// The line that currently owns `note` (sounding on it, or held in its
    /// press order — which includes pending transition targets).
    pub(crate) fn line_owning(&self, note: u8) -> Option<LineId> {
        self.lines
            .iter()
            .position(|l| l.note == Some(note))
            .or_else(|| self.lines.iter().position(|l| l.order.contains(&note)))
    }

    /// [`note_on_line`](Self::note_on_line) carrying the document
    /// scheduler's pre-roll lead (wall frames from this call to the note's
    /// grid tick). Every attack voice spawned by this dispatch is held back
    /// by `lead − its zone's measured heard-arrival` (`ZoneSpec::arrival_ms`)
    /// so the note is HEARD exactly on the tick — per round-robin (the
    /// per-RR replacement for the single global
    /// `short_note_timing.pre_delay_ms`), per mic, per dynamic layer.
    /// Zones without a measurement fall back to the historical claim
    /// (shorts: `pre_delay_ms`; sustains: heard-at-trigger).
    pub fn note_on_line_lead(&mut self, line: LineId, note: u8, velocity: u8, lead: u64) {
        self.spawn_align_lead = (lead > 0).then_some(lead);
        self.note_on_line(line, note, velocity);
        self.spawn_align_lead = None;
    }

    /// Line-addressed note-on: mono-line legato bookkeeping happens on
    /// `line`, and spawned voices are tagged with it. The channel-less
    /// [`note_on`](Self::note_on) uses line 0 (live single-line play).
    pub fn note_on_line(&mut self, line: LineId, note: u8, velocity: u8) {
        // Everything this note-on spawns is one strike to a polyphony limit.
        self.voices.begin_strike();
        self.set_active_line(line);
        self.last_velocity = velocity;
        if velocity == 0 {
            self.note_off_line(line, note);
            return;
        }

        // Track a lightly-smoothed recent velocity (75% history, 25% new) as a
        // proxy for current playing dynamic — used to scale note-independent
        // ambience (pedal/mechanical noise). Also remember this note's strike
        // velocity so its release tail can match it.
        self.keys_down[usize::from(note & 127)] = true;
        // Struck again under the pedal, its key is down again: the pedal
        // coming up doesn't let go of it.
        self.deferred_note_off_velocities.remove(&note);
        self.recent_velocity = (((self.recent_velocity as u16 * 3 + velocity as u16) / 4) as u8).max(1);
        self.note_strike_vel[note as usize] = velocity;

        // Velocity-sensitive keyswitches (CSS-style): a keyswitch note selects
        // an articulation / mode and does NOT sound.
        // A release-type key latches a type, sounding nothing; an override
        // key struck hard releases the held notes (`ReleaseTypesSpec`).
        if self.release_type_key(note, velocity) {
            return;
        }

        if self.try_keyswitch(note, velocity) {
            return;
        }

        self.resolve_pending_cc58(velocity);

        // A script legato's natural key toggles it and sounds nothing.
        if self.script_natural_key(note) {
            return;
        }

        // A key outside the articulation's playable range plays nothing
        // (MOJO 2: the whole note callback sits in `if in_range(note,
        // %ArtRange[art])`, script_1.ksp:25170).
        if let Some(a) = self.patch.spec.articulation(&self.articulation)
            && let [lo, hi] = a.key_range[..]
            && !(lo..=hi).contains(&note)
        {
            return;
        }
        // The first note of another articulation cuts everything sounding
        // (MOJO 2's DoArticulationCutoff, 25171).
        let cut = self.patch.spec.performance.artic_change_fade_ms;
        if cut > 0.0 {
            if self
                .last_note_artic
                .as_deref()
                .is_some_and(|a| !a.eq_ignore_ascii_case(&self.articulation))
            {
                self.voices.fade_out_all(ms_to_frames_f(cut, self.sample_rate));
                self.clear_divisi();
            }
            self.last_note_artic = Some(self.articulation);
        }

        // A fretted instrument places the note on a string (`fretboard.rs`).
        if self.fretted_note_on(note, velocity) {
            return;
        }

        if self.patch.is_zoned() {
            // CSS-style legato: a legato articulation, with another note already
            // held, plays a delayed directional transition (the famous latency).
            // The first note of a phrase — or any non-legato articulation —
            // sounds immediately.
            let kind = self.patch.spec.articulation(&self.articulation).map(|a| a.kind.clone());
            let is_legato = matches!(kind, Some(ArticulationKind::Legato));
            // Held + CC1-crossfaded: sustains, tremolo, harmonics, and trills.
            let is_sustain = matches!(
                kind,
                Some(ArticulationKind::Sustain | ArticulationKind::Looped | ArticulationKind::Trill)
            );
            // One-shot, velocity-picked dynamic: spiccato/staccato/sfz/pizz/etc.
            let is_short = matches!(kind, Some(ArticulationKind::Short | ArticulationKind::OneShot));
            self.held_notes.insert(note, velocity);
            self.note_on_frame.insert(note, self.frames_rendered);
            self.strike[usize::from(note & 127)] = (velocity, self.piano_trim_db);

            // Only TRUE legato articulations take the monophonic transition
            // path: a Legato-kind artic, or a main sustain that has a CC2
            // vibrato pair (Nonvib↔Vibsus). Tremolo/Harmonics/Col Legno/Trills/
            // Marcato are `Sustain`/`Trill` kind but have NO vibrato pair and NO
            // legato transitions — in CSS every note is a fresh attack, so they
            // must take the polyphonic sustain path even while legato is toggled
            // on globally (otherwise a repeated/held note fires a *Nonvib*
            // transition under a muted CSS_W sustain → silence / wrong tone).
            let legato_capable = self.is_legato_capable_artic(&self.articulation);

            if legato_capable && self.legato_enabled {
                // Monophonic legato line (CSS default). CSS plays its *sustain*
                // articulation (e.g. "Nonvib") legato — the Leg/NVLeg samples are
                // the sustain body's transitions — so any long articulation, not
                // just a Legato-kind one, takes this path when legato is enabled.
                // Track press order for last-note-priority fall-back on release.
                let l = self.line_mut();
                l.order.retain(|&n| n != note);
                l.order.push(note);
                match self.line().note {
                    // First note of the phrase: sounds immediately, no transition.
                    None => {
                        self.play_direction = "up";
                        self.trigger_zoned_sustain(note);
                        // Pacific atk+sus: layer the one-shot attack on a
                        // fresh phrase start (no-op without `attack_artic`).
                        self.spawn_attack_layer(note);
                        self.spawn_marcato_overlay(note, velocity);
                        let now = self.frames_rendered;
                        // `$0nind := $e44qy` (script 17528) — the AB dip's
                        // anchor is planted here and nowhere else.
                        self.ab_anchor_frame = now;
                        let l = self.line_mut();
                        l.note = Some(note);
                        l.last_onset_frame = now;
                        l.marcato_ioi = None;
                        l.connected = false;
                    }
                    // Transition from the currently-sounding note to this one,
                    // delayed by the velocity-mapped legato latency. A note that
                    // arrives mid-transition just re-targets it (fast runs
                    // collapse to the latest note — never dropped, never stacked).
                    Some(cur) => self.start_legato_transition(cur, note, velocity),
                }
            } else if is_legato || is_sustain {
                // Held: polyphonic sustain / trill (legato OFF for legato artics),
                // full CC1 dynamic + CC2 vibrato blend, loops to hold.
                self.play_direction = "up";
                self.trigger_zoned_sustain(note);
            } else if is_short {
                // One-shot short: velocity picks the dynamic layer, nearest-key
                // pitch-shift, plays to completion (a phrase articulation
                // schedules its hits instead).
                if !self.phrase_note_on(note, velocity) && !self.script_legato_note_on(note, velocity) {
                    self.trigger_zoned_short(note, velocity);
                }
            } else {
                // Anything unusual: fall back to the generic zoned trigger.
                self.trigger_zoned(note, velocity, ZoneTrigger::Attack, true);
            }
            return;
        }

        // Legzero: same note re-trigger while sustain pedal is held.
        let legzero = self.cc64_held && self.held_notes.contains_key(&note);

        // Whether any other note is currently held (legato condition).
        let other_held = self.held_notes.keys().any(|&n| n != note);

        self.held_notes.insert(note, velocity);
        self.note_on_frame.insert(note, self.frames_rendered);
        self.strike[usize::from(note & 127)] = (velocity, self.piano_trim_db);
        self.deferred_note_off_velocities.remove(&note);

        let artic_kind = self.patch.spec.articulation(&self.articulation).map(|a| a.kind.clone());

        match artic_kind {
            Some(ArticulationKind::Sustain | ArticulationKind::Looped) => {
                if legzero {
                    self.trigger_legzero(note, velocity);
                } else if other_held && self.legato_enabled {
                    self.initiate_legato(note, velocity);
                } else {
                    self.trigger_sustain(note);
                }
            }
            Some(ArticulationKind::Short | ArticulationKind::OneShot) => {
                self.trigger_short(note, velocity);
            }
            Some(ArticulationKind::Legato | ArticulationKind::Release) => {
                // These are not triggered directly by note-on.
            }
            Some(ArticulationKind::Trill | ArticulationKind::Special) => {
                // Treat special/trill as sustain for basic playback.
                self.trigger_sustain(note);
            }
            None => {
                tracing::warn!(
                    artic = %self.articulation,
                    "note_on: unknown articulation — skipping"
                );
            }
        }
    }

    /// Process a MIDI note-off event. Channel-less (live) note-offs route to
    /// the line that owns the note — the live allocator may have placed it
    /// anywhere; single-line play always resolves to line 0.
    pub fn note_off(&mut self, note: u8) {
        let line = self.line_owning(note).unwrap_or(0);
        self.note_off_line(line, note);
    }

    /// Line-addressed note-off (see [`note_on_line`](Self::note_on_line)).
    pub fn note_off_line(&mut self, line: LineId, note: u8) {
        // Release samples this note-off triggers are a strike of their own.
        self.voices.begin_strike();
        self.set_active_line(line);
        let release_velocity = self.cc1;
        self.note_off_with_velocity_on_line(note, release_velocity);
    }

    pub fn note_off_with_velocity(&mut self, note: u8, release_velocity: u8) {
        let line = self.line_owning(note).unwrap_or(0);
        self.set_active_line(line);
        self.note_off_with_velocity_on_line(note, release_velocity);
    }

    pub(crate) fn note_off_with_velocity_on_line(&mut self, note: u8, release_velocity: u8) {
        self.in_turn(self.turn_of(note), note, |engine| engine.let_go(note, release_velocity));
    }

    fn let_go(&mut self, note: u8, release_velocity: u8) {
        self.keys_down[usize::from(note & 127)] = false;
        // A pair let go of before its trill began: it doesn't begin.
        if self.trill_due.as_ref().is_some_and(|due| due.1 == note) {
            self.trill_due = None;
            return;
        }
        // A key a trill pair absorbed sounds nothing, so its key-up neither.
        if std::mem::take(&mut self.trill_silent[usize::from(note & 127)]) {
            return;
        }
        if self.trill_first.is_some_and(|(n, ..)| n == note) {
            self.trill_first = None;
            return;
        }
        // A phrase key's hits ring to their ends: its key-up only ends the
        // phrase (see `phrase.rs`).
        if self.phrase_note_off(note) {
            return;
        }
        let release_frames = self.pedal_release_frames();
        if self.cc64_held && !self.patch.spec.performance.pedal_ignored {
            // Sustain pedal held — defer release.
            self.deferred_note_off_velocities.insert(note, release_velocity);
            tracing::debug!(note, release_velocity, "pedal defer");
            return;
        }
        self.held_notes.remove(&note);
        self.deferred_note_off_velocities.remove(&note);
        self.trace_push(TraceKind::NoteOff { note });
        self.reread_release_times(note);
        if self.fretted_note_off(note) {
            return;
        }
        if self.patch.is_zoned() {
            let cur_line = self.cur_line as u8;
            if std::mem::take(&mut self.stolen[usize::from(note & 127)]) {
                // Its line was taken by a later note (a chord of more keys
                // than lines): what it left there ends with the key, on
                // whichever line it is. Struck again since, the line it has
                // now ends as any other.
                let release = if self.own_release {
                    release_frames
                } else {
                    let ms = self.patch.spec.performance.sustain_noteoff_ms;
                    ms_to_frames(ms, self.sample_rate).max(release_frames)
                };
                let owner = self.line_owning(note);
                for line in (0..self.lines.len()).filter(|line| Some(*line) != owner) {
                    self.voices.note_off_line(line as u8, note, Some(release));
                }
                if owner.is_none() {
                    self.release_sample_notes[usize::from(note & 127)].clear();
                    self.divisi_note_off(note);
                    return;
                }
            }
            if self.script_legato_note_off(note) {
                self.line_mut().order.retain(|&n| n != note);
                return;
            }
            let held = std::mem::take(&mut self.release_sample_notes[usize::from(note & 127)]);
            if !held.is_empty() {
                self.line_mut().order.retain(|&n| n != note);
                // the key-up reaches every voice's envelope; the script's
                // fade only the key's tracked body (below)
                self.voices.release_note_envelopes(cur_line, note);
                for (artic, dynamic, velocity) in held {
                    self.script_release(cur_line, note, &artic, &dynamic, velocity);
                }
                self.divisi_note_off(note);
                return;
            }
            self.divisi_note_off(note);
            let of_line = self.line().order.contains(&note);
            self.line_mut().order.retain(|&n| n != note);
            let sounding = self.line().note == Some(note);
            // Monophonic legato: releasing the SOUNDING note falls back to the
            // most-recent still-held note via a legato transition; releasing the
            // line's last note ends it. Lifting a held-but-silent key is a no-op.
            // (A key struck with legato off is on no line, and ends as any;
            // a keyswitch's sounded nothing to end.)
            let another = !sounding && self.line().note.is_some();
            let silent = of_line || self.keyswitch_notes.contains_key(&note);
            if self.legato_enabled && another && silent {
                return;
            }
            if sounding {
                // Live mono legato: releasing the SOUNDING note falls back to
                // the most-recent still-held note via a transition. In LOOKAHEAD
                // (document) mode the annotator schedules every transition, so a
                // note-off must NOT synthesize one — that races the scheduled
                // prefire and DOUBLES the arrived voice (seen when a fast
                // passage's legato lead-in outruns the note length). Document
                // note-offs only end phrases.
                // (Nor does one whose legato was turned off under it.)
                if self.legato_enabled && self.play_mode != PlayMode::Lookahead {
                    // A transition away from this note is already counting
                    // down (the overlap delay outlasts the key-up): Kontakt
                    // fires that ONE transition on schedule and leaves the old
                    // body untouched until then — starting another here fired
                    // it twice (null test, 80 ms legato).
                    if matches!(self.line().state, LegatoState::Pending { from_note, .. } if from_note == note) {
                        return;
                    }
                    if let Some(&prev) = self.line().order.last() {
                        // Fall back at a medium transition speed.
                        let fallback_vel = self.patch.spec.legato_cfg().fallback_velocity;
                        self.start_legato_transition(note, prev, fallback_vel);
                        return;
                    }
                }
                // Line ends — remember what/when for the live allocator's
                // "just released" abutment gate.
                let now = self.frames_rendered;
                let l = self.line_mut();
                l.note = None;
                l.released_note = Some(note);
                l.last_release_frame = now;
            }
            // The line's, not a key's beside it.
            let ioi = if another { None } else { self.line_mut().marcato_ioi.take() };
            let marcato_phrase = self.marcato_transition().zip(ioi);
            // Recorded release tail (CSS Vsusrel/NVrel) — default OFF
            // (`$4p5kj=0`, spec §6). Only fires when "Releases" is enabled.
            if !self.spawn_piano_release(note) {
                // Zones a pack plays at a key-up (an SFZ's `trigger=release`),
                // as hard as the key was struck.
                if self.releases_enabled {
                    self.trigger_zoned(note, self.note_strike_vel[usize::from(note & 127)], ZoneTrigger::Release, false);
                    self.spawn_release(note);
                }
            }
            // Held-sustain note-off (spec §6): immediate note_off + overlapping
            // fade (~`$tukcw=200` ms). This line's voices only, so a unison
            // note held by another divisi line keeps sounding.
            let sus_off = self.key_up_frames(note, release_frames);
            self.voices.note_off_line(cur_line, note, Some(sus_off));
            // the script's own fade over that release (CSB / CSW `fade_out`)
            let cut = self.patch.spec.performance.sustain_noteoff_cut_ms;
            if cut > 0.0 {
                self.voices.cut_release_line(cur_line, note, ms_to_frames_f(cut, self.sample_rate));
            }
            // A note reached by a marcato transition: its transition voice
            // fades by that transition's IOI (the body keeps the held-time
            // fade — measured, Kontakt ends a phrase note like a single one).
            if let Some((mt, ioi)) = marcato_phrase {
                let lt = crate::spec::ksp_lerp(&mt.lt_noteoff_ms, ioi as i64) as f32;
                self.voices
                    .fade_out_note_line(cur_line, note, ms_to_frames_f(lt, self.sample_rate), 0);
            }
            return;
        }
        self.do_note_off_with_release_frames(note, release_velocity, release_frames);
    }

    /// How long a zoned pack's `note` fades once it's let go of, by its key
    /// or by the pedal after it: the player's own release, else what the
    /// articulation says for how long it was held, else the pack's
    /// (`release_frames`, no shorter than its held-sustain note-off).
    pub(crate) fn key_up_frames(&self, note: u8, release_frames: usize) -> usize {
        if self.own_release {
            return release_frames;
        }
        let by_held = self
            .patch
            .spec
            .articulation(&self.articulation)
            .map(|a| a.release_ms_by_held.as_slice())
            .unwrap_or_default();
        if by_held.is_empty() {
            return ms_to_frames(self.patch.spec.performance.sustain_noteoff_ms, self.sample_rate).max(release_frames);
        }
        let held_ms = self
            .note_on_frame
            .get(&note)
            .map_or(1000.0, |&f| frames_to_ms(self.frames_rendered.saturating_sub(f), self.sample_rate));
        ms_to_frames_f(crate::spec::lerp_table(by_held, held_ms), self.sample_rate)
    }

    /// The release of a note the sustain pedal lets go of, where it is now.
    fn pedal_release_length(&self) -> f32 {
        let floor = if self.own_release {
            1
        } else {
            ms_to_frames(self.patch.spec.performance.sustain_noteoff_ms, self.sample_rate)
        };
        self.pedal_release_frames().max(floor).max(1) as f32
    }

    /// A tempo-synced length's take and stretch (`TimedLengthSpec`).
    fn timed_take(&self, artic: &str) -> Option<(Name, f64)> {
        let t = self.patch.spec.articulation(artic)?.timed_length.clone()?;
        let c = usize::from(t.beats_cc & 127);
        let beats = if self.cc_sent[c] {
            i32::from(self.cc_values[c]) * 15 / 127 + 1
        } else {
            t.beats
        };
        let (take, pct) = timed_length_take(&t, self.quarter_us, beats)?;
        Some((name(t.takes.get(take)?), self.stretch_ratio(pct)))
    }

    /// The articulation's key noise after a note (`KeynoiseSpec`): tried on
    /// a note other than the last tried, `random(1, 100) <= chance`, then
    /// the zone of `random(1, 127)`'s band at the spec's key, its own
    /// strike, fading out from its start.
    pub(crate) fn keynoise(&mut self, artic: &str, note: u8, velocity: u8, player: usize) {
        let Some(kn) = self.patch.spec.articulation(artic).and_then(|a| a.keynoise.clone()) else {
            return;
        };
        let forced = kn.force_key.is_some_and(|k| self.keys_down[usize::from(k & 127)]);
        let last = &mut self.players.keynoise_last[player];
        if *last == Some(note) && !forced {
            return;
        }
        *last = Some(note);
        if self.script_draw(1, 100) > kn.chance_pct && !forced {
            return;
        }
        let v = self.script_draw(1, 127) as u8;
        let Some(idx) = self.zone_keys.get(usize::from(kn.key)).and_then(|c| {
            c.iter().map(|&i| i as usize).find(|&i| {
                let z = &self.patch.spec.zones[i];
                (z.vel_min..=z.vel_max).contains(&v) && self.zone_passes(z, &kn.artic, "", "")
            })
        }) else {
            return;
        };
        let gain = kn.gain_db.get(usize::from(velocity.min(127))).map_or(1.0, |&db| db_to_gain(db));
        let saved = (self.spawn_extra_start, self.spawn_fade_in, self.spawn_stretch);
        (self.spawn_extra_start, self.spawn_fade_in, self.spawn_stretch) = (0, 0, 1.0);
        self.voices.begin_strike();
        let strike = self.voices.current_strike();
        self.spawn_zone_voice(idx, kn.key, VoiceKind::Short, gain, None, 0.0);
        (self.spawn_extra_start, self.spawn_fade_in, self.spawn_stretch) = saved;
        self.voices
            .fade_out_strike_bodies(strike, ms_to_frames_f(kn.fade_ms, self.sample_rate));
    }

    /// A script's release (`ArticulationSpec::release_sample`): `note`'s
    /// voices fade out over `fade_ms` and a zone of the release articulation
    /// in the note-on's `dynamic` starts `start_ms` in, at
    /// `gain_db[velocity]` (its own `amp_env` fades it in and out).
    pub(crate) fn script_release(&mut self, line: u8, note: u8, artic: &str, dynamic: &str, velocity: u8) {
        let Some(a) = self.patch.spec.articulation(artic) else {
            return;
        };
        // The release type (`ReleaseTypesSpec`): a pending override first,
        // else the latched one; a key outside the type's range plays the
        // normal release (36448-36481).
        let (rs, muted) = match a.release_types.clone() {
            Some(rt) => {
                let t = self
                    .release_override
                    .take()
                    .unwrap_or_else(|| self.release_type_latched.unwrap_or(rt.latched));
                let pick = rt.types.get(usize::from(t)).filter(|r| {
                    let [lo, hi] = r.key_range[..] else {
                        return true;
                    };
                    (lo..=hi).contains(&note)
                });
                let Some(rs) = pick.or(rt.types.first()).cloned() else {
                    return;
                };
                (rs, rt.cutoff && !self.articulation.eq_ignore_ascii_case(artic))
            }
            None => match a.release_sample.clone() {
                Some(rs) => (rs, false),
                None => return,
            },
        };
        // the variant (a controller's choice of zone group), and its own
        // offset and fade
        let variant = rs.variant_cc.map(|cc| {
            let c = usize::from(cc & 127);
            if self.cc_sent[c] {
                rs.variant_edges.iter().filter(|&&e| self.cc_values[c] >= e).count()
            } else {
                usize::from(rs.variant_default)
            }
        });
        let start_ms = variant.and_then(|i| rs.variant_start_ms.get(i).copied()).unwrap_or(rs.start_ms);
        let fade_ms = variant.and_then(|i| rs.variant_fade_ms.get(i).copied()).unwrap_or(rs.fade_ms);
        let fade = ms_to_frames_f(fade_ms, self.sample_rate);
        let ensemble = self.players_active();
        if ensemble {
            // every player's body of the key (`%gbku1[10·note + p]`)
            self.players_fade_bodies(note, fade);
            if let Some(strike) = self.release_body_strike[usize::from(note & 127)].take() {
                self.voices.fade_out_strike_bodies(strike, fade);
            }
        } else {
            match self.release_body_strike[usize::from(note & 127)] {
                Some(strike) => self.voices.fade_out_strike_bodies(strike, fade),
                None => self.voices.fade_out_note_bodies(line, note, fade),
            }
        }
        let rr = self
            .short_random_rr(&rs.artic, note, 0)
            .unwrap_or_else(|| self.forced_rr.map_or(self.zone_rr_counter, |f| f as usize));
        // Another articulation selected: the release is silent, its round
        // robin drawn all the same (`$12s10`, 36567).
        if muted {
            if ensemble && self.divisi_applies(artic) {
                self.divisi_note_off(note);
            }
            return;
        }
        // its zones: the note-on's layer, the variant's, or any
        let dynamic = if rs.layered {
            dynamic.to_string()
        } else {
            variant.and_then(|i| rs.variants.get(i).cloned()).unwrap_or_default()
        };
        let Some(idx) = self
            .find_layer_zone_rr_index(&rs.artic, &dynamic, note, rr)
            .or_else(|| self.find_layer_zone(&rs.artic, "", &dynamic, note, rr))
        else {
            return;
        };
        let gain = rs.gain_db.get(usize::from(velocity.min(127))).map_or(1.0, |&db| db_to_gain(db));
        let saved = (self.spawn_fade_in, self.spawn_delayed_fade);
        if ensemble {
            // the release type's range moves the extra players' keys
            // (`%ArtRange[$jqs2e]`), else the parent articulation's
            let range = match rs.key_range[..] {
                [lo, hi] => Some((lo, hi)),
                _ => self.patch.spec.articulation(artic).and_then(|a| match a.key_range[..] {
                    [lo, hi] => Some((lo, hi)),
                    _ => None,
                }),
            };
            if rs.tail_ms > 0.0 {
                self.spawn_fade_in = fade;
                self.spawn_delayed_fade = Some((fade, ms_to_frames_f(rs.tail_ms, self.sample_rate)));
            }
            let parent = artic.to_string();
            self.players_release(&parent, &rs.artic, &dynamic, note, rr, range, gain, start_ms);
            (self.spawn_fade_in, self.spawn_delayed_fade) = saved;
            return;
        }
        let offset = self.script_offset(idx, kontakt_offset_frames(start_ms, self.sample_rate));
        // its own envelope: fade in over the fade, `wait(fade)`, fade out
        // over the tail (36892-36970)
        if rs.tail_ms > 0.0 {
            self.spawn_fade_in = fade;
            self.spawn_delayed_fade = Some((fade, ms_to_frames_f(rs.tail_ms, self.sample_rate)));
        }
        self.spawn_zone_voice_at(idx, note, VoiceKind::Release, gain, None, 0.0, offset);
        (self.spawn_fade_in, self.spawn_delayed_fade) = saved;
    }

    /// A release-type key (`ReleaseTypesSpec`): a type key latches its type;
    /// an override key struck hard while notes of the articulation are held
    /// releases them all now, lowest first, the first with its type
    /// (25057-25110, 25162-25169). `true` when the key was taken.
    fn release_type_key(&mut self, note: u8, velocity: u8) -> bool {
        let Some((artic, rt)) = self
            .patch
            .spec
            .articulations
            .iter()
            .find_map(|a| a.release_types.clone().map(|rt| (a.id.clone(), rt)))
        else {
            return false;
        };
        if let Some(t) = rt.keys.iter().position(|&k| k == note) {
            self.release_type_latched = Some(t as u8);
            return true;
        }
        if velocity < rt.override_velocity.max(1) {
            return false;
        }
        let Some(t) = rt.overrides.as_chunks::<2>().0.iter().find(|p| p[0] == note).map(|p| p[1]) else {
            return false;
        };
        let held: Vec<u8> = (0..128u8)
            .filter(|&n| {
                self.release_sample_notes[usize::from(n)]
                    .iter()
                    .any(|(a, ..)| a.eq_ignore_ascii_case(&artic))
            })
            .collect();
        if held.is_empty() {
            return false;
        }
        self.release_override = Some(t);
        let line = self.cur_line as u8;
        for n in held {
            let records = std::mem::take(&mut self.release_sample_notes[usize::from(n)]);
            self.voices.release_note_envelopes(line, n);
            for (a, dynamic, v) in records {
                self.script_release(line, n, &a, &dynamic, v);
            }
        }
        self.release_override = None;
        true
    }

    /// Release every held/sounding note and reset pedal-deferred state.
    pub fn all_notes_off(&mut self) {
        self.held_notes.clear();
        self.deferred_note_off_velocities.clear();
        self.cc64_held = false;
        self.cc64_value = 0;
        if let Some(orig) = self.no_pedal_articulation.take() {
            self.articulation = orig;
        }
        self.reset_lines();
        self.voices.all_notes_off();
    }

    /// End every mono line: sounding note, press order, pending countdowns.
    /// (CC1/CC2 values persist — controllers outlive notes.)
    pub(crate) fn reset_lines(&mut self) {
        for l in &mut self.lines {
            l.state = LegatoState::Idle;
            l.note = None;
            l.order.clear();
            l.released_note = None;
            l.last_release_frame = 0;
            l.last_activity = 0;
        }
        self.script_leg = Default::default();
        self.live_last_onset = None;
        self.stolen = [false; 128];
        self.trill_due = None;
    }

    pub fn panic(&mut self) {
        self.held_notes.clear();
        self.deferred_note_off_velocities.clear();
        self.cc64_held = false;
        self.cc64_value = 0;
        if let Some(orig) = self.no_pedal_articulation.take() {
            self.articulation = orig;
        }
        self.reset_lines();
        self.voices.panic();
    }

    /// As it was loaded: every voice gone ([`panic`](Self::panic)), and the
    /// round robins and the random draws back at their first, so what it
    /// plays next is what a fresh engine would. The maps are cleared as the
    /// CC59 round-robin reset clears them.
    pub fn restart(&mut self) {
        self.panic();
        self.rr.borrow_mut().reset();
        self.zone_rr_counter = 0;
        self.sustain_rr_counter = 0;
        self.note_rr = [0; 128];
        self.short_key_rr = [0; 128];
        self.seq_rr_counter.clear();
        self.seq_rr_last.clear();
        self.short_rr_hist = [[u8::MAX; 4]; 128];
        self.seq_rr_base = 0;
        self.rr_global_last = 0;
        self.tune_rng = super::TUNE_RNG_SEED;
        self.zone_rr_random_state = super::TUNE_RNG_SEED;
        self.zone_rr_last_slots.clear();
        self.forget_turns();
    }

    /// Zone-mode trigger. Looks up every zone matching `(note, velocity)`
    /// and spawns one `Zoned` voice per **mic group** within the match
    /// set. RR-cycling happens within each mic group so a kick with 7
    /// mics × 8 RR slots fires 7 simultaneous voices that share the
    /// same RR index.
    pub(crate) fn trigger_zoned(&mut self, note: u8, velocity: u8, trigger: ZoneTrigger, record_empty_miss: bool) {
        // Bucket matching zones by mic id so each mic gets its own
        // round-robin within the candidate set.
        let mut pairs = std::mem::take(&mut self.zoned_pairs);
        pairs.clear();
        // A pinned dynamic layer picks the zones; the played velocity still
        // drives the level.
        let pick = self.zone_velocity.unwrap_or(velocity);
        // Timbre Shift: the zones of a shifted key, played at this note.
        let key = (i32::from(note) - self.timbre_shift).clamp(0, 127) as u8;
        self.zoned_candidates(key, pick, trigger, true, &mut pairs);
        self.trigger_zoned_groups(pairs, Some(note), velocity, trigger, record_empty_miss);
    }

    /// The zones `trigger_zoned` fires for `note`, as `(mic rank, zone)` in
    /// zone order, appended to `out`. `indexed`: only the zones covering the
    /// key (`zone_keys` / `release_keys`) — unless the selection ignores the
    /// key (a pinned articulation, a single-key percussion kit), which scans
    /// them all, as `indexed = false` always does.
    pub(crate) fn zoned_candidates(&self, note: u8, velocity: u8, trigger: ZoneTrigger, indexed: bool, out: &mut Vec<(u16, u32)>) {
        let key_free =
            self.trigger_articulation.is_some() || self.pinned_articulation.is_some() || (self.percussion && self.single_attack_key);
        let index = match trigger {
            ZoneTrigger::Attack if indexed && !key_free => self.zone_keys.get(note as usize),
            ZoneTrigger::Release if indexed && !key_free => self.release_keys.get(note as usize),
            _ => None,
        };
        match index {
            Some(cands) => {
                for &i in cands.iter() {
                    let z = &self.patch.spec.zones[i as usize];
                    if self.zone_selected(z, note, velocity, trigger) {
                        out.push((self.zone_mic_rank[i as usize], i));
                    }
                }
            }
            None => {
                for (i, z) in self.patch.spec.zones.iter().enumerate() {
                    if self.zone_selected(z, note, velocity, trigger) {
                        out.push((self.zone_mic_rank[i], i as u32));
                    }
                }
            }
        }
    }

    /// [`zoned_candidates`](Self::zoned_candidates) bucketed by mic name, in
    /// the order `trigger_zoned_groups` fires them (for tests).
    #[cfg(test)]
    pub(crate) fn zoned_selection(
        &self,
        note: u8,
        velocity: u8,
        trigger: ZoneTrigger,
        indexed: bool,
    ) -> std::collections::BTreeMap<String, Vec<usize>> {
        let mut pairs = Vec::new();
        self.zoned_candidates(note, velocity, trigger, indexed, &mut pairs);
        let mut by_mic: std::collections::BTreeMap<String, Vec<usize>> = std::collections::BTreeMap::new();
        for (r, i) in pairs {
            by_mic.entry(self.mic_rank_names[r as usize].clone()).or_default().push(i as usize);
        }
        by_mic
    }

    pub(crate) fn trigger_cc_zones(&mut self, controller: u8, old_value: u8, value: u8) {
        if self.told {
            return;
        }
        let mut pairs = std::mem::take(&mut self.zoned_pairs);
        pairs.clear();
        for (i, z) in self.patch.spec.zones.iter().enumerate() {
            if zone_cc_trigger_crossed(z, controller, old_value, value) {
                pairs.push((self.zone_mic_rank[i], i as u32));
            }
        }
        self.trigger_zoned_groups(pairs, None, value, ZoneTrigger::Cc, false);
    }

    pub(crate) fn trigger_aftertouch_zones(&mut self, note: Option<u8>, old_value: u8, value: u8) {
        let mut pairs = std::mem::take(&mut self.zoned_pairs);
        pairs.clear();
        for (i, z) in self.patch.spec.zones.iter().enumerate() {
            if zone_aftertouch_trigger_crossed(z, note, old_value, value) {
                pairs.push((self.zone_mic_rank[i], i as u32));
            }
        }
        self.trigger_zoned_groups(pairs, note, value, ZoneTrigger::Aftertouch, false);
    }

    pub(crate) fn trigger_event_zones(&mut self, trigger: ZoneTrigger, velocity: u8) {
        if self.told {
            return;
        }
        let mut pairs = std::mem::take(&mut self.zoned_pairs);
        pairs.clear();
        for (i, z) in self.patch.spec.zones.iter().enumerate() {
            if zone_trigger_matches(z, trigger) {
                pairs.push((self.zone_mic_rank[i], i as u32));
            }
        }
        self.trigger_zoned_groups(pairs, None, velocity, trigger, false);
    }

    /// Trigger a zoned sustain/legato note with the full CSS expressive blend:
    /// CC1 crossfades across ALL dynamic layers, CC2 crossfades the non-vibrato
    /// and vibrato sample sets. Spawns one `SustainLayer` voice per dynamic
    /// layer per vib side; `render()` re-levels them live as CC1/CC2 move (see
    /// [`update_sustain_gains`](Self::update_sustain_gains)), so a held note
    /// swells the full dynamic range. `self.articulation` is the non-vibrato
    /// base; the vibrato pair is found and blended in by CC2.
    /// Library master tune (`PerformanceSpec::master_tune_cents`), applied
    /// globally on top of the per-note transpose. 0 for libraries that don't
    /// set it; CSS ships `tune=1.00521` ≈ +9.0 cents in its spec.
    pub(crate) fn master_tune_cents(&self) -> f64 {
        f64::from(self.patch.spec.performance.master_tune_cents)
    }

    pub(crate) fn trigger_zoned_sustain(&mut self, note: u8) {
        if !self.in_transition {
            let sets = self
                .patch
                .spec
                .articulation(&self.articulation)
                .map(|a| a.note_on_cc.clone())
                .unwrap_or_default();
            for [cc, v] in sets {
                if let Some(slot) = self.cc_values.get_mut(usize::from(cc)) {
                    *slot = v.min(127);
                }
            }
        }
        self.body_tune_cents = self.held_random_tune(note);
        self.trigger_zoned_sustain_inner(note);
        self.body_tune_cents = 0.0;
    }

    /// `ArticulationSpec::held_random_tune_cents` for a body of `note`: a
    /// draw (or the next forced one) when another key is down, else 0.
    fn held_random_tune(&mut self, note: u8) -> f32 {
        let n = self
            .patch
            .spec
            .articulation(&self.articulation)
            .map_or(0, |a| i32::from(a.held_random_tune_cents));
        let others = self.held_notes.keys().any(|&k| k != note);
        if n == 0 || !others || self.suppress_random_tune {
            return 0.0;
        }
        if let Some(t) = self.forced_tunes.pop_front() {
            return f32::from(t);
        }
        let mut x = self.tune_rng;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.tune_rng = x;
        ((x % (2 * n as u64 + 1)) as i32 - n) as f32
    }

    fn trigger_zoned_sustain_inner(&mut self, note: u8) {
        let direction = self.play_direction;
        // The ids, copied into the engine's own strings (kept at their
        // capacity) rather than new ones: a note-on allocates nothing. Put
        // back at the end; a nested trigger finds them empty and allocates.
        let [mut nv_artic, mut nv_id, mut vib_side] = std::mem::take(&mut self.id_scratch);
        // Honour the forced-RR pin like every other RR-bearing trigger —
        // document mode pins a stable per-note slot here so playback never
        // consults the mutable counter (position-independent determinism).
        nv_artic.clear();
        nv_artic.push_str(&self.articulation);
        let per_note = self.patch.spec.articulation(&nv_artic).is_some_and(|a| a.rr_per_note);
        let rr = if let (true, None) = (per_note, self.forced_rr) {
            let class = self.rr_note_class(&nv_artic, note);
            let c = &mut self.note_rr[usize::from(class & 127)];
            let rr = usize::from(*c);
            *c = c.wrapping_add(1);
            rr
        } else {
            // the bodies' own toggle (CSB marcato `$d3x3j := 1 - $d3x3j`):
            // a short played alongside (the marcato overlay) must not move it
            let rr = self.forced_rr.map_or(self.sustain_rr_counter, |f| f as usize);
            self.sustain_rr_counter = self.sustain_rr_counter.wrapping_add(1);
            rr
        };

        // CC2 picks the non-vib vs vib balance (equal-power) — in pure playback
        // too: the CC2 vibrato crossfade IS CSS (pure = exact CSS; the old
        // nonvib-only shortcut predated that definition and silenced the vib
        // sampleset — param-test S07 measured the reference 1.84× louder
        // because our vib side was missing).
        let (nv_scale, vb_scale) = Self::equal_power(self.cc2_blend());
        // ORIENT the pair: the default articulation may be the VIBRATO member
        // (CSS default = Vibsus), so resolve which side is which — CC2=0 must
        // play the NON-vibrato sampleset regardless of which id is default.
        let base_is_vib = self
            .patch
            .spec
            .articulation(&nv_artic)
            .is_some_and(super::super::spec::ArticulationSpec::is_vibrato);
        let patch = std::sync::Arc::clone(&self.patch);
        let pair = patch.spec.vibrato_counterpart_id(&nv_artic);
        nv_id.clear();
        vib_side.clear();
        let has_vib = if base_is_vib {
            nv_id.push_str(pair.unwrap_or(&nv_artic));
            vib_side.push_str(&nv_artic);
            true
        } else {
            nv_id.push_str(&nv_artic);
            vib_side.push_str(pair.unwrap_or_default());
            pair.is_some()
        };
        let vib_id = has_vib.then_some(vib_side.as_str());
        // CSS FIRST-NOTE attack SWAP (decoded round 2, §11): zones 2/3 do NOT
        // stack an ornament on the body — the body is MUTED 40 ms while the
        // attack sample plays, then FADES IN over `first_note_fade_ms`
        // (1st Violins 230 ms z2 / 180 ms z3)
        // underneath it. Zone 1 (soft) plays the plain body only. Our previous
        // full-gain stacked ornament doubled the same pitch for ~2.5 s — the
        // audible "phasy overlap". The attack sample is bounded: it rings its
        // attack (~300 ms) then fades over the re-bow retire time (~550 ms).
        // ONLY for libraries that authored a legato engine — i.e. the ones
        // that actually ship the attack ornament this compensates for.
        //
        // The swap mutes the body for 40 ms and fades it in over 180-230 ms
        // BECAUSE a separate attack sample is sounding over that window. A
        // library without those zones gets the mute and the fade and nothing
        // on top: 40 ms of silence, then a slow rise. On a piano that removes
        // the hammer and most of the note's identity — measured on The
        // Grandeur as a first non-zero sample 1940 frames (40 ms) after
        // note-on against 1 frame in the source recording.
        // The loud-first-note body swap is the SUSTAIN path's (KSP `$ocjln=0`):
        // marcato and the other unpaired articulations start their body at
        // full level from sample 0 (null test, CSS marcato at velocity 120).
        let sustain_family = vib_id.is_some_and(|v| v != nv_id);
        let fresh_vz = if !self.legato_sustain && !self.in_transition && sustain_family && self.cs_family() {
            self.patch.spec.legato_cfg().velocity_range(self.last_velocity)
        } else {
            0
        };
        if fresh_vz >= 2 {
            let cfg = self.patch.spec.legato_cfg();
            let mute_ms = cfg.first_note_mute_ms.get(usize::from(fresh_vz - 2)).copied().unwrap_or(40.0);
            let mute = ms_to_frames_f(mute_ms, self.sample_rate);
            let fade_ms = cfg
                .first_note_fade_ms
                .get(usize::from(fresh_vz - 2))
                .copied()
                .unwrap_or(if fresh_vz == 3 { 180.0 } else { 230.0 });
            let fade = ms_to_frames_f(fade_ms, self.sample_rate);
            self.sustain_fade_in = Some((mute, fade, fade, 0));
            // The body is a scripted VARIANT of the recording (KSP
            // `%v2aqt[$2ekvq]`, then `$2ekvq++`).
            let n = cfg.first_note_variants.len();
            if n > 0 && cfg.first_note_variant_random {
                // a forced draw (null-test replay) is the variant itself
                let v = self.forced_variants.pop_front().unwrap_or_else(|| {
                    let lo = cfg.first_note_variants.iter().copied().min().unwrap_or(2);
                    let hi = cfg.first_note_variants.iter().copied().max().unwrap_or(lo);
                    lo + (super::next_zone_random(&mut self.tune_rng) % usize::from(hi - lo + 1)) as u8
                });
                self.spawn_variant = Some(v);
            } else if n > 0 {
                self.spawn_variant = Some(cfg.first_note_variants[self.variant_counter % n]);
                self.variant_counter = (self.variant_counter + 1) % n;
            }
        }
        if nv_scale > 0.0 || self.cc_driven_layers() {
            let saved = self.with_script_start(&nv_id);
            self.spawn_sustain_layers(&nv_id, false, nv_scale, direction, note, rr);
            self.spawn_extra_start = saved;
        }
        // An articulation with no vibrato pair resolves to ITSELF on both
        // sides; spawning the "vibrato side" too played every layer twice
        // (+6 dB — null test, CSS marcato).
        if let Some(vib_id) = vib_id.filter(|v| *v != nv_id) {
            // A layer at gain 0 costs a full voice render every block and can
            // never be heard. CSS still needs it: CC2 can sweep the vibrato
            // side up under a held note, and `update_sustain_gains` can only
            // ramp a voice that exists. A velocity-layered library has no such
            // control — nothing will ever raise this voice — so spawning it is
            // pure waste, and on a piano it is HALF the voices.
            if vb_scale > 0.0 || self.cc_driven_layers() {
                let saved = self.with_script_start(vib_id);
                self.spawn_sustain_layers(vib_id, true, vb_scale, direction, note, rr);
                self.spawn_extra_start = saved;
            }
        }
        self.spawn_variant = None;
        let attack_voice = self.patch.spec.legato_cfg().first_note_attack_voice.unwrap_or(true);
        if fresh_vz >= 2 {
            self.sustain_fade_in = None;
        }
        if fresh_vz >= 2 && attack_voice {
            let (nv_ret, vib_ret) = self.legato_pair_ids(true);
            let expr = self.cc1_expression(self.cc1);
            let hold = ms_to_frames(300, self.sample_rate);
            let out = ms_to_frames(550, self.sample_rate);
            for (id, scale) in [(nv_ret, nv_scale), (vib_ret, vb_scale)] {
                let Some(id) = id else { continue };
                if scale < 0.01 {
                    continue;
                }
                let (lo, hi, blend) = self.layers_for_artic(&id);
                let dynamic = if blend >= 0.5 { hi } else { lo };
                if let Some(idx) = self.find_layer_zone(&id, direction, &dynamic, note, rr)
                    && self.spawn_zone_voice(idx, note, VoiceKind::Legato, scale * expr, None, 0.0)
                {
                    // Bound the attack sample: ring the bow attack, then
                    // fade — it must not double the established body.
                    if let Some(v) = self.voices.last_spawned_mut() {
                        v.hold_then_release(hold, out);
                    }
                }
            }
        }
        // The attack lives in the vibsus groups: where CC2 switches the sides
        // (`vibrato_mode "on_off"`, CSSS / CSW) it sounds on the vib side only
        // (a crossfade library levels it by its CC2 group curves instead).
        let on_off_nonvib = self.patch.spec.dynamics.vibrato_mode.as_deref() == Some("on_off") && self.cc2_blend() < 0.5;
        if fresh_vz >= 2 && !on_off_nonvib {
            self.spawn_first_note_attack(note, fresh_vz);
        }
        self.id_scratch = [nv_artic, nv_id, vib_side];
    }

    /// The loud first note's attack voice (`FirstNoteAttackSpec`): one zone
    /// per dynamic layer of the vibsus side, at a drawn velocity, at that
    /// layer's group-curve level.
    fn spawn_first_note_attack(&mut self, note: u8, zone: u8) {
        let Some(atk) = self.patch.spec.legato_cfg().first_note_attack.clone() else {
            return;
        };
        let Some(&[lo, hi]) = atk.velocities.get(usize::from(zone - 2)) else {
            return;
        };
        // KSP `random(lo,hi)`; a forced draw is an index into the range.
        let vel = match self.forced_attacks.pop_front() {
            Some(i) => lo.saturating_add(i).min(hi),
            None => self.draw_uniform(lo, hi),
        };
        let dynamics = self
            .patch
            .spec
            .articulation(&atk.layer_articulation)
            .map(|a| a.dynamics.clone())
            .unwrap_or_default();
        for dynamic in dynamics {
            let g = self.group_curve_gain(&atk.layer_articulation, &dynamic).unwrap_or(0.0);
            if g <= 0.0 {
                continue;
            }
            let idx = self.patch.spec.zones.iter().position(|z| {
                !z.disabled
                    && z.articulation.eq_ignore_ascii_case(&atk.articulation)
                    && z.dynamic.eq_ignore_ascii_case(&dynamic)
                    && z.rr_index == u32::from(vel)
                    && (z.key_min..=z.key_max).contains(&note)
                    && self.solo_mic.as_ref().is_none_or(|m| z.mic.eq_ignore_ascii_case(m))
            });
            if let Some(idx) = idx {
                self.spawn_zone_voice(idx, note, VoiceKind::Short, g, None, 0.0);
            }
        }
    }

    /// Trigger a one-shot short note (spiccato / staccato / sfz / pizz / …). The
    /// nearest recorded key is pitch-shifted and it plays to completion (no loop).
    ///
    /// KSP-confirmed CSS model (`script_1.ksp` ~10775–11135, verified against the
    /// reference render): the short TYPE is selected upstream by CC1
    /// (`short_note_cc1_map`) / CC58 keyswitch; **VELOCITY** then does BOTH —
    /// it selects the recorded DYNAMIC layer via that type's `%g1qri` thresholds
    /// AND scales volume continuously within the band via `$arhiq`
    /// ([`short_layer_and_velvol`]). CC1 is NOT in the short-dynamic path. When
    /// the flag is off or the artic carries no thresholds this falls back to the
    /// even-split dynamic with the velocity² loudness curve (non-CSS libraries).
    pub(crate) fn trigger_zoned_short(&mut self, note: u8, velocity: u8) {
        let artic = name(&self.articulation);
        // A note of this articulation fades every sounding release sample
        // (MOJO 2 sustains: `fade_out(by_marks($MARK_3), 75 ms)`).
        let fade_rel = self.patch.spec.articulation(&artic).map_or(0.0, |a| a.fade_releases_ms);
        if fade_rel > 0.0 {
            self.voices.fade_out_releases(ms_to_frames_f(fade_rel, self.sample_rate));
        }
        let per_key = self.forced_rr.is_none()
            && self
                .patch
                .spec
                .articulation(&artic)
                .is_some_and(|a| a.rr_per_note && a.rr_sequence.is_empty());
        let rr = if per_key {
            // KSP `%nkhtz[%dtnvu[note]]`: the RR alternates per note-class
            // (`rr_note_class`), not through the patch-wide counter.
            let class = self.rr_note_class(&artic, note);
            let c = &mut self.short_key_rr[usize::from(class & 127)];
            let rr = usize::from(*c);
            *c = c.wrapping_add(1);
            rr
        } else {
            let rr = self.forced_rr.map_or(self.zone_rr_counter, |f| f as usize);
            self.zone_rr_counter = self.zone_rr_counter.wrapping_add(1);
            rr
        };
        // A phrase hit names its recording by RR index (`phrase.rs`).
        let seq_rr = self
            .phrase_rr
            .take()
            .or_else(|| self.short_sequence_rr(&artic, note, velocity))
            .or_else(|| self.short_random_rr(&artic, note, velocity));
        let tune_cents = self.short_random_tune(&artic, note);

        // VELOCITY → dynamic layer (`%g1qri` band) + intra-band volume (`$arhiq`).
        let (dynamic, velvol_db) = self.short_layer_and_velvol(&artic, velocity);
        // A tempo-synced length picks its take (the dynamic) and stretch.
        let (dynamic, stretch) = match self.timed_take(&artic) {
            Some((take, speed)) => (take, speed),
            None => (dynamic, self.spawn_stretch),
        };
        let saved_stretch = std::mem::replace(&mut self.spawn_stretch, stretch);
        let (n_dyn, decoded_law, table_db) = self.patch.spec.articulation(&artic).map_or((0, false, None), |a| {
            (
                a.dynamics.len(),
                !a.vel_layer_db.is_empty(),
                a.vel_gain_db.get(usize::from(velocity.min(127))).copied(),
            )
        });
        // A velocity table is the whole level law (MOJO 2: the group volume
        // the script sets by velocity). Otherwise: with ≥2 recorded dynamics
        // the loudness IS the sampled layer plus the `$arhiq` intra-band
        // trim, and so it is for a single layer that carries the decoded trim
        // (CSB Rips: `(127 − vel) · %tccxl / 126` dB, nothing else); only
        // other single-layer artics use velocity².
        let gain = match table_db {
            Some(db) => db_to_gain(css_short_makeup_db(&artic) + db),
            None if n_dyn > 1 || decoded_law => db_to_gain(css_short_makeup_db(&artic) + velvol_db),
            None => velocity_gain(velocity) * db_to_gain(css_short_makeup_db(&artic) + velvol_db),
        };
        // More than one player: the ensemble plays it (`players.rs`).
        if self.players_active() {
            let plan = super::players::ShortPlan {
                artic,
                dynamic,
                gain,
                stretch,
                tune_cents,
                rr: seq_rr,
                counter_rr: rr,
                velocity,
                line: self.cur_line as u8,
                parent: note,
            };
            self.players_note_on(note, plan);
            self.spawn_stretch = saved_stretch;
            return;
        }
        let idx = match seq_rr {
            Some(r) => self
                .find_layer_zone_rr_index(&artic, &dynamic, note, r)
                .or_else(|| self.find_layer_zone(&artic, "", &dynamic, note, r)),
            None => self.find_layer_zone(&artic, "", &dynamic, note, rr),
        };
        if let Some(idx) = idx {
            // Kontakt plays every zone its group maps at this key and
            // velocity: the borrowed zones layer (CSS 1st Violins' top
            // Spiccato notes carry a quiet Staccatissimo) or stand in.
            let z = &self.patch.spec.zones[idx];
            let (dynamic_of, rr_of, mic_of) = (name(&z.dynamic), z.rr_index, name(&z.mic));
            let layers: arrayvec::ArrayVec<usize, MAX_LAYERED_ZONES> = self
                .patch
                .spec
                .zones
                .iter()
                .enumerate()
                .filter(|(i, o)| {
                    *i != idx
                        && !o.disabled
                        && o.rr_index == rr_of
                        && (o.key_min..=o.key_max).contains(&note)
                        && o.articulation.eq_ignore_ascii_case(&artic)
                        && o.dynamic.eq_ignore_ascii_case(&dynamic_of)
                        && o.mic.eq_ignore_ascii_case(&mic_of)
                })
                .map(|(i, _)| i)
                .take(MAX_LAYERED_ZONES)
                .collect();
            // The script's `play_note` offset (`script_start_ms`), as on the
            // sustain path; 0 for every short that sets none.
            let saved = self.with_script_start(&artic);
            for i in std::iter::once(idx).chain(layers) {
                self.spawn_zone_voice(i, note, VoiceKind::Short, gain, None, f64::from(tune_cents) / 100.0);
            }
            self.spawn_extra_start = saved;
            // a script release sample at this key's note-off plays the
            // layer this note-on played
            let wants_release = self
                .patch
                .spec
                .articulation(&artic)
                .is_some_and(|a| a.release_sample.is_some() || a.release_types.is_some());
            if wants_release {
                self.release_body_strike[usize::from(note & 127)] = Some(self.voices.current_strike());
                // a full key's record is not kept: it has 16 already
                let _ = self.release_sample_notes[usize::from(note & 127)].try_push((name(&artic), name(&dynamic_of), velocity));
            }
            self.keynoise(&artic, note, velocity, 0);
        }
        self.spawn_stretch = saved_stretch;
    }

    /// A marcato phrase's first-note overlay (see `OverlaySpec`). After a
    /// hard transition (`$kbqnb`) Kontakt draws a marcato-mod zone at
    /// velocity 5/6 instead — those zones are not modelled, so none plays.
    /// The note-class a per-note round robin counts on: the zone root this
    /// key plays from, or the key itself (`PerformanceSpec::rr_per_key`).
    fn rr_note_class(&self, artic: &str, note: u8) -> u8 {
        if self.patch.spec.performance.rr_per_key {
            return note;
        }
        self.patch
            .spec
            .zones
            .iter()
            .find(|z| z.articulation.eq_ignore_ascii_case(artic) && (z.key_min..=z.key_max).contains(&note))
            .map_or(note, |z| z.root_key)
    }

    fn spawn_marcato_overlay(&mut self, note: u8, velocity: u8) {
        // `$kbqnb` is the last transition's: a loud first note after a pause
        // still plays the Spiccato overlay (null test: every section's
        // marcato+overlay v120 first note) — where the library skips it
        // after a hard transition (`OverlaySpec::skip_after_hard_transition`).
        let skip_hard = self
            .patch
            .spec
            .articulation(&self.articulation)
            .and_then(|a| a.overlay.as_ref())
            .is_none_or(|o| o.skip_after_hard_transition);
        if skip_hard && self.marcato_kbqnb {
            return;
        }
        self.spawn_marcato_overlay_unconditional(note, velocity);
    }

    /// The marcato overlay voice, whenever the overlay is switched on.
    pub(crate) fn spawn_marcato_overlay_unconditional(&mut self, note: u8, velocity: u8) {
        if !self.marcato_overlay {
            return;
        }
        let Some(ov) = self.patch.spec.articulation(&self.articulation).and_then(|a| a.overlay.clone()) else {
            return;
        };
        let scale = ov.cc1_scale.get(usize::from(self.cc1)).copied().unwrap_or(100);
        let v = ((u32::from(velocity) * u32::from(scale)) / 100).max(1) as u8;
        let keep = std::mem::replace(&mut self.articulation, name(&ov.articulation));
        self.suppress_random_tune = true;
        self.trigger_zoned_short(note, v);
        self.suppress_random_tune = false;
        self.articulation = keep;
    }

    /// A random short RR that is none of the last
    /// `ArticulationSpec::rr_random_avoid_last` RRs this key played (0-based),
    /// or `None` when the articulation does not draw at random.
    fn short_random_rr(&mut self, artic_id: &str, note: u8, velocity: u8) -> Option<usize> {
        let a = self.patch.spec.articulation(artic_id)?;
        let avoid = usize::from(a.rr_random_avoid_last).min(3);
        let n = a.rr;
        if avoid == 0 || n == 0 {
            return None;
        }
        // A written note's turn is counted among the zones there are.
        if self.turn.is_some() {
            return None;
        }
        let key = usize::from(note & 127);
        let recent = self.short_rr_hist[key];
        let pick = if let Some(f) = self.forced_rrs.pop_front() {
            usize::from(f) % n
        } else if self.patch.spec.performance.rr_random_global && n > 1 {
            // one global last pick; `while (new = last) new := random(0, n−1)`
            let last = usize::from(self.rr_global_last);
            let mut r = last;
            while r == last {
                r = self.script_draw(0, n as i32 - 1) as usize;
            }
            r
        } else if n <= avoid {
            // Nothing is free: Kontakt would spin forever; take the oldest.
            usize::from(recent[avoid - 1]).min(n - 1)
        } else {
            loop {
                let r = next_zone_random(&mut self.tune_rng) % n;
                if !recent[..avoid].contains(&(r as u8)) {
                    break r;
                }
            }
        };
        let h = &mut self.short_rr_hist[key];
        h.copy_within(0..3, 1);
        h[0] = pick as u8;
        self.rr_global_last = pick as u8;
        Some(pick)
    }

    /// Kontakt's short RR pick (`ArticulationSpec::rr_sequence`, KSP
    /// `SpiccRR1`…): the band's counter walks the sequence; a pick equal to
    /// the last RR this note-class played in the band advances once more.
    /// 0-based RR index, or `None` when the articulation has no sequence.
    fn short_sequence_rr(&mut self, artic_id: &str, note: u8, velocity: u8) -> Option<usize> {
        let a = self.patch.spec.articulation(artic_id)?;
        if a.rr_sequence.is_empty() {
            return None;
        }
        let in_turn = self.short_turn(artic_id, velocity, a.rr_sequence.len());
        if let Some(pick) = in_turn.and_then(|at| a.rr_sequence.get(at)) {
            return Some(usize::from((*pick).max(1) - 1));
        }
        let seq = a.rr_sequence.clone();
        let band = Self::short_band(a, velocity).map_or(0, |b| b.0);
        // Note-class = the zone root this key plays from.
        let class = self
            .patch
            .spec
            .zones
            .iter()
            .find(|z| z.articulation.eq_ignore_ascii_case(artic_id) && (z.key_min..=z.key_max).contains(&note))
            .map_or(note, |z| z.root_key);
        let base = self.seq_rr_base;
        let c = self.seq_rr_counter.entry((artic_id.to_string(), band)).or_insert(base);
        let mut pick = seq[*c % seq.len()];
        *c = (*c + 1) % seq.len();
        let last = self.seq_rr_last.get(&(artic_id.to_string(), band, class)).copied();
        if last == Some(pick) {
            pick = seq[*c % seq.len()];
            *c = (*c + 1) % seq.len();
        }
        self.seq_rr_last.insert((artic_id.to_string(), band, class), pick);
        Some(usize::from(pick.max(1) - 1))
    }

    /// Kontakt's short detune (`ArticulationSpec::random_tune_cents`): a
    /// uniform integer draw unless the key struck within the gate.
    fn short_random_tune(&mut self, artic_id: &str, note: u8) -> i32 {
        let Some(a) = self.patch.spec.articulation(artic_id) else {
            return 0;
        };
        let (n, gate_ms) = (i32::from(a.random_tune_cents), a.random_tune_gate_ms);
        let now = self.frames_rendered;
        let slot = &mut self.short_key_frame[usize::from(note & 127)];
        let recent = slot.is_some_and(|f| frames_to_ms(now.saturating_sub(f), self.sample_rate) < gate_ms);
        *slot = Some(now);
        if n == 0 || recent || self.suppress_random_tune {
            return 0;
        }
        if let Some(t) = self.forced_tunes.pop_front() {
            return i32::from(t);
        }
        // xorshift64
        let mut x = self.tune_rng;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.tune_rng = x;
        (x % (2 * n as u64 + 1)) as i32 - n
    }

    /// The pitch envelope of a strike of `note` under `r`: `(cents,
    /// decay_ms)`, drawn once per strike (every layer spawned at this frame
    /// shares it), the last draw kept when the key struck within the gate.
    fn random_pitch_env(&mut self, r: &crate::spec::RandomPitchEnvSpec, note: u8) -> (f32, f32) {
        let now = self.frames_rendered;
        if let Some(((n, f), d)) = self.pitch_env_draw
            && n == note
            && f == now
        {
            return d;
        }
        let slot = &mut self.pitch_env_key_frame[usize::from(note & 127)];
        let recent = slot.is_some_and(|f| frames_to_ms(now.saturating_sub(f), self.sample_rate) < r.gate_ms);
        *slot = Some(now);
        let d = if recent {
            self.pitch_env_draw.map_or((0.0, r.decay_ms[0]), |(_, d)| d)
        } else if let Some(d) = self.forced_pitch_envs.pop_front() {
            d
        } else {
            let mut next = || {
                let mut x = self.tune_rng;
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                self.tune_rng = x;
                (x >> 11) as f64 / (1u64 << 53) as f64
            };
            let u = next().mul_add(2.0, -1.0) as f32;
            let cents = u.signum() * u.abs().powf(r.taper) * r.max_cents;
            let decay = r.decay_ms[0] + (r.decay_ms[1] - r.decay_ms[0]) * next() as f32;
            (cents, decay)
        };
        self.pitch_env_draw = Some(((note, now), d));
        d
    }

    /// The zone of `artic`/`dynamic` covering `note` with round-robin
    /// `rr_index` (passing the solo-mic filter).
    pub(crate) fn find_layer_zone_rr_index(&self, artic: &str, dynamic: &str, note: u8, rr_index: usize) -> Option<usize> {
        let cands = self.zone_keys.get(note as usize)?;
        cands.iter().map(|&i| i as usize).find(|&i| {
            let z = &self.patch.spec.zones[i];
            z.rr_index as usize == rr_index && self.zone_passes(z, artic, "", dynamic)
        })
    }

    /// VELOCITY → dynamic band + `$arhiq` volume for a SHORT note, per the
    /// KSP `%g1qri` model. Returns `(band_index, n_bands, band_top_velocity,
    /// band_span)` or `None` when the articulation carries no usable thresholds.
    ///
    /// The interior boundaries are the `vel_thresholds` (the `%g1qri` values after
    /// the implicit floor of 1) with a **trailing terminal `127` removed** — a
    /// `127` threshold is the open-top edge of the highest band, not a new band.
    /// So `n_bands = interior_boundaries + 1`:
    /// - Spiccato `(25 55 108)` → 4 bands `[1,24][25,54][55,107][108,127]`.
    /// - Staccato `(51 83 127)` → 3 bands `[1,50][51,82][83,127]` (the `127` is
    ///   the top edge, not a degenerate `[127,127]` band).
    ///
    /// The last band's top is 127 with span `128 − lo` (KSP open top edge).
    ///
    /// Band → recorded-dynamic mapping is done by the caller: 1:1 when the counts
    /// match, else TOP-aligned (the extra softest recorded dynamics sit below the
    /// short's `%g1qri` floor — verified against the reference render, where the
    /// CC1=90-collapsed Staccato's vel 40/80/120 land on mp/f/fff, not pp/mp/f).
    pub(crate) fn short_band(artic: &crate::spec::ArticulationSpec, velocity: u8) -> Option<(usize, usize, i32, i32)> {
        // One band and no recorded dynamics is a band too when the library
        // gives its dB (CSB Rips: `%tccxl[0]` over velocity 1-127).
        let single = !artic.vel_layer_db.is_empty();
        if artic.dynamics.is_empty() && !single {
            return None;
        }
        // Interior boundaries = thresholds, minus a trailing terminal 127.
        let mut bounds: Vec<i32> = artic.vel_thresholds.iter().map(|&t| t as i32).collect();
        if bounds.last() == Some(&127) {
            bounds.pop();
        }
        if bounds.is_empty() && !single {
            return None;
        }
        let n_bands = bounds.len() + 1;
        let v = velocity as i32;
        let band = bounds.iter().position(|&t| v < t).unwrap_or(n_bands - 1);
        let lo = if band == 0 { 1 } else { bounds[band - 1] };
        let (num_top, span) = if band == n_bands - 1 {
            (127, 128 - lo)
        } else {
            let t = bounds[band];
            (t, t - lo)
        };
        Some((band, n_bands, num_top, span))
    }

    /// Velocity → VOLUME (dB) for a SHORT note: the decoded CSS `$arhiq` intra-band
    /// law applied ON TOP of the `%g1qri` layer selection. Ramps 0 dB at the
    /// band's top velocity down to ~`%bcez1` dB at its bottom, making velocity a
    /// continuous loudness ramp within each recorded layer. Returns 0 when the
    /// flag is off or the artic carries no thresholds. KSP law:
    /// `dB = (band_top − vel)·%bcez1 / (span − 1)`.
    pub(crate) fn short_velocity_volume_db(&self, artic_id: &str, velocity: u8) -> f32 {
        // `$arhiq` is gated separately from the layer selection: the decoded
        // `%bcez1` (`vel_layer_db`) currently over-attenuates vs the reference,
        // so it is staged but not applied for CSS. See `apply_short_velvol`.
        if !self.patch.spec.dynamics.apply_short_velvol {
            return 0.0;
        }
        let Some(artic) = self.patch.spec.articulation(artic_id) else {
            return 0.0;
        };
        let Some((band, _n_bands, num_top, span)) = Self::short_band(artic, velocity) else {
            return 0.0;
        };
        let delta = artic.vel_layer_db.get(band).copied().unwrap_or(0.0);
        if span > 1 {
            (num_top - velocity as i32) as f32 * delta / (span as f32 - 1.0)
        } else {
            0.0
        }
    }

    /// Spawn EVERY dynamic layer of `artic` (one `SustainLayer` voice each),
    /// gained by the current CC1 crossfade. Holding all layers — even the silent
    /// ones — is what lets a held note swell the full dynamic range as CC1 moves
    /// (`update_sustain_gains` re-levels them live), the way CSS does.
    /// Whether this library is a Cinematic-Studio-family instrument — i.e. it
    /// authored a `legato_engine`.
    ///
    /// That declaration is what marks the libraries the engine's bowed-string
    /// behaviours were decoded FROM, and they travel together: a sparse pitch
    /// grid (so transposition must preserve duration), sustains with no loop
    /// points and a slow bow swell (so bodies loop the steady plateau), an
    /// attack ornament over the first 40 ms, and CC-driven dynamic layers.
    /// Applied to a struck, chromatically-sampled instrument every one of them
    /// is wrong, and each was individually making the piano unplayable.
    ///
    /// Keyed off the declaration rather than a per-behaviour flag because the
    /// flags have to be set on every CS spec and it is too easy to miss one —
    /// which is exactly what happened: `cinematic-brass`,
    /// `cinematic-woodwinds` and `pacific-ensemble-strings` all author a
    /// legato engine and would have silently lost the plateau start.
    pub(crate) fn cs_family(&self) -> bool {
        self.patch.spec.legato_engine.is_some()
    }

    /// Whether a CC can raise a layer that is currently silent.
    ///
    /// True for libraries that authored a legato engine (the Cinematic Studio
    /// family), where CC1 crossfades dynamics and CC2 the vibrato pair, so a
    /// gain-0 voice is a voice waiting to be swept in. False elsewhere: a
    /// velocity-layered instrument picks its layer when the key is struck and
    /// nothing afterwards changes it.
    pub(crate) fn cc_driven_layers(&self) -> bool {
        self.cs_family()
    }

    pub(crate) fn spawn_sustain_layers(&mut self, artic: &str, vib: bool, side_scale: f32, direction: &str, note: u8, rr: usize) {
        // Layer LABELS come from the articulation's OWN recorded dynamics — they
        // must match the zone `dynamic` tags. The generic `cc1_layers_N` labels
        // only line up with the main Nonvib/Vibsus sustains (`[ppp,p,mf,ff]`),
        // so using them silences every other multi-dynamic sustain
        // (Tremolo `[pp,mp,f,fff]`, Clegno `[pp,mp,f]`, Harm `[pp,mp]`, …). The
        // `cc1_layers_N` table only supplies the CC1 crossfade RANGES, indexed
        // by layer count; a count with no table falls back to an even split.
        let dyn_labels: Vec<String> = self.patch.spec.articulation(artic).map(|a| a.dynamics.clone()).unwrap_or_default();

        // CC1 two-sampleset dynamics (CSS `%grhcg`/`%u1bjb` crossfade) apply in
        // pure playback too — pure = exact CSS, and this IS CSS (the thing pure
        // drops is OUR added dynamic-lane naturalism, not the recorded-dynamics
        // crossfade). Both paths spawn every declared dynamic layer and blend
        // the active pair equal-power by CC1; `update_sustain_gains` re-levels
        // them live as CC1 sweeps.
        // Kontakt group curves, when decoded: every layer at its own table
        // value — the CC2 side is one of the curves (CSS), so `side_scale`
        // (the legacy equal-power split) applies only to an articulation
        // whose curves have no CC2 table (CSW).
        if self.patch.spec.articulation(artic).is_some_and(|a| !a.group_curves.is_empty()) {
            // no CC2 table: the vibrato side is the engine's blend
            let side = if self.curves_carry_vibrato(artic) { 1.0 } else { side_scale };
            for (i, label) in dyn_labels.iter().enumerate() {
                let gain = side * self.group_curve_gain(artic, label).unwrap_or(0.0);
                if let Some(idx) = self.find_layer_zone(artic, direction, label, note, rr) {
                    self.spawn_zone_voice(
                        idx,
                        note,
                        VoiceKind::SustainLayer,
                        gain,
                        Some(DynLayer { vib, index: i as u8 }),
                        0.0,
                    );
                }
            }
            return;
        }
        let expr = self.cc1_expression(self.cc1);
        if dyn_labels.len() <= 1 {
            // Single (or no) declared dynamic — one zone, loudness from CC1.
            let label = dyn_labels.first().map_or("", String::as_str);
            let gain = side_scale * expr;
            if let Some(idx) = self.find_layer_zone(artic, direction, label, note, rr) {
                self.spawn_zone_voice(idx, note, VoiceKind::SustainLayer, gain, Some(DynLayer { vib, index: 0 }), 0.0);
            }
            return;
        }
        let ranges = self.cc1_layers_for(artic);
        let (lo_idx, hi_idx, blend) = if ranges.len() == dyn_labels.len() {
            Self::cc1_blend_idx(ranges, self.cc1)
        } else {
            // No CC1 range table for this layer count — even split across N.
            let n = dyn_labels.len();
            let pos = (self.cc1 as f32 / 127.0) * (n as f32 - 1.0);
            let lo = pos.floor() as usize;
            (lo, (lo + 1).min(n - 1), pos - lo as f32)
        };
        let (lo_g, hi_g) = Self::equal_power(blend);
        for (i, label) in dyn_labels.iter().enumerate() {
            let gain = side_scale * expr * layer_gain(i, lo_idx, hi_idx, lo_g, hi_g);
            if let Some(idx) = self.find_layer_zone(artic, direction, label, note, rr) {
                self.spawn_zone_voice(
                    idx,
                    note,
                    VoiceKind::SustainLayer,
                    gain,
                    Some(DynLayer { vib, index: i as u8 }),
                    0.0,
                );
            }
        }
    }

    /// **LIVE / reactive entry** (the live keyboard path — see the two-paths
    /// doc block on [`PlayMode`](crate::engine::PlayMode)). Start a monophonic
    /// legato transition `from` → `to` at `velocity`. The note is delayed by
    /// the velocity-mapped legato latency (CSS's three transition speeds);
    /// when it elapses, `render()` calls `fire_legato`, which fades the old
    /// note and plays the directional transition zone. A zero delay
    /// (portamento) fires immediately. The DOCUMENT path never calls this —
    /// it prefires via `legato_prefire_line_lead` → `fire_legato_with_lead`.
    pub(crate) fn start_legato_transition(&mut self, from: u8, to: u8, velocity: u8) {
        // Every entry here is the REACTIVE path (live note-on countdown or
        // note-off fallback) — document playback must never reach it (it
        // schedules `legato_prefire_line` instead), which tests assert via
        // this counter.
        self.reactive_legato_fires = self.reactive_legato_fires.saturating_add(1);
        // Inter-onset interval (IOI) = time since the previous note-on on this
        // line — the KSP's `$ftvnh`, which drives the Overlap-Delay (spec §2.1).
        let now = self.frames_rendered;
        let ioi_frames = now.saturating_sub(self.line().last_onset_frame);
        self.line_mut().last_onset_frame = now;
        let ioi_ms = frames_to_ms(ioi_frames, self.sample_rate);
        // A marcato transition has no overlap delay: it fires on the note-on.
        if from != to {
            if let Some(mt) = self.marcato_transition() {
                self.fire_marcato_transition(from, to, velocity, ioi_ms, &mt);
                return;
            }
            if let Some(st) = self.simple_transition() {
                self.fire_simple_transition(from, to, velocity, &st);
                return;
            }
        }
        let (delay_ms, portamento) = self.legato_timing(velocity, ioi_frames);
        // The live version waits for nothing: the transition starts at the
        // key and its live length says when the new pitch speaks.
        let live = self.live_policy(&self.articulation).is_some();
        let frames = if live { 0 } else { ms_to_frames(delay_ms, self.sample_rate) };
        if frames == 0 {
            self.play_direction = if to >= from { "up" } else { "down" };
            self.fire_legato(from, to, velocity, portamento, ioi_ms);
        } else {
            self.line_mut().state = LegatoState::Pending {
                frames_remaining: frames,
                from_note: from,
                to_note: to,
                to_note_velocity: velocity,
                portamento,
                ioi_ms,
            };
        }
    }

    /// Stem class of an articulation id: Short/OneShot kinds are Shorts,
    /// everything long (Sustain/Legato/Looped/Trill/Release/Special) is
    /// Longs. Percussion engines class every unmatched tag as Shorts (a drum
    /// hit is a short by nature).
    pub(crate) fn artic_class_for(&self, artic_id: &str) -> ArticClass {
        match self.patch.spec.articulation(artic_id).map(|a| &a.kind) {
            Some(ArticulationKind::Short | ArticulationKind::OneShot) => ArticClass::Shorts,
            Some(_) => ArticClass::Longs,
            None => {
                if self.percussion {
                    ArticClass::Shorts
                } else {
                    ArticClass::Longs
                }
            }
        }
    }

    /// The legato transition delay (ms) + portamento flag for a target
    /// velocity: portamento below the threshold, else the expressive or
    /// low-latency velocity→delay curve from the spec — chosen by the
    /// [`PlayMode`] policy: Lookahead → expressive (full authenticity),
    /// `StrictLive` → `low_latency`, NO exceptions (a CC58 "expressive" request
    /// only takes effect once the mode is Lookahead).
    pub(crate) fn legato_timing(&self, velocity: u8, ioi_frames: u64) -> (u32, bool) {
        // Pacific: transitions fire IMMEDIATELY — no velocity-zone delays, no
        // Overlap-Delay curves, no portamento model.
        if self.patch.spec.legato_cfg().style == crate::spec::LegatoStyle::Pacific {
            return (0, false);
        }
        let port_thresh = self
            .patch
            .spec
            .legato_engine
            .as_ref()
            .and_then(|le| le.portamento.as_ref())
            .map_or(0, |p| p.trigger_vel_max);
        // CSS portamento (spec §2.4): CC5 > 10 AND attack velocity ≤ threshold
        // (real `$fkyb2 = 10`; falls back to the spec-configured value).
        let cc5 = self.cc_values[5];
        let portamento = port_thresh > 0 && velocity <= port_thresh && cc5 > 10;
        // Overlap-Delay (spec §2.1) — driven by IOI, attack velocity range, and
        // legato mode, using the real persistent anchors (near-zero except
        // soft+fast).
        let delay_ms = if portamento {
            0
        } else {
            self.patch
                .spec
                .legato_cfg()
                .overlap_delay_ms(frames_to_ms(ioi_frames, self.sample_rate), velocity, self.legato_expressive)
        };
        (delay_ms, portamento)
    }

    /// Spawn the legato TRANSITION sample(s) for the move `from → to` (the
    /// one-shot `Leg`/`NVLeg`/`Port` recordings carrying the bow change; the
    /// long-form sample also holds the arrived note by looping its tail).
    ///
    /// CSS transition naming (verified empirically — see the generator in
    /// sample-collector's `sc-import css-legato-fix`): the sample's
    /// `root_key` is the LOWER pitch of the pair, `direction` says which end
    /// is the source (`up` = root→root+interval, `down` = the reverse), and
    /// `interval` is the semitone distance (1..=12, whole-tone root grid).
    /// So the zone for `from → to` is: direction `sign(to-from)`, named note
    /// `min(from,to)`, interval `|to-from|` clamped to an octave. The chosen
    /// zone is pitch-shifted so the DESTINATION lands exactly on `to` —
    /// guaranteed by construction even when the interval or root had to be
    /// approximated (only the lead-in's source end is then off, and the real
    /// source voice is still sounding over it).
    ///
    /// Same-pitch re-bows (`from == to`) use the `Legzero` re-trigger
    /// samples (destination note only, no lead-in, 3 RRs).
    ///
    /// Vibrato: like the sustains, the Leg/NVLeg transition sets are a CC2
    /// crossfade pair — both sides spawn at equal-power gains.
    ///
    /// `sched_lead` is the document scheduler's prefire lead in frames (the
    /// transition fires that early so the pitch change lands on the
    /// destination tick). When the chosen zone's measured lead-in is LONGER
    /// than the scheduled lead, the surplus is skipped off the front of the
    /// sample so the arrival still lands on the tick.
    pub(crate) fn spawn_legato_transition(
        &mut self,
        from: u8,
        to: u8,
        velocity: u8,
        portamento: bool,
        sched_lead: Option<u64>,
        ioi_ms: f32,
    ) {
        if portamento {
            // Portamento glides: single `Port` articulation (one `f` dynamic,
            // no vibrato pair), volume from CC5 "Portamento Volume".
            let id = self.find_port_artic_id().or_else(|| self.find_legato_artic_id(false));
            if let Some(id) = id {
                self.spawn_transition_voice(&id, from, to, velocity, self.cc5_porta_volume, sched_lead, ioi_ms);
            }
            return;
        }
        let (nv_id, vib_id) = self.legato_pair_ids(from == to);
        // CC2 vibrato blend applies to the transition pair in pure playback too
        // (pure = exact CSS; the nonvib-only shortcut is gone).
        let (nv_scale, vb_scale) = Self::equal_power(self.cc2_blend());
        // The transition must track the CURRENT dynamic, exactly as the sustain
        // layers do (`spawn_sustain_layers`). Without this the transition plays
        // at the recorded sample's full level — so a soft (low-CC1) passage's
        // legato hand-offs jump up to the loud recorded dynamic ("ff" bump) and
        // clash with the quiet sustain around them. `cc1_expression` is the same
        // continuous CC1→loudness curve the held note is gained by.
        //
        // The transition (`%ftriy`) is the attack ornament, NOT the held body,
        // so it takes NO makeup here: recorded level × CC1.
        //
        // It also carries NO `$1z3x0` trim, and that is a measured decision
        // rather than an oversight. The decode (§11.1) puts a trim on exactly
        // this voice — −3 dB inside 250 ms for standard legato, −9 dB for a
        // fast step under the expressive ramp — and both were tried against
        // the reference: expressive cost 0.6 dB of overall envelope match and
        // crushed the fast runs (S12 level ratio 1.21 -> 2.87), standard cost
        // 0.2 dB. Neither improved the contour. Something else in our level
        // model already accounts for it, so applying the decoded number on
        // top would be tuning to the decode instead of to Kontakt.
        // `cc1_expression` applies in pure playback too — it is the CSS
        // bottom-rolloff (calibrated on the reference; the pure expr=1.0 gate
        // was starving the S05 recalibration on legato lines).
        let expr = self.cc1_expression(self.cc1);
        let mut spawned = false;
        for (id, scale) in [(nv_id, nv_scale), (vib_id, vb_scale)] {
            let Some(id) = id else { continue };
            // A fully-crossfaded-out side is skipped — unless it is the only
            // side present (mono-set libraries keep sounding regardless of CC2).
            if scale <= 0.001 && spawned {
                continue;
            }
            self.spawn_transition_voice(&id, from, to, velocity, scale.max(0.001) * expr, sched_lead, ioi_ms);
            spawned = true;
        }
    }

    /// The non-vibrato / vibrato legato articulation pair for the CC2
    /// crossfade — (`NVLeg`, `Leg`), or the `*zero` re-trigger pair when
    /// `retrigger`. Either side may be absent.
    pub(crate) fn legato_pair_ids(&self, retrigger: bool) -> (Option<Name>, Option<Name>) {
        let want_sord = self.patch.spec.articulation(&self.articulation).map_or_else(
            || self.articulation.starts_with("Sord"),
            super::super::spec::ArticulationSpec::is_sordino,
        );
        let want_role = if retrigger {
            crate::spec::LegatoRole::Retrigger
        } else {
            crate::spec::LegatoRole::Transition
        };
        // The live version may name its own transition set.
        if !retrigger
            && let Some(id) = self.live_policy(&self.articulation).and_then(|p| p.transition_articulation)
            && let Some(a) = self.patch.spec.articulation(id)
        {
            return if a.is_vibrato() {
                (None, Some(name(&a.id)))
            } else {
                (Some(name(&a.id)), None)
            };
        }
        let mut nv = None;
        let mut vib = None;
        for a in &self.patch.spec.articulations {
            if a.kind != ArticulationKind::Legato {
                continue;
            }
            if a.is_sordino() != want_sord {
                continue;
            }
            if a.resolve_legato_role() != want_role {
                continue;
            }
            let slot = if a.is_vibrato() { &mut vib } else { &mut nv };
            if slot.is_none() {
                *slot = Some(name(&a.id));
            }
        }
        (nv, vib)
    }

    /// Spawn one transition voice from articulation `leg_id` for `from → to`
    /// (see [`spawn_legato_transition`](Self::spawn_legato_transition) for
    /// the selection rules).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn spawn_transition_voice(
        &mut self,
        leg_id: &str,
        from: u8,
        to: u8,
        velocity: u8,
        gain: f32,
        sched_lead: Option<u64>,
        ioi_ms: f32,
    ) {
        // Dynamic layer for the transition from CC1 (single dominant layer).
        let (lo, hi, blend) = self.layers_for_artic(leg_id);
        let dynamic = if blend >= 0.5 { hi } else { lo };
        if from == to {
            // Re-bow: `Legzero` destination-note re-trigger (3 RRs). The
            // re-attack is NOT instantaneous — the zone's measured onset
            // (`arrival_ms`) says when the bow change speaks. Under a
            // document prefire (`sched_lead`) the spawn is arrival-aligned
            // (held back by `lead − onset`) so the re-bow speaks ON the
            // tick; live re-bows keep firing immediately.
            let rr = self.forced_rr.map_or(self.zone_rr_counter, |f| f as usize);
            if let Some(idx) = self.find_layer_zone(leg_id, "", &dynamic, to, rr) {
                let restore = self.spawn_align_lead;
                self.spawn_align_lead = sched_lead.filter(|&l| l > 0);
                self.spawn_zone_voice(idx, to, VoiceKind::Legato, gain, None, 0.0);
                self.spawn_align_lead = restore;
            }
            return;
        }
        let direction = if to > from { "up" } else { "down" };
        let named = from.min(to);
        // CSS samples nothing beyond an octave: clamp and pitch-shift so the
        // destination stays exact (the lead-in's source end lands an octave
        // off, under the still-sounding real source voice).
        let interval = u32::from(from.abs_diff(to)).min(12);
        let Some(idx) = self.find_transition_zone(leg_id, direction, &dynamic, named, interval) else {
            return;
        };
        let z = &self.patch.spec.zones[idx];
        // The sample's destination pitch is root (down) or root+interval
        // (up); the voice plays at `to - root + pitch_offset` semitones, so
        // this offset makes the destination land exactly on `to` no matter
        // which zone was chosen.
        let pitch_offset = if z.direction.eq_ignore_ascii_case("up") {
            -f64::from(z.interval)
        } else {
            0.0
        };
        // The heard-arrival marker is in SAMPLE time (measured `arrival_ms`
        // when present, metadata `lead_in_ms` otherwise). Playback now runs at
        // the TRUE speed (tuning × SR-conversion only — the whole-tone
        // transposition is a time-preserving pitch shift that does NOT change
        // duration), so lead↔sample conversions and the arrival prediction use
        // that rate, not the transposition. This is what puts pitch-shifted
        // (off-grid) transitions back on the musical grid.
        let sr_scale = self
            .cache
            .get_loaded(&self.patch.zone_paths[idx])
            .map_or(1.0, |d| d.sample_rate as f64 / self.sample_rate as f64);
        let rate = 2.0f64.powf((z.tune_cents as f64 + self.master_tune_cents()) / 1200.0) * sr_scale;
        // Diagnostic sweep semantics (see `document::arrival_semantics_env`):
        // the effective arrival is re-interpreted between the LT offset and
        // the measured settle. Unset env = the marker as measured. The
        // schedule applied the same re-interpretation to the prefire lead,
        // so `offset = arrival_eff − lead·rate` stays consistent.
        let arrival_eff_ms = {
            let (frac, bias) = crate::document::arrival_semantics_env();
            if (frac - 1.0).abs() < 1e-6 && bias.abs() < 1e-6 {
                z.transition_arrival_ms()
            } else {
                let off = self
                    .patch
                    .spec
                    .legato_cfg()
                    .lt_offset_ms(ioi_ms.max(400.0), velocity, self.legato_expressive);
                (off + (z.transition_arrival_ms() - off).max(0.0) * frac + bias).max(0.0)
            }
        };
        let lead_sample_frames = ms_to_frames(arrival_eff_ms.max(0.0).round() as u32, self.sample_rate) as u64;
        // Sample-start offset = the CSS `$1fvjk` curve, IOI-driven (177 → 117 ms):
        //
        //  * Document (lookahead) path — `sched_lead` is set: the scheduler
        //    prefired the transition by the audible pre-bow (measured arrival −
        //    $1fvjk; see `document::annotate` / `LibrarySpec::legato_lead_ms`),
        //    so `arrival − sched_lead·rate` resolves to exactly `$1fvjk` while
        //    keeping the arrival ON the destination tick (the audible pre-bow in
        //    wall frames equals `sched_lead`, independent of `rate`).
        //  * Reactive (live) path — `sched_lead` is None: no lookahead, so start
        //    directly at `$1fvjk` (from the armed IOI), clamped to the measured
        //    arrival so we never begin past the destination pitch. Legacy
        //    libraries have no measured lead-in (`lead_sample_frames == 0`) →
        //    offset 0, the pre-`$1fvjk` behaviour.
        // The live version: entered its live length before the arrival,
        // the rest of the lead-in skipped, never held back.
        let live_lead = self
            .live_policy(leg_id)
            .map(|p| (f64::from(ms_to_frames(p.transition_ms, self.sample_rate) as u32) * rate) as u64);
        let start_offset = if let Some(lead) = live_lead {
            lead_sample_frames.saturating_sub(lead) as usize
        } else {
            match sched_lead {
                // NO-SHIFT mode fires at the tick (lead 0); play from the reactive
                // `$1fvjk` offset (the `None` arm) so the arrival lands late, not
                // arrival-aligned. Any lead>0 uses the document skip.
                Some(lead) if lead > 0 && !crate::document::no_prefire() => {
                    let lead_in_sample = (lead as f64 * rate) as u64;
                    let raw = lead_sample_frames.saturating_sub(lead_in_sample);
                    // Enforce the CSS `$1fvjk` MINIMUM skip (≈60 ms) so we never play
                    // the transition sample's sharp bow-attack HEAD. When `raw` would
                    // start before that (slow/medium legato, where the measured
                    // arrival < lead), skipping deeper shortens the audible pre-bow —
                    // and the `start_hold` formula below auto-grows the SILENT gap to
                    // keep the arrival on the tick. That silent-gap + head-skip IS
                    // the CSS Overlap-Delay + `$1fvjk` structure, and it masks the
                    // audible NVLeg onset. Never skip past the arrival marker itself.
                    let cfg = self.patch.spec.legato_cfg();
                    let kbqnb_hard = cfg.velocity_range(velocity) == 3 && ioi_ms > cfg.shape.hard_ioi_ms;
                    let min_skip_ms = cfg.shape.transition_min_skip(kbqnb_hard, self.patch.spec.zones[idx].interval);
                    let min_skip = ms_to_frames(min_skip_ms, self.sample_rate) as u64;
                    raw.max(min_skip.min(lead_sample_frames.saturating_sub(1))) as usize
                }
                _ => {
                    // Reactive / NO-SHIFT path: the real CSS `$1fvjk` — velocity-range
                    // base + soft/fast IOI boost (falls back to the legacy IOI
                    // curve when the spec authors no bases).
                    let off_ms = self.patch.spec.legato_cfg().lt_offset_ms(ioi_ms, velocity, self.legato_expressive);
                    let off = ms_to_frames(off_ms.round() as u32, self.sample_rate) as u64;
                    off.min(lead_sample_frames) as usize
                }
            }
        };
        // CSS `%jcxqm` two-stage transition fade-in (document path): the
        // transition EMERGES via the swell over the window from its audible
        // start to the arrival, reaching full ON the tick — instead of a 25 ms
        // declick that reads as an artificial onset (the NVLeg sample has no
        // silent head). Same shape as the destination swell (igmiu / IOI-scaled
        // $x444h), capped at the audible window so it lands full at the arrival.
        let patch = std::sync::Arc::clone(&self.patch);
        let shape = &patch.spec.legato_cfg().shape;
        let declick_ms = self.patch.spec.performance.voice_timing.sustain_declick_ms;
        self.transition_fade = sched_lead.map(|_| {
            let arrival_wall = ((lead_sample_frames.saturating_sub(start_offset as u64)) as f64 / rate.max(1e-9)).round() as usize;
            let total = ms_to_frames(shape.swell_ms, self.sample_rate)
                .min(arrival_wall)
                .max(ms_to_frames(declick_ms, self.sample_rate));
            let igmiu = shape.swell_split_pct as usize;
            let x444h = shape.swell_divisor_at(ioi_ms) as usize;
            let s1 = total * igmiu / 100;
            let s1d = (total * igmiu / x444h).max(1);
            let s2 = total * (100 - igmiu) / 100;
            (s1, s1d, s2)
        });
        // Deterministic heard-arrival prediction (see
        // [`LegatoFireEvent::arrival`]): the in-sample arrival marker
        // (`lead_in_ms`, measured per zone) minus the offset we skip off the
        // front, in wall frames at this voice's playback rate. When both CC2
        // sides spawn, the last (dominant-selection order) wins — the pair is
        // recorded from the same performance, so the markers agree.
        self.last_arrival_prediction =
            self.frames_rendered + ((lead_sample_frames.saturating_sub(start_offset as u64)) as f64 / rate).round() as u64;
        // Arrival alignment (document path): when the zone's remaining
        // in-sample arrival is SHORTER than the scheduled lead (a corrected
        // per-zone marker under a median-derived schedule lead), the voice is
        // held back by the difference so the pitch change still lands ON the
        // tick — sample-exact, per zone (`spawn_zone_voice_at` computes the
        // hold from this lead and the zone's own marker).
        let restore = self.spawn_align_lead;
        self.spawn_align_lead = sched_lead.filter(|&l| l > 0);
        self.spawn_arrival_override_ms = Some(arrival_eff_ms);
        // The live version skips the lead-in, and the amp envelope's attack
        // with it: the envelope runs on the recording's clock, so the last
        // stretch plays at the level the whole transition has there (an
        // 80 ms legato attack from the entry put a 40 ms live arrival at
        // half level).
        self.spawn_env_skip = if live_lead.is_some() {
            (start_offset as f64 / rate.max(1e-9)).round() as usize
        } else {
            0
        };
        let ok = self.spawn_zone_voice_at(idx, to, VoiceKind::Legato, gain, None, pitch_offset, start_offset);
        self.spawn_env_skip = 0;
        self.spawn_arrival_override_ms = None;
        self.spawn_align_lead = restore;
        self.transition_fade = None;
        if crate::engine::legato_debug() {
            eprintln!(
                "LEGATO {}→{} zone={} root={} int={} dir={} lead_ms={} sched={:?} offset={} pitch_off={} spawned={}",
                from,
                to,
                self.patch.spec.zones[idx].file,
                self.patch.spec.zones[idx].root_key,
                self.patch.spec.zones[idx].interval,
                self.patch.spec.zones[idx].direction,
                self.patch.spec.zones[idx].transition_arrival_ms(),
                sched_lead,
                start_offset,
                pitch_offset,
                ok,
            );
        }
    }

    /// Pick the transition zone for (articulation, direction, dynamic,
    /// named lower note, interval): exact interval at the nearest recorded
    /// root wins; otherwise nearest interval, nearest root. Honours the solo
    /// mic. Destination-pitch correctness never depends on this choice (the
    /// caller re-tunes), only lead-in realism does.
    pub(crate) fn find_transition_zone(&self, artic: &str, direction: &str, dynamic: &str, named: u8, interval: u32) -> Option<usize> {
        let mut best: Option<(u32, usize)> = None;
        for (i, z) in self.patch.spec.zones.iter().enumerate() {
            if !zone_trigger_matches(z, ZoneTrigger::Attack) {
                continue;
            }
            if z.interval == 0 || !z.articulation.eq_ignore_ascii_case(artic) {
                continue;
            }
            if !z.direction.eq_ignore_ascii_case(direction) {
                continue;
            }
            if !dynamic.is_empty() && !z.dynamic.is_empty() && !z.dynamic.eq_ignore_ascii_case(dynamic) {
                continue;
            }
            if let Some(solo) = &self.solo_mic
                && !z.mic.eq_ignore_ascii_case(solo)
            {
                continue;
            }
            let d_int = z.interval.abs_diff(interval);
            let d_root = u32::from(z.root_key.abs_diff(named));
            let score = d_int * 100 + d_root;
            if best.is_none_or(|(s, _)| score < s) {
                best = Some((score, i));
            }
        }
        best.map(|(_, i)| i)
    }

    /// Spawn the recorded RELEASE sample (e.g. `NVrel`/`Vsusrel`) for the
    /// current sustain articulation when a note is released — CSS's release
    /// tail. No-op if the articulation declares no `release_artic`.
    pub(crate) fn spawn_release(&mut self, note: u8) {
        let release_of = |engine: &Self, artic: &str| engine.patch.spec.articulation(artic).and_then(|a| a.release_artic.clone());
        let Some(rel_id) = release_of(self, &self.articulation) else {
            return;
        };
        // Kontakt releases BOTH sides of the CC2 vibrato pair (NVrel and
        // Vsusrel each on their own CC2 curve), the way both bodies played.
        // Only when the pair's release carries decoded group curves — the
        // legacy single-side release is unchanged elsewhere.
        let pair_rel = self
            .find_vibrato_pair_id(&self.articulation)
            .and_then(|p| release_of(self, &p))
            .filter(|r| *r != rel_id)
            .filter(|r| self.patch.spec.articulation(r).is_some_and(|a| !a.group_curves.is_empty()));
        self.spawn_release_of(note, rel_id);
        if let Some(r) = pair_rel {
            self.spawn_release_of(note, r);
        }
    }

    fn spawn_release_of(&mut self, note: u8, rel_id: String) {
        let (lo, hi, blend) = self.layers_for_artic(&rel_id);
        let dynamic = if blend >= 0.5 { hi } else { lo };
        let rr = self.forced_rr.map_or(self.zone_rr_counter, |f| f as usize);
        // Release samples are non-directional → pass "" (no direction filter).
        // CSS's recorded releases are a subtle bow-off tail UNDER the note's
        // decay — but these samples are normalised loud, so at unity (×makeup)
        // they spike louder than the note itself ("note-off noise"). Trim them.
        // With decoded group curves the layer is chosen below, per curve — the
        // legacy single-layer pick must not gate it (it found no zone for
        // CSS marcato's mf/f/fff releases and skipped the release entirely).
        let has_curves = self.patch.spec.articulation(&rel_id).is_some_and(|a| !a.group_curves.is_empty());
        let legacy = self.find_layer_zone(&rel_id, "", &dynamic, note, rr);
        if let Some(idx) = legacy.or(has_curves.then_some(usize::MAX)) {
            // DECODED release level (§11): base −6.0 dB ($jljyh/$ofpdo) × the
            // linear held-time curve %ru5pa — a further −6 dB at 10 ms held,
            // fading to 0 dB extra by ≥ 1 s. Short taps get quiet bow-offs;
            // long notes get the full (still −6 dB) release tail.
            let held_ms = self.note_on_frame.get(&note).map_or(1000.0, |&f| {
                crate::engine::frames_to_ms(self.frames_rendered.saturating_sub(f), self.sample_rate)
            });
            let perf = &self.patch.spec.performance;
            let held_gain = if perf.release_held_table.is_empty() {
                let held_db = if held_ms >= 1000.0 {
                    0.0
                } else {
                    -6.0 * (1.0 - ((held_ms - 10.0).max(0.0) / 990.0))
                };
                db_to_gain(-6.0 + held_db)
            } else {
                // KSP 21171-21196: `$gflmk = $ofpdo·%ru5pa[held/10 − 1]/100`.
                let t = &perf.release_held_table;
                let i = ((held_ms / 10.0) as i64 - 1).clamp(0, t.len() as i64 - 1) as usize;
                db_to_gain(perf.release_held_db * f32::from(t[i]) / 100.0)
            };
            // The body's own held-time curves, by context (CSB): they replace
            // the library curve and the connection's flat in-phrase level.
            let by_held = self
                .patch
                .spec
                .articulation(&self.articulation)
                .and_then(|a| a.release_by_held.clone());
            let release_gain = if let Some(rb) = by_held {
                let ctx = self.release_context.unwrap_or(if !self.legato_enabled {
                    crate::spec::ReleaseContext::Detached
                } else if self.line().connected {
                    crate::spec::ReleaseContext::PhraseEnd
                } else {
                    crate::spec::ReleaseContext::First
                });
                let Some(db) = rb.db(ctx, held_ms) else {
                    return;
                };
                perf.release_gain * db_to_gain(db)
            } else {
                self.release_gain_override.unwrap_or(perf.release_gain * held_gain)
            };
            // Kontakt plays the release `wait(2000)` µs after the note-off
            // (KSP 20788) — the spec's `release_delay_ms` — on top of any hold
            // the caller set (a marcato transition waiting a script tick).
            let outer_hold = self.spawn_extra_hold;
            self.spawn_extra_hold = outer_hold + ms_to_frames_f(perf.release_delay_ms, self.sample_rate) + self.release_extra_hold;
            // Decoded group curves: every release layer plays, crossfaded by
            // CC36 (= last CC1) and CC2 — like the body it ends.
            let curves = self
                .patch
                .spec
                .articulation(&rel_id)
                .filter(|a| !a.group_curves.is_empty())
                .map(|a| a.dynamics.clone());
            if let Some(dyns) = curves {
                let side = self.vibrato_side_gain(&rel_id);
                for label in dyns {
                    let g = side * self.group_curve_gain(&rel_id, &label).unwrap_or(0.0);
                    if g <= 0.0 {
                        continue;
                    }
                    if let Some(i) = self.find_layer_zone(&rel_id, "", &label, note, rr) {
                        self.spawn_zone_voice(i, note, VoiceKind::Release, release_gain * g, None, 0.0);
                    }
                }
                self.spawn_extra_hold = outer_hold;
                return;
            }
            self.spawn_zone_voice(idx, note, VoiceKind::Release, release_gain, None, 0.0);
            self.spawn_extra_hold = outer_hold;
        }
    }

    /// An NI piano's key-up: the release sample its release script would
    /// play (`crate::piano_release`) — the layer and level from the struck
    /// velocity and held time, faded in. `false` when this engine is not an
    /// NI piano (the caller falls back to its own release handling); `true`
    /// otherwise, whether or not the law plays a release for this key.
    pub(crate) fn spawn_piano_release(&mut self, note: u8) -> bool {
        let Some(pv) = self.piano_voice else {
            return false;
        };
        let (velocity, _) = self.strike[usize::from(note & 127)];
        if velocity == 0 {
            return true;
        }
        let held_ms = self.note_on_frame.get(&note).map_or(0.0, |&f| {
            crate::engine::frames_to_ms(self.frames_rendered.saturating_sub(f), self.sample_rate)
        });
        let levels = crate::piano_release::SnapshotLevels::of(pv.offsets.piano, pv.snapshot);
        // Hammer noise (script 1, `case 7`): the key's hammer sample at the
        // release velocity, `(vel − 127)·150` mdB, in the Hammer group's
        // volume — played on every key-up when the snapshot has it on.
        if let Some(vol) = levels.hammer_volume {
            let db = (i32::from(velocity) - 127) as f32 * 0.150 + crate::piano_release::kontakt_volume_db(vol) + levels.instrument_db;
            self.spawn_piano_noise(note, "Hammer", velocity, db);
        }
        let law = crate::piano_release::ReleaseLaw::of(pv.offsets.piano);
        let Some(rel) = law.release(note, velocity, held_ms) else {
            return true;
        };
        // The Release group's volume is the snapshot's.
        let group_db = crate::piano_release::kontakt_volume_db(levels.release_volume) + levels.instrument_db;
        let picks = self.piano_release_zones(note, rel.layer_velocity);
        let rr = self.zone_rr_counter;
        self.zone_rr_counter = rr.wrapping_add(1);
        let fade = ms_to_frames(rel.fade_in_ms.round() as u32, self.sample_rate);
        // The release script adds the struck note's Dynamic Range volume
        // (`%EVENT_PAR[3]` = script 0's absolute `$DynamicRange`, from the
        // shifted velocity) — not the note's whole voicing.
        let dyn_db = pv.dynamic_mdb_absolute(velocity, levels.dynamics + pv.dynamic_range) as f32 / 1000.0;
        let saved = std::mem::replace(&mut self.piano_trim_db, dyn_db);
        for (_, zones) in picks {
            let idx = zones[rr % zones.len()];
            if self.spawn_zone_voice(idx, note, VoiceKind::Release, db_to_gain(rel.gain_db + group_db), None, 0.0)
                && let Some(v) = self.voices.last_spawned_mut()
            {
                v.start_fade_in(fade);
            }
        }
        self.piano_trim_db = saved;
        true
    }

    /// One of an NI piano's noise layers (`articulation`: `"Hammer"`…) for
    /// `note` at `velocity`, `db` from its script — one round-robin pick per
    /// mic, played through like a release.
    fn spawn_piano_noise(&mut self, note: u8, articulation: &str, velocity: u8, db: f32) {
        let picks = self.piano_zones(articulation, note, velocity);
        let rr = self.zone_rr_counter;
        self.zone_rr_counter = rr.wrapping_add(1);
        let saved = std::mem::replace(&mut self.piano_trim_db, 0.0);
        for (_, zones) in picks {
            let idx = zones[rr % zones.len()];
            self.spawn_zone_voice(idx, note, VoiceKind::Release, db_to_gain(db), None, 0.0);
        }
        self.piano_trim_db = saved;
    }

    /// The Release zones covering `note` at `layer_velocity`, grouped by mic
    /// (each group is one round-robin set).
    pub(crate) fn piano_release_zones(&self, note: u8, layer_velocity: u8) -> Vec<(String, Vec<usize>)> {
        self.piano_zones("Release", note, layer_velocity)
    }

    /// `articulation`'s zones covering `note` at `velocity`, grouped by mic.
    fn piano_zones(&self, articulation: &str, note: u8, velocity: u8) -> Vec<(String, Vec<usize>)> {
        let layer_velocity = velocity;
        let mut picks: Vec<(String, Vec<usize>)> = Vec::new();
        // Only the zones covering the key: a sampled piano has thousands, and
        // a pedal let go of asks for every note it held in one block.
        let key = usize::from(note);
        let covering = self.zone_keys.get(key).into_iter().chain(self.release_keys.get(key));
        for &i in covering.flat_map(|zones| zones.iter()) {
            let (i, z) = (i as usize, &self.patch.spec.zones[i as usize]);
            if z.articulation.eq_ignore_ascii_case(articulation)
                && (z.key_min..=z.key_max).contains(&note)
                && (z.vel_min..=z.vel_max).contains(&layer_velocity)
            {
                match picks.iter_mut().find(|(m, _)| *m == z.mic) {
                    Some((_, v)) => v.push(i),
                    None => picks.push((z.mic.clone(), vec![i])),
                }
            }
        }
        picks
    }

    /// Pacific release-overlap: spawn the current articulation's release for
    /// `note` and immediately ramp it to silence over `fade_frames` — the
    /// KSP's `legrel` layer (`$wbgz2` faded over `$amble`), the departed
    /// note's bow-lift sounding UNDER the incoming transition.
    pub(crate) fn spawn_release_overlap(&mut self, note: u8, fade_frames: usize) {
        self.spawn_release(note);
        if let Some(v) = self.voices.last_spawned_mut()
            && v.note == note
        {
            v.ramp_gain(0.0, fade_frames.max(1));
        }
    }

    /// One-shot ATTACK layer spawned with a fresh sustain note-on (Pacific
    /// atk+sus pairing, `ArticulationSpec.attack_artic`). Plays at the same
    /// CC1 dynamics blend; no-op when the articulation declares none.
    pub(crate) fn spawn_attack_layer(&mut self, note: u8) {
        let atk_id = self
            .patch
            .spec
            .articulation(&self.articulation)
            .and_then(|a| a.attack_artic.clone());
        let Some(atk_id) = atk_id else {
            return;
        };
        let (lo, hi, blend) = self.layers_for_artic(&atk_id);
        let dynamic = if blend >= 0.5 { hi } else { lo };
        let rr = self.forced_rr.map_or(self.zone_rr_counter, |f| f as usize);
        if let Some(idx) = self.find_layer_zone(&atk_id, "", &dynamic, note, rr) {
            self.spawn_zone_voice(idx, note, VoiceKind::Short, 1.0, None, 0.0);
        }
    }

    /// Pick the zone index for (articulation, direction, dynamic layer, note),
    /// honouring the solo mic, with simple round-robin over matches by `rr`.
    pub(crate) fn find_layer_zone(&self, artic: &str, direction: &str, dynamic: &str, note: u8, rr: usize) -> Option<usize> {
        // Only the zones covering this key (`zone_keys`, attack triggers, in
        // zone order): a sampled piano has thousands of zones and this runs
        // per layer per note on the audio thread — scanning them all cost
        // ~100 µs a note, a 20-note chord 2 ms, over a 64-frame block's
        // budget. Same filters, same order, same pick as the full scan
        // (`find_layer_zone_scan`, kept for the fallback below and the
        // equivalence test), and nothing allocated.
        let velocity = self.last_velocity;
        let zones = &self.patch.spec.zones;
        let cands = self.zone_keys.get(note as usize).map_or(&[][..], |c| &c[..]);
        let passes = |z: &crate::spec::ZoneSpec| self.zone_passes(z, artic, direction, dynamic);
        // VELOCITY-BANDED zones pick by how hard the key was struck (see the
        // scan); a key covered by no band for this velocity sounds the
        // nearest band rather than nothing.
        let mut in_band = 0usize;
        let mut band = 0..=127;
        let mut nearest_band: Option<(i32, usize)> = None;
        for &i in cands {
            let z = &zones[i as usize];
            if !passes(z) {
                continue;
            }
            if velocity >= z.vel_min && velocity <= z.vel_max {
                if in_band == 0 {
                    band = z.vel_min..=z.vel_max;
                }
                in_band += 1;
            } else {
                let lo = z.vel_min as i32 - velocity as i32;
                let hi = velocity as i32 - z.vel_max as i32;
                let d = lo.max(hi).max(0);
                if nearest_band.is_none_or(|(bd, _)| d < bd) {
                    nearest_band = Some((d, i as usize));
                }
            }
        }
        if in_band > 0 {
            let mut want = self.layer_turn(artic, rr, &band, in_band).unwrap_or(rr % in_band);
            for &i in cands {
                let z = &zones[i as usize];
                if passes(z) && velocity >= z.vel_min && velocity <= z.vel_max {
                    if want == 0 {
                        return Some(i as usize);
                    }
                    want -= 1;
                }
            }
        }
        if let Some((_, i)) = nearest_band {
            return Some(i);
        }
        // No zone covers the key: the nearest recorded pitch (the rare
        // whole-tone-grid library) — the full scan. Kontakt itself plays
        // nothing there (`strict_key_ranges`: CSS harmonics below G3).
        if self.patch.spec.performance.strict_key_ranges {
            return None;
        }
        self.find_layer_zone_scan(artic, direction, dynamic, note, rr)
    }

    /// Whether zone `z` is one `find_layer_zone` may play for this layer.
    pub(crate) fn zone_passes(&self, z: &crate::spec::ZoneSpec, artic: &str, direction: &str, dynamic: &str) -> bool {
        if z.disabled || !z.articulation.eq_ignore_ascii_case(artic) {
            return false;
        }
        if !z.direction.is_empty() && !z.direction.eq_ignore_ascii_case(direction) {
            return false;
        }
        if !dynamic.is_empty() && !z.dynamic.is_empty() && !z.dynamic.eq_ignore_ascii_case(dynamic) {
            return false;
        }
        if let Some(solo) = &self.solo_mic
            && !z.mic.eq_ignore_ascii_case(solo)
        {
            return false;
        }
        true
    }

    /// Every zone in the patch, scanned — what `find_layer_zone` does
    /// through its key index, and its fallback when no zone covers the key.
    pub(crate) fn find_layer_zone_scan(&self, artic: &str, direction: &str, dynamic: &str, note: u8, rr: usize) -> Option<usize> {
        // Zones whose velocity band contains the played velocity, kept apart
        // from the rest so a band miss can fall back rather than go silent.
        let mut matches: Vec<usize> = Vec::new();
        let mut off_band: Vec<usize> = Vec::new();
        let velocity = self.last_velocity;
        // Nearest single-key zone when no zone spans the note: CSS records a
        // whole-tone grid (every other semitone) and pitch-shifts ±1 to fill,
        // and the extracted zones are single-key (key_min == key_max), so even
        // notes have no exact zone — fall back to the closest recorded pitch.
        let mut nearest: Option<(u8, usize)> = None;
        for (i, z) in self.patch.spec.zones.iter().enumerate() {
            if !zone_trigger_matches(z, ZoneTrigger::Attack) {
                continue;
            }
            if !z.articulation.eq_ignore_ascii_case(artic) {
                continue;
            }
            if !z.direction.is_empty() && !z.direction.eq_ignore_ascii_case(direction) {
                continue;
            }
            if !dynamic.is_empty() && !z.dynamic.is_empty() && !z.dynamic.eq_ignore_ascii_case(dynamic) {
                continue;
            }
            if let Some(solo) = &self.solo_mic
                && !z.mic.eq_ignore_ascii_case(solo)
            {
                continue;
            }
            if note >= z.key_min && note <= z.key_max {
                // VELOCITY-BANDED zones pick by how hard the key was struck.
                //
                // Without this the dynamic layer was chosen by round-robin
                // across every band, so an NI piano — 28 velocity layers per
                // key — played an arbitrary one, very often the `pp` sample,
                // at any velocity. That is a piano with no hammer, no core
                // tone and no dynamics: "it plays samples but sounds nothing
                // like a piano". CSS is untouched, because its sustain zones
                // span the full range and select by CC1 dynamic LABEL, so
                // every candidate is in band and this changes nothing.
                if velocity >= z.vel_min && velocity <= z.vel_max {
                    matches.push(i);
                } else {
                    off_band.push(i);
                }
            } else {
                let dist = (z.root_key as i32 - note as i32).unsigned_abs() as u8;
                if nearest.is_none_or(|(d, _)| dist < d) {
                    nearest = Some((dist, i));
                }
            }
        }
        if !matches.is_empty() {
            return Some(matches[rr % matches.len()]);
        }
        // The key is covered but no band claims this velocity (a library with
        // gaps in its velocity map). Sounding the nearest band beats silence.
        if !off_band.is_empty() {
            let nearest = off_band
                .iter()
                .min_by_key(|&&i| {
                    let z = &self.patch.spec.zones[i];
                    let lo = z.vel_min as i32 - velocity as i32;
                    let hi = velocity as i32 - z.vel_max as i32;
                    lo.max(hi).max(0)
                })
                .copied();
            if nearest.is_some() {
                return nearest;
            }
        }
        // No exact zone — use the nearest recorded pitch within range and let
        // spawn_zone_voice pitch-shift it (note - root_key semitones).
        nearest
            .filter(|(d, _)| *d <= self.patch.spec.performance.zone_pitch_tolerance)
            .map(|(_, i)| i)
    }

    /// Spawn a voice from zone `idx` for `note` with a layer `kind` and
    /// crossfade `gain_scale` (multiplied into the zone's own gain). Returns
    /// false if the sample isn't loaded yet.
    pub(crate) fn spawn_zone_voice(
        &mut self,
        idx: usize,
        note: u8,
        kind: VoiceKind,
        gain_scale: f32,
        dyn_layer: Option<DynLayer>,
        pitch_offset: f64,
    ) -> bool {
        // A fresh attack played live may be trimmed (the live version's
        // `attack_trim_ms`); a transition or a release never is.
        let trim = match kind {
            VoiceKind::Legato | VoiceKind::Release => 0,
            VoiceKind::SustainNVLo
            | VoiceKind::SustainNVHi
            | VoiceKind::SustainVibLo
            | VoiceKind::SustainVibHi
            | VoiceKind::SustainLo
            | VoiceKind::SustainHi
            | VoiceKind::SustainLayer
            | VoiceKind::Short
            | VoiceKind::Zoned => {
                let artic = self.patch.spec.zones.get(idx).map_or("", |z| z.articulation.as_str());
                self.live_policy(artic)
                    .map_or(0, |p| ms_to_frames(p.attack_trim_ms, self.sample_rate))
            }
        };
        self.spawn_zone_voice_at(idx, note, kind, gain_scale, dyn_layer, pitch_offset, trim)
    }

    /// [`spawn_zone_voice`](Self::spawn_zone_voice) starting `start_offset`
    /// frames INTO the zone's window — the legato prefire path skips the
    /// surplus of a transition sample's measured lead-in so the pitch change
    /// lands exactly on the destination tick.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn spawn_zone_voice_at(
        &mut self,
        idx: usize,
        note: u8,
        kind: VoiceKind,
        gain_scale: f32,
        dyn_layer: Option<DynLayer>,
        pitch_offset: f64,
        start_offset: usize,
    ) -> bool {
        // The layer's release volume; off means no key-up voice at all.
        let gain_scale = if matches!(kind, VoiceKind::Release) {
            if self.release_level <= 0.0 {
                return false;
            }
            let follow = if self.release_follows_body {
                self.voices.note_body_ratio(note)
            } else {
                1.0
            };
            gain_scale * self.release_level * follow
        } else {
            gain_scale
        };
        // a player's volume, pan and key (`players.rs`)
        let player = self.spawn_player.unwrap_or_default();
        let gain_scale = if player.gain_db == 0.0 {
            gain_scale
        } else {
            gain_scale * db_to_gain(player.gain_db)
        };
        // The zone, borrowed through a handle on the patch of its own, so
        // its ids and path outlive the `&mut self` bookkeeping below with no
        // copies (a note-on allocates nothing).
        let patch = std::sync::Arc::clone(&self.patch);
        let z = &patch.spec.zones[idx];
        // a zone with Kontakt's Tracking off sounds its root on every key
        let root_key = if z.fixed_pitch { note } else { z.root_key };
        let (tune_cents, gain_db, mic, pan) = (z.tune_cents, z.gain_db, z.mic.as_str(), self.spawn_pan.unwrap_or(z.pan));
        let zone_artic = z.articulation.as_str();
        // Per-articulation fixed transpose (CSS Harmonics -12: shipped zones are
        // mapped an octave above CSS's sounded pitch). Applied to the playback
        // rate only; zone selection already keyed off the played note.
        let artic_transpose = self.patch.spec.articulation(&z.articulation).map_or(0.0, |a| a.transpose as f64);
        let (sample_start, sample_end) = (z.sample_start, z.sample_end);
        let playback_mode = z.playback_mode.clone();
        let (loop_start, loop_end) = (z.loop_start, z.loop_end);
        let alternating = zone_is_alternating_loop(z);
        // Zone descriptors for the render trace — cloned only while tracing.
        let trace_zone = self.trace_enabled.then(|| {
            (
                z.file.clone(),
                z.articulation.clone(),
                z.dynamic.clone(),
                z.direction.clone(),
                z.interval,
            )
        });
        // Stem class: a Release voice follows its PARENT articulation (a
        // short's release lands in the Shorts stem); everything else is
        // classed by the zone's own articulation.
        let artic_class = if matches!(kind, VoiceKind::Release) {
            self.artic_class_for(&self.articulation)
        } else {
            self.artic_class_for(&z.articulation)
        };
        let line = self.cur_line as u8;
        let path = &patch.zone_paths[idx];
        // Which zone actually sounded, and for which velocity — the question
        // "why did it play THAT sample" needs answering from a running rig,
        // not just a test harness.
        tracing::debug!(
            target: "sampler::trigger",
            note,
            velocity = self.last_velocity,
            zone = idx,
            vel_min = self.patch.spec.zones[idx].vel_min,
            vel_max = self.patch.spec.zones[idx].vel_max,
            root = self.patch.spec.zones[idx].root_key,
            file = %path.file_name().and_then(|s| s.to_str()).unwrap_or_default(),
            "zoned spawn"
        );

        let Some(data) = self.sample_for(path) else {
            self.cache_misses.set(self.cache_misses.get().saturating_add(1));
            self.record_cache_miss(path);
            // This is a note the player pressed that produced NO SOUND, and
            // until now the zoned path dropped it in silence: no trace event,
            // and no bump of the process-wide counter — so `notes_dropped()`
            // read zero while a whole keyboard went dead, and the render trace
            // showed a note-on with nothing after it. The convention path has
            // always recorded both; matching it here is what lets anyone tell
            // "this zone is not resident yet" from "this note is unmapped",
            // which are different faults with different fixes.
            crate::engine::note_dropped();
            self.trace_push(TraceKind::SampleMiss {
                note,
                articulation: zone_artic.to_owned(),
                dynamic: String::new(),
                rr: 0,
                reason: MissReason::NotLoaded,
            });
            // Warm it off-thread so the next hit of this note sounds.
            self.cache.warm_async(path);
            return false;
        };
        let num_frames = data.num_frames;

        // `pitch_offset` lets legato keep the correct note-tag (`to`, for
        // note-off/silence) while shifting the recorded transition so it lands
        // on the target (CSS legato samples are source-labelled a grid step away).
        let body_tune = if matches!(kind, VoiceKind::SustainLayer) {
            f64::from(self.body_tune_cents) / 100.0
        } else {
            0.0
        };
        let semitones = note as f64 - root_key as f64 + pitch_offset + artic_transpose + body_tune;
        // Split pitch from playback speed (whole-tone-grid fill): the integer
        // TRANSPOSITION (note - root_key) becomes a time-preserving pitch
        // shift on the voice so an off-grid note keeps its recorded arrival
        // timing; only TUNING (per-zone + master, tiny) rides `rate`, which
        // now carries just tuning × SR-conversion. `transpose_cents == 0` on
        // the recorded grid → no shifter, byte-identical to before.
        // Time-preserving transposition is a CS-family need: those libraries
        // sample 6 of 12 pitch classes, so a transposed note must still last
        // exactly as recorded or its legato arrival lands off the grid. The
        // barberpole shifter that buys it costs two cubic-interpolated reads
        // and a crossfade PER SAMPLE — measured at roughly 10x a plain voice,
        // and on the keys rig 9 transposed voices out of 432 were ~19% of the
        // audio thread.
        //
        // A chromatically sampled library needs none of it: transposition is
        // rare (a release tail reaching past its sampled range) and nobody
        // minds it running a few milliseconds short. Fold it into the playback
        // rate instead, which is free.
        let (transpose_cents, resample_semitones) = if self.cs_family() && !self.patch.spec.performance.resample_transpose {
            (semitones * 100.0, 0.0)
        } else {
            (0.0, semitones)
        };
        // the articulation's per-key tuning (`key_pitch_cents`)
        let key_cents = self
            .patch
            .spec
            .articulation(&self.patch.spec.zones[idx].articulation)
            .and_then(|a| a.key_pitch_cents.get(usize::from(note & 127)))
            .copied()
            .unwrap_or(0.0);
        let tune_cents_total = tune_cents as f64
            + f64::from(self.spawn_tune_cents)
            + self.master_tune_cents()
            + f64::from(self.piano_key_cents[usize::from(note & 127)])
            + f64::from(key_cents);
        let rate = 2.0f64.powf(tune_cents_total / 1200.0 + resample_semitones / 12.0);

        // Marker position for playback emission (FILE frames): the zone's
        // heard-arrival CLAIM, exactly the ladder the alignment uses —
        // measured `arrival_ms`, else `lead_in_ms` for pitch transitions,
        // else the global short pre-delay, else "heard at playback start"
        // (0 → the marker emits on the voice's first sounding frame).
        // Attack kinds only: release tails and CC-trigger voices have no
        // grid arrival.
        let marker_arrival_file = if matches!(kind, VoiceKind::Legato | VoiceKind::Short | VoiceKind::SustainLayer) {
            let z = &self.patch.spec.zones[idx];
            let ms = if z.arrival_ms > 0.0 {
                z.arrival_ms
            } else if matches!(kind, VoiceKind::Legato) && z.interval > 0 {
                z.lead_in_ms
            } else if matches!(kind, VoiceKind::Short) {
                self.patch.spec.short_note_timing.as_ref().map_or(0.0, |t| t.pre_delay_ms as f32)
            } else {
                0.0
            };
            Some(f64::from(ms) / 1000.0 * data.sample_rate as f64 + f64::from(sample_start))
        } else {
            None
        };

        // ── Per-zone arrival alignment (document scheduling) ─────────────
        // The scheduler pre-rolled this trigger by `spawn_align_lead` wall
        // frames (an upper bound over the candidate zones); this voice is
        // held back by `lead − its own heard-arrival` so the note is HEARD
        // exactly on the grid tick — per round-robin / mic / dynamic layer.
        // The zone's claim is the MEASURED `arrival_ms` when present, else
        // the historical fallback (shorts: the global `pre_delay_ms`;
        // transitions: metadata `lead_in_ms`; sustains: heard-at-trigger),
        // which reproduces the pre-marker timing for unmeasured zones.
        let start_hold = match self.spawn_align_lead {
            Some(lead) => {
                let z = &self.patch.spec.zones[idx];
                // The zone's arrival claim (ms of sample time from playback
                // start). `None` = no claim at all — an UNMEASURED pitch
                // transition, whose schedule lead was built on the premise
                // that the sample's intrinsic latency IS the lead (legacy
                // behaviour): fire immediately, no hold.
                let eff_ms = if matches!(kind, VoiceKind::Legato) && z.interval > 0 && self.spawn_arrival_override_ms.is_some() {
                    // Diagnostic sweep: the transition caller already
                    // computed the re-interpreted arrival — use it verbatim.
                    self.spawn_arrival_override_ms
                } else if z.arrival_ms > 0.0 {
                    Some(z.arrival_ms)
                } else if matches!(kind, VoiceKind::Legato) && z.interval > 0 {
                    (z.lead_in_ms > 0.0).then_some(z.lead_in_ms)
                } else if matches!(kind, VoiceKind::Short) {
                    // Unmeasured short: the historical claim is the global
                    // recorded pre-delay.
                    Some(self.patch.spec.short_note_timing.as_ref().map_or(0.0, |t| t.pre_delay_ms as f32))
                } else {
                    // Unmeasured sustain / re-trigger: heard at trigger.
                    Some(0.0)
                };
                match eff_ms {
                    Some(eff_ms) => {
                        // Arrival in FILE frames from playback start, minus
                        // whatever the caller already skipped off the front
                        // (`start_offset`), converted to wall frames at this
                        // voice's true playback advance (pitch rate ×
                        // source/output sample-rate ratio).
                        let sr_scale = data.sample_rate as f64 / self.sample_rate as f64;
                        let arrival_file = (f64::from(eff_ms) / 1000.0 * data.sample_rate as f64) - start_offset as f64;
                        let arrival_wall = (arrival_file.max(0.0) / (rate * sr_scale)).round() as u64;
                        let hold = lead.saturating_sub(arrival_wall) as usize;
                        // The deterministic heard-arrival this spawn actually
                        // produces (fire-log truth for transitions/re-bows).
                        self.last_arrival_prediction = self.frames_rendered + hold as u64 + arrival_wall;
                        hold
                    }
                    None => 0,
                }
            }
            None => 0,
        } + self.spawn_extra_hold;
        let is_sustain_layer = matches!(
            kind,
            VoiceKind::SustainNVLo
                | VoiceKind::SustainNVHi
                | VoiceKind::SustainVibLo
                | VoiceKind::SustainVibHi
                | VoiceKind::SustainLo
                | VoiceKind::SustainHi
                | VoiceKind::SustainLayer
        );
        // OUTPUT_MAKEUP is a synth-loop-plateau compensation (see its doc): it
        // applies to looping sustain-layer voices (which replay the sample body's
        // steady plateau ~6 dB below the recorded peak). The MAIN held tone
        // (`%grhcg`) is a sustain layer either way — for the first note it gets
        // the full +6 dB makeup; for a legato-connected note it additionally
        // carries the −6 dB `$3tsb0` legato makeup (`legato_sustain`), netting
        // 0 dB → the note sits ~6 dB below the fresh first note (the real CSS
        // handoff). The one-shot bow-change TRANSITION (`VoiceKind::Legato`, the
        // `%ftriy` attack ornament) is NOT the held body, so it takes NO makeup —
        // it plays at recorded level scaled by CC1, same net level as the −6 dB
        // sustain it overlays. Shorts and release tails play the recording as-is.
        // The −6 dB `$3tsb0` connected-sustain TRIM is STRUCTURAL legato level
        // (a connected note sits 6 dB below the fresh first note), NOT CC1
        // amplitude dynamics — so it stays ON even in pure playback (pure only
        // disables the CC1 dynamics crossfade). Every legato-connected sustain
        // enters 6 dB down and blooms back (below); the first note of a phrase
        // (not `legato_sustain`) keeps the full +6 dB makeup.
        let makeup = if is_sustain_layer {
            let mut m = db_to_gain(self.patch.spec.performance.sustain_makeup_db);
            if self.legato_trim {
                // −6 dB `$3tsb0` structural trim (chord-mode only, §11 — so
                // `legato_trim` is currently never set on the mono path).
                m *= db_to_gain(self.patch.spec.legato_cfg().sustain_trim_db);
            }
            // `change_vol($dtxpw,$1z3x0*100,1)` (script 20090). A SEPARATE
            // write from the trim above — gating it on `legato_trim` is what
            // had kept it dead ever since the trim went chord-only.
            if self.legato_attack_dip_db != 0.0 {
                m *= db_to_gain(self.legato_attack_dip_db);
            }
            m
        } else {
            1.0
        };
        // CSS `%1wcdh` slow secondary bloom: the −6 dB (`$3tsb0`) connected
        // sustain swells back to FULL body over ~1 s ($foyeb/$g4dbu), so a
        // long held note doesn't sit 6 dB down until its next join — without
        // it the note's carrier has decayed by the time the next
        // transition's pre-bow plays (slow tempi), and the incoming
        // destination pitch reads early against a vanishing source.
        // Multiplicative on the voice, so CC1/CC2 re-levelling keeps working.
        // Structural (the counterpart of the trim above), so it stays in pure.
        let bloom = if is_sustain_layer && self.legato_trim {
            let cfg = self.patch.spec.legato_cfg();
            let frames = ms_to_frames(cfg.sustain_bloom_ms, self.sample_rate);
            (frames > 0).then(|| (frames, db_to_gain(-cfg.sustain_trim_db)))
        } else {
            None
        };
        // The piano controls' compensating trim for this note — 0 dB (unity)
        // whenever no piano voice is installed. Multiplicative alongside the
        // zone gain so CC-driven re-levelling downstream still works.
        //
        // A resonance voice takes the Resonances level *instead* of the
        // note's Color/Dynamic trim: it is a sympathetic bed, not the struck
        // note, and the KSP levels it on its own bus.
        let piano_db = match self.piano_voice {
            Some(pv) if crate::piano_voice::PianoVoice::is_resonance_group(zone_artic) => {
                pv.resonance_gain_db(self.cc64_held).unwrap_or(0.0)
            }
            _ => self.piano_trim_db,
        };
        // Omnisphere's amp velocity law, when the engine hosts a patch layer.
        let vel_law = self.velocity_sens.map_or(1.0, |s| {
            let v = f32::from(self.last_velocity) / 127.0;
            1.0 - s + s * v * v
        });
        // Everything but the controller-driven `gain_scale`: what CC
        // re-levelling must keep (`Voice::level`).
        let artic = self.patch.spec.articulation(&self.patch.spec.zones[idx].articulation);
        let artic_interp = artic
            .map(|a| a.interpolation.as_str())
            .filter(|s| !s.is_empty())
            .map(super::resample::Interp::parse);
        let artic_pitch_modulated = artic.is_some_and(|a| a.pitch_modulated);
        // A sustained body's level by velocity (`ArticulationSpec::
        // vel_gain_db`; shorts apply it in `trigger_zoned_short`): CSSS
        // marcato, `(127 − vel) · %lwgt4[50] / 100` from `$5n14h` (CSSS
        // 12036-12037, the connection path that draws the random offset).
        let body_vel_db = if is_sustain_layer {
            artic
                .and_then(|a| a.vel_gain_db.get(usize::from(self.last_velocity.min(127))).copied())
                .unwrap_or(0.0)
        } else {
            0.0
        };
        let artic_level_db = artic.map_or(0.0, |a| a.level_db) + body_vel_db;
        let level = 10.0f32.powf((gain_db + artic_level_db) / 20.0)
            * makeup
            * db_to_gain(piano_db)
            * vel_law
            * db_to_gain(self.patch.spec.performance.instrument_gain_db + self.ensemble_db());
        let gain = level * gain_scale;
        let mic_index = self.mic_index_for(mic);

        // Decoded ENV_FLEX amp envelope for this voice's articulation family
        // (`CSS_GROUP_MOD.md` §2). Built once, cloned per unison copy. Sustains
        // freeze at their hold level while held (indefinite sustain); shorts and
        // releases play their decoded decay one-shot.
        let flex_artic = zone_artic;
        let route_line = self.cur_line;
        let route_cc = |cc: u8| self.line_cc(route_line, cc);
        let sources = TimeRouteSources {
            velocity: self.last_velocity,
            cc: &route_cc,
        };
        let flex_env = amp_env_for(
            &self.patch.spec,
            flex_artic,
            &self.patch.spec.zones[idx].dynamic,
            &kind,
            is_sustain_layer,
            self.sample_rate,
            &sources,
        );
        let flex_env2 = self
            .patch
            .spec
            .articulation(flex_artic)
            .filter(|a| !a.amp_env2.is_empty())
            .and_then(|a| {
                let t: voice::Segments<(f32, f32, f32)> = a.amp_env2.iter().map(|s| (s.time_ms, s.level, s.curve)).collect();
                FlexEnv::from_segments(&t, 0.0, self.sample_rate, false)
            });

        let pitch_env = match patch
            .spec
            .articulation(flex_artic)
            .filter(|a| !a.pitch_env.is_empty())
            .map(|a| (&a.pitch_env, a.pitch_env_cents, a.pitch_env_random.as_ref()))
        {
            Some((segs, cents, random)) => {
                let mut t: voice::Segments<(f32, f32, f32)> = segs.iter().map(|s| (s.time_ms, s.level, s.curve)).collect();
                let cents = match random {
                    Some(r) => {
                        let (c, decay) = self.random_pitch_env(r, note);
                        if let Some(last) = t.last_mut() {
                            last.0 = decay;
                        }
                        c
                    }
                    None => cents,
                };
                (cents != 0.0)
                    .then(|| FlexEnv::from_segments(&t, 0.0, self.sample_rate, false))
                    .flatten()
                    .map(|e| (e, cents))
            }
            None => None,
        };

        // CSS-style sustains ship no loop points but have a slow ~0.8s natural
        // attack pre-roll that CSS skips (Kontakt sample-start) for a fast attack.
        // Start such bodies at the loud steady region so onsets aren't sluggish.
        // Opt-in only: see `sustain_starts_at_plateau`. "No loop points" is
        // not evidence that an instrument wants its attack skipped — the NI
        // pianos have none either, and skipping a piano's attack removes the
        // hammer and the core of the tone while leaving a plausible-sounding
        // note behind.
        let synth_loop =
            self.cs_family() && is_sustain_layer && loop_end <= loop_start && playback_mode.is_empty() && !alternating && num_frames > 0;
        let (sus_lo, sus_hi) = if synth_loop {
            // Loop the sample's steady plateau — NOT a fixed fraction. The old
            // `num_frames/6 .. 0.55` window started mid-bloom (the slow attack
            // swell), so each wrap dropped back to a still-rising level and the
            // held note pulsed. The plateau finder skips the bloom and the
            // end-decay; fall back to the fractional window if it can't resolve.
            let min_len = ms_to_frames(300, self.sample_rate);
            // Search the body only — keep clear of the recorded end-swell /
            // bow-off in the final ~15%, which would otherwise skew the peak.
            let search_hi = (num_frames as f32 * 0.85) as usize;
            steady_loop_region_cached(&data, num_frames / 12, search_hi, min_len, &mut self.loop_requests).unwrap_or_else(|| {
                let lo = num_frames / 6;
                (lo, ((num_frames as f32 * 0.55) as usize).max(lo + 2))
            })
        } else {
            (0, 0)
        };
        // A CSS legato TRANSITION is a ONE-SHOT bow change (spec §2.2): it does
        // NOT loop its tail. The looping SUSTAIN spawned alongside it (faded in
        // underneath) carries the held note. The old model looped the
        // transition's tail; that produced the tick/loop artifacts the KSP
        // rewrite removes.
        let legato_hold = false;
        let (leg_lo, leg_hi) = (0usize, 0usize);
        // Play from the sample's actual start so the recorded attack (the bow
        // onset) is heard — we want the start of the sample, not a mid-sample
        // jump. The loop below still holds the body for indefinite sustain.
        // (`start_offset` shifts into the window for prefired legato
        // transitions whose measured lead-in exceeds the scheduled lead.)
        // A scripted body variant enters the same file deeper (Kontakt's
        // velocity-2.. zone over it).
        let sample_start = match self.spawn_variant {
            Some(v) if is_sustain_layer && v >= 2 => self.patch.spec.zones[idx]
                .variant_starts
                .get(usize::from(v - 2))
                .copied()
                .unwrap_or(sample_start),
            _ => sample_start,
        };
        let start_frame = sample_start as usize
            + start_offset
            + if is_sustain_layer {
                // a script offset on the body (a leap's entry, a marcato's
                // body offset, a sustain's own start, a handoff layer's
                // entry): the zone may limit it
                let z = &self.patch.spec.zones[idx];
                let layer = self
                    .sustain_fade_in_by_dyn
                    .iter()
                    .find(|(a, d, _, _)| d.eq_ignore_ascii_case(&z.dynamic) && (a.is_empty() || a.eq_ignore_ascii_case(&z.articulation)))
                    .map_or(0, |(_, _, _, o)| *o);
                self.script_offset(idx, self.spawn_extra_start + layer)
            } else if matches!(kind, VoiceKind::Short) && self.spawn_extra_start > 0 {
                // a short's `play_note` offset (`script_start_ms`, set by
                // `trigger_zoned_short`), limited by the zone the same way
                self.script_offset(idx, self.spawn_extra_start)
            } else {
                0
            };

        // Attack envelope. Sustain layers get the full musical attack. Legato
        // transitions and release tails — and ANY voice that starts mid-sample
        // via `start_offset` (prefired transitions skip into the recording) —
        // get a short declick ramp: without it the onset steps from silence to
        // a non-zero sample value and clicks on every note change. Shorts keep
        // their sharp natural attack (they start at true sample-start silence).
        let attack = if self.spawn_fade_attack > 0 {
            // A script `fade_in` on this voice (the fretboard's slides).
            self.spawn_fade_attack
        } else if matches!(kind, VoiceKind::Legato) && self.transition_fade.is_some() {
            // The two-stage transition swell (below) IS the fade-in — no
            // separate declick attack, which would double the onset.
            0
        } else if is_sustain_layer {
            // FRESH sustain attack: the KSP first-note branch plays with NO
            // scripted fade — only the group FLEX declick (4-20 ms) — and the
            // recording's own bow swell delivers the bloom (the measured
            // velocity-dependent rise times ARE the samples). A long engine
            // attack on top double-models the swell and starves the early
            // energy (param-test S13: ref 1.5× our level). Velocity/CC1 shape
            // the onset via layer selection + the attack-transient dip, not an
            // envelope here. Connected sustains keep the authored attack.
            if self.legato_sustain {
                self.attack_frames
            } else if start_offset > 0 {
                // Mid-sample entry starts at a non-zero sample value and WILL
                // click without a ramp — which is the only thing the declick
                // is for.
                ms_to_frames(self.patch.spec.performance.voice_timing.mid_sample_declick_ms, self.sample_rate)
            } else {
                // True sample start: the recording begins at silence, so there
                // is nothing to declick and the ramp only destroys the onset.
                // Applying it unconditionally put a >=20 ms fade-in on every
                // fresh note — inaudible on a bow, fatal on a hammer, whose
                // whole transient lives in the first few milliseconds. It is
                // what "the piano fades in and has no attack" was.
                0
            }
        } else if start_offset > 0 && self.spawn_script_offset {
            // A script's `play_note` offset (the fretboard's lead-in body):
            // Kontakt enters there under the group envelope alone, whose
            // attack the voice's authored `amp_env` already plays.
            0
        } else if start_offset > 0 {
            // Deep mid-sample entry (skipped-swell Low-Latency prefire): fade
            // in over a longer window, scaled to how far we skipped (capped),
            // so the steep bow-change we begin partway through eases in.
            ms_to_frames(self.patch.spec.legato_cfg().skip_declick_ms, self.sample_rate).min(start_offset)
        } else if matches!(kind, VoiceKind::Legato | VoiceKind::Release) {
            ms_to_frames(self.patch.spec.performance.voice_timing.onset_declick_ms, self.sample_rate)
        } else {
            0
        };
        // CSS legato handoff: the main held sustain (`%grhcg`) is spawned during
        // a legato move with only a short declick fade ((0, ~12 ms) — it plays
        // IMMEDIATELY at full level, it is NOT muted/held silent. Overrides the
        // normal attack for this voice only.
        let fade_in_under = if is_sustain_layer {
            let z = &self.patch.spec.zones[idx];
            self.sustain_fade_in_by_dyn
                .iter()
                .find(|(a, d, _, _)| d.eq_ignore_ascii_case(&z.dynamic) && (a.is_empty() || a.eq_ignore_ascii_case(&z.articulation)))
                .map(|(_, _, f, _)| *f)
                .or(self.sustain_fade_in)
        } else if matches!(kind, VoiceKind::Legato) {
            // Transition voice: emerge via the two-stage swell (delay 0 — the
            // `start_hold` above already provides the silent pre-roll).
            self.transition_fade.map(|(s1, s1d, s2)| (0, s1, s1d, s2))
        } else {
            None
        };
        // A Time Machine II zone's pitch marks (found when it was warmed).
        let tm2_marks = (self.patch.spec.zones[idx].tm2_block > 0)
            .then(|| self.patch.tm2_marks.get(idx).cloned())
            .flatten();
        // Unison: spawn N copies spread across ±detune/2 cents + a pan spread,
        // level-compensated. copies == 1 is the normal single-voice path.
        // a player's pan runs ahead of the layer's inserts when it has any
        // (Kontakt's group inserts follow the amplifier), else at the output
        let insert_pan = player.pan != 0.0 && self.insert_plan(idx).is_some();
        let (copies, det_cents, width) = self.unison;
        let copies = copies.max(1);
        let comp = 1.0 / (copies as f32).sqrt();
        for k in 0..copies {
            let off = if copies == 1 {
                0.0
            } else {
                (k as f32 / (copies - 1) as f32) * 2.0 - 1.0
            };
            // Source-vs-output sample-rate compensation (see Voice::with_rate_scale).
            let sr_scale = data.sample_rate as f64 / self.sample_rate as f64;
            let u_rate = rate * 2f64.powf((off * det_cents * 0.5) as f64 / 1200.0) * sr_scale;
            let u_pan = (pan + off * width + self.patch.spec.performance.instrument_pan + if insert_pan { 0.0 } else { player.pan })
                .clamp(-1.0, 1.0);
            let mut voice = Voice::with_rate(data.clone(), note, kind.clone(), u_rate, gain * comp, self.release_frames)
                .with_mic_index(mic_index)
                .with_line(line)
                .with_env_key(player.parent.unwrap_or(note))
                .with_artic_class(artic_class)
                .with_pan_law(u_pan, self.patch.spec.performance.mono_balance_pan)
                .with_attack(attack)
                .with_start_hold(start_hold)
                .with_pitch_cents(transpose_cents)
                .with_level(level * comp)
                .with_interp(artic_interp)
                .with_pitch_modulated(artic_pitch_modulated)
                .with_sample_window(start_frame, (sample_end > 0).then_some(sample_end as usize));
            // A Time Machine II zone plays grain by grain at any speed; one
            // whose marks are not found yet (never warmed) stretches plainly.
            voice = match tm2_marks.clone() {
                Some(marks) => voice.with_tm2(
                    marks,
                    self.spawn_stretch,
                    f64::from(data.sample_rate as f32 / self.sample_rate as f32),
                ),
                None => voice.with_stretch(self.spawn_stretch),
            }
            .with_fade_in_under(0, self.spawn_fade_in);
            if let Some((hold, fade)) = self.spawn_delayed_fade {
                voice = voice.with_delayed_fade(hold, fade);
            }
            // the layer's Kontakt group insert filters/EQs (`group_fx`)
            if let Some(plan) = self.insert_plan(idx) {
                let l = usize::from(line);
                let chain = super::inserts::InsertState::new(plan, self.sample_rate as f32, |cc| self.line_cc(l, cc))
                    .with_velocity(self.note_strike_vel[usize::from(note & 127)])
                    .with_key(player.key.unwrap_or(note));
                voice = voice.with_inserts(Some(chain));
                if insert_pan {
                    voice = voice.with_insert_pan(player.pan);
                }
            }
            // A patch layer's breakpoint amp envelope (not on the release
            // samples, which play after the key).
            if !matches!(kind, VoiceKind::Release) {
                voice = voice.with_amp_points(self.amp_points.clone(), self.sample_rate);
            }
            // Playback-emitted arrival marker: attach the zone's heard-
            // arrival position (FILE frames at the SOURCE rate) so the voice
            // emits the marker when its real playhead crosses it. Underlay
            // sustains spawned during a legato handoff are excluded — their
            // muted `attack_delay` advances the playhead while inaudible, so
            // a crossing there would not be a heard arrival.
            if let Some(m) = marker_arrival_file
                && !(is_sustain_layer && self.legato_sustain)
            {
                voice = voice.with_arrival_marker(m, self.frames_rendered);
            }
            if let Some((delay, stage1_run, stage1_denom, stage2)) = fade_in_under {
                voice = voice.with_two_stage_fade_in(delay, stage1_run, stage1_denom, stage2);
            }
            // Portamento micro-glide on the incoming legato voices (CSS `$ma0b1`),
            // scooping from -jyttf up to true pitch (0).
            if let Some((start_cents, frames)) = self.legato_glide {
                voice = voice.with_pitch_glide(start_cents, 0.0, frames);
            }
            if let Some((frames, target)) = bloom {
                voice = voice.with_slow_bloom(frames, target);
            }
            if let Some(layer) = dyn_layer {
                voice = voice.with_dyn_layer(layer);
            }
            // ENV_FLEX stays in pure playback: its attack segment is a utility
            // declick (and, with amp_env_hold, it just holds a flat plateau —
            // it was never the per-note accent; that was the CC1 crossfade +
            // legato trim/bloom). Pure only disables the CC1 AMPLITUDE
            // DYNAMICS, not the utility fades / arrival timing.
            if let Some(flex) = flex_env.clone() {
                voice = voice.with_flex_env(flex.advanced(self.spawn_env_skip));
            }
            if let Some((env, cents)) = pitch_env.clone() {
                voice = voice.with_pitch_env(env, cents);
            }
            if let Some(env2) = flex_env2.clone() {
                voice = voice.with_flex_env2(env2.advanced(self.spawn_env_skip));
            }
            // A marcato transition's CC-driven body envelopes replace the
            // articulation's own.
            if is_sustain_layer && let Some((e1, e2)) = &self.sustain_flex {
                if let Some(e) = e1 {
                    voice.set_flex_env(e.clone());
                }
                if let Some(e) = e2 {
                    voice.set_flex_env2(e.clone());
                }
            }
            // A held zoned voice (a fretted note) releases on the same law.
            if is_sustain_layer || matches!(kind, VoiceKind::Zoned) {
                let k = self
                    .patch
                    .spec
                    .articulation(flex_artic)
                    .and_then(|a| a.release_curve_k)
                    .unwrap_or(self.patch.spec.performance.release_curve_k);
                voice = voice.with_release_curve(k);
            }
            let loop_xfade = ms_to_frames(self.patch.spec.performance.loop_xfade_ms, self.sample_rate);
            // Effective loop window for this voice: (start, end, xfade). An
            // `end == 0` means the voice plays once to the end (no loop). This
            // is the single source of truth for both the voice and the trace.
            let (eff_ls, eff_le, eff_xf) = if playback_mode.eq_ignore_ascii_case("reverse") {
                voice = voice.reversed();
                (0usize, 0usize, 0usize)
            } else if alternating {
                voice = voice.with_alternating_loop(loop_start as usize, loop_end as usize);
                (loop_start as usize, loop_end as usize, 0)
            } else if loop_end > loop_start {
                voice = voice
                    .with_forward_loop(loop_start as usize, loop_end as usize)
                    .with_loop_xfade(loop_xfade);
                (loop_start as usize, loop_end as usize, loop_xfade)
            } else if synth_loop {
                // CSS sustain samples ship no loop points but must hold
                // indefinitely. Loop the sample's steady plateau (found above),
                // crossfaded at the wrap so the held note neither pulses nor
                // clicks.
                if k == 0 && crate::engine::loop_debug() {
                    eprintln!(
                        "SYNTH_LOOP note={note} len={num_frames} loop={sus_lo}..{sus_hi} \
                         ({:.0}%..{:.0}%) xf={loop_xfade}",
                        100.0 * sus_lo as f32 / num_frames as f32,
                        100.0 * sus_hi as f32 / num_frames as f32,
                    );
                }
                voice = voice.with_forward_loop(sus_lo, sus_hi).with_loop_xfade(loop_xfade);
                (sus_lo, sus_hi, loop_xfade)
            } else if legato_hold {
                voice = voice.with_forward_loop(leg_lo, leg_hi).with_loop_xfade(loop_xfade);
                (leg_lo, leg_hi, loop_xfade)
            } else {
                (0, 0, 0)
            };
            // Mint the trace id BEFORE the pool consumes the voice so the
            // VoiceEnd sweep can correlate this voice's lifetime.
            let trace_voice_id = if k == 0 && self.trace_enabled {
                let id = self.next_trace_voice_id();
                voice.trace_id = Some(id);
                Some(id)
            } else {
                None
            };
            self.voices.spawn(voice);

            // Render trace: record the FIRST copy (unison detune copies are
            // acoustically the same spawn) with everything needed to reason
            // about it after the fact — file, pitch, gain, loop window.
            if let Some(id) = trace_voice_id
                && let Some((file, artic, dynamic, direction, interval)) = trace_zone.clone()
            {
                self.trace_push(TraceKind::VoiceSpawn(TraceVoiceSpawn {
                    voice_id: id,
                    voice_kind: kind.trace_name(),
                    file,
                    note,
                    root_key,
                    rate,
                    gain,
                    dynamic,
                    articulation: artic,
                    mic: mic.to_owned(),
                    direction,
                    interval,
                    rr: 0,
                    start_frame,
                    loop_start: eff_ls,
                    loop_end: eff_le,
                    loop_xfade: eff_xf,
                }));
            }
        }
        true
    }

    pub(crate) fn trigger_zoned_groups(
        &mut self,
        mut pairs: Vec<(u16, u32)>,
        event_note: Option<u8>,
        velocity: u8,
        trigger: ZoneTrigger,
        record_empty_miss: bool,
    ) {
        // Grouped by mic (its rank — the sorted mic names' order) and, within
        // a mic, in zone order: what a `BTreeMap` keyed by the mic string
        // gave, without building one per note. The sort is stable and the
        // pairs arrive in zone order.
        sort_stable_in_place(&mut pairs, |p| p.0);
        // Single-mic solo: keep only the requested mic's bucket so multi-mic
        // zone sets (CSS ships Main + Mix in one set, no `mics` block) don't
        // fold every mic to bus 0 and double. Centralised here so it applies to
        // every trigger path (attack / release / CC / aftertouch / event).
        if let Some(solo) = &self.solo_mic {
            let names = &self.mic_rank_names;
            pairs.retain(|(r, _)| names[*r as usize].eq_ignore_ascii_case(solo));
        }
        let mut idx = std::mem::take(&mut self.zoned_idx);
        let mut groups = std::mem::take(&mut self.zoned_groups);
        idx.clear();
        groups.clear();
        for (k, &(rank, i)) in pairs.iter().enumerate() {
            idx.push(i as usize);
            match groups.last_mut() {
                Some(g) if g.0 == rank => g.2 = k as u32 + 1,
                _ => groups.push((rank, k as u32, k as u32 + 1)),
            }
        }
        self.zoned_pairs = pairs;
        self.fire_zoned_groups(&idx, &groups, event_note, velocity, trigger, record_empty_miss);
        self.zoned_idx = idx;
        self.zoned_groups = groups;
    }

    /// Fire the grouped zones (see `trigger_zoned_groups`): `idx` every zone
    /// in group order, `groups` each mic's `(rank, start, end)` in it.
    fn fire_zoned_groups(
        &mut self,
        idx: &[usize],
        groups: &[(u16, u32, u32)],
        event_note: Option<u8>,
        velocity: u8,
        trigger: ZoneTrigger,
        record_empty_miss: bool,
    ) {
        if groups.is_empty() {
            if record_empty_miss {
                self.sample_misses.set(self.sample_misses.get().saturating_add(1));
                match event_note {
                    Some(note) => self.record_sample_miss(format_args!("zone note={note} velocity={velocity}")),
                    None => self.record_sample_miss(format_args!("zone note=event velocity={velocity}")),
                }
                tracing::debug!(note = ?event_note, velocity, trigger = ?trigger, "zone miss");
            }
            return;
        }

        let rr_idx = self.zone_rr_counter;
        self.zone_rr_counter = self.zone_rr_counter.wrapping_add(1);
        // Reuse scratch buffers across note-ons: `mem::take` swaps in an empty
        // Vec (no allocation) and we restore the grown buffer afterwards, so
        // these allocate only on the first few note-ons, never steady-state.
        let all_indices = idx;
        // Packed key: trigger discriminant | note (+1, 0 = None) | velocity.
        let rr_key = ((trigger as u8 as u64) << 16) | ((event_note.map_or(0, |n| n as u64 + 1)) << 8) | velocity as u64;
        let last_slot = self.zone_rr_last_slots.get(&rr_key).copied();
        let turn = self.turn;
        // The zones of one strength cover the same velocities.
        let strength = &self.patch.spec.zones[all_indices[0]];
        let strength = strength.vel_min..=strength.vel_max;
        let forced = self.forced_rr.map(|number| {
            move |of: usize| match turn {
                Some(turn) => turn.alternate(of, |other| other == velocity || strength.contains(&other)),
                None => number as usize % of,
            }
        });
        let selected_rr_slot = select_zone_rr_slot(
            &self.patch.spec.zones,
            all_indices,
            rr_idx,
            last_slot,
            &mut self.zone_rr_random_state,
            forced,
            &mut self.rr_slots_scratch,
        );
        // Never grown here, on the audio thread: full, it starts over (the
        // next take of a key may be the one it had last).
        if self.zone_rr_last_slots.len() == RR_SLOTS_KEPT && last_slot.is_none() {
            self.zone_rr_last_slots.clear();
        }
        self.zone_rr_last_slots.insert(rr_key, selected_rr_slot);

        let mut choked_groups = std::mem::take(&mut self.zone_choked_scratch);
        choked_groups.clear();
        for &(_, gs, ge) in groups {
            let indices = &idx[gs as usize..ge as usize];
            let z = &self.patch.spec.zones[select_zone_rr_index_by_slot(&self.patch.spec.zones, indices, selected_rr_slot)];
            for group in z.off_by.iter().filter(|group| !group.is_empty()) {
                push_unique_u64(&mut choked_groups, stable_group_hash(group));
            }
            if !z.choke_group.is_empty() {
                push_unique_u64(&mut choked_groups, stable_group_hash(&z.choke_group));
            }
        }
        // Engine-wide choke: silence the group when this hit is a choking one
        // (mono for hi-hats; only the "Choke" articulation for cymbals).
        if let Some(group) = self.engine_choke_group
            && self.should_engine_choke()
        {
            push_unique_u64(&mut choked_groups, group);
        }
        for &group in &choked_groups {
            self.voices.silence_choke_group(group, self.legato_fade_frames);
        }
        self.zone_choked_scratch = choked_groups;

        let mut capped_groups = std::mem::take(&mut self.zone_capped_scratch);
        capped_groups.clear();
        for &(_, gs, ge) in groups {
            let indices = &idx[gs as usize..ge as usize];
            let z = &self.patch.spec.zones[select_zone_rr_index_by_slot(&self.patch.spec.zones, indices, selected_rr_slot)];
            if z.group_polyphony > 0
                && let Some(group) = zone_choke_group(z)
            {
                push_unique_group_limit(&mut capped_groups, group, z.group_polyphony as usize);
            }
        }
        for &(group, max_voices) in &capped_groups {
            if self.voices.active_choke_group_count(group) >= max_voices {
                self.voices.silence_choke_group(group, self.legato_fade_frames);
            }
        }
        self.zone_capped_scratch = capped_groups;

        for &(rank, gs, ge) in groups {
            let indices = &idx[gs as usize..ge as usize];
            let pick = select_zone_rr_index_by_slot(&self.patch.spec.zones, indices, selected_rr_slot);
            let z = &self.patch.spec.zones[pick];
            // Tag the new voice into the engine-wide choke group (if any) so
            // the next hit can silence it; an explicit zone choke wins.
            let choke_group = zone_choke_group(z).or(self.engine_choke_group);
            // Borrowed for the lookup; copied only to report a miss.
            let Some(data) = self.sample_for(&self.patch.zone_paths[pick]) else {
                let path = self.patch.zone_paths[pick].clone();
                self.cache_misses.set(self.cache_misses.get().saturating_add(1));
                self.record_cache_miss(&path);
                tracing::trace!("zone sample not yet loaded: {}", path.display());
                // Off this thread, so the next hit of it sounds (a pack past
                // the preload's budget never had it).
                self.cache.warm_async(&path);
                continue;
            };

            let note = event_note.unwrap_or(z.root_key);
            // Percussion (and articulation-pinned) engines play at natural
            // pitch — the routed note is a trigger selector, not a transpose.
            // Without this a drum routed to any note other than its zone key
            // would detune (e.g. a tom on note 45 vs root 50 = -5 semitones).
            let semitones = if self.percussion || self.pinned_articulation.is_some() || z.fixed_pitch {
                0.0
            } else {
                note as f64 - z.root_key as f64
            };
            // Same pitch/speed split as spawn_zone_voice_at: transposition →
            // time-preserving shifter; tuning → rate.
            // Resample mode (Spectrasonics sources): the key offset is
            // playback rate, as in Omnisphere; else the time-preserving
            // shifter carries it.
            let (transpose_cents, resample_cents) = if self.resample_transpose {
                (0.0, semitones * 100.0)
            } else {
                (semitones * 100.0, 0.0)
            };
            let rate = 2.0f64.powf(
                (z.tune_cents as f64
                    + self.master_tune_cents()
                    + f64::from(self.piano_key_cents[usize::from(note & 127)])
                    + resample_cents)
                    / 1200.0,
            );
            let vel_gain = self.velocity_sens.map_or(1.0, |s| {
                let v = f32::from(velocity) / 127.0;
                1.0 - s + s * v * v
            });
            let gain = 10.0f32.powf(z.trigger_gain_db(velocity) / 20.0) * vel_gain;
            let mic_index = self.mic_index_for(&self.mic_rank_names[rank as usize]);

            // Percussion plays one-shot: the sample rings to its natural end
            // and note-off never cuts it (a drum is struck, not held). Pitched
            // samplers keep held/zoned semantics unless the zone says one-shot.
            let voice_kind = if trigger == ZoneTrigger::Release {
                VoiceKind::Release
            } else if zone_is_one_shot(z) || self.percussion {
                VoiceKind::Short
            } else {
                VoiceKind::Zoned
            };
            // The layer's release volume; off means no key-up voice at all.
            let gain = if matches!(voice_kind, VoiceKind::Release) {
                if self.release_level <= 0.0 {
                    continue;
                }
                let follow = if self.release_follows_body {
                    self.voices.note_body_ratio(note)
                } else {
                    1.0
                };
                gain * self.release_level * follow
            } else {
                gain
            };
            // Stem class: releases follow the parent articulation; direct
            // triggers are classed by their zone's articulation.
            let artic_class = if matches!(voice_kind, VoiceKind::Release) {
                self.artic_class_for(&self.articulation)
            } else {
                self.artic_class_for(&z.articulation)
            };
            let line = self.cur_line as u8;
            // Unison: spawn N detuned/panned copies (copies == 1 = normal).
            let (copies, det_cents, width) = self.unison;
            let copies = copies.max(1);
            let comp = 1.0 / (copies as f32).sqrt();
            // Harmonia: the voice, then each extra voice at its interval, level
            // and pan (an Omnisphere sample layer's Harmonia).
            let (stack, n_stack) = self.harmonia_stack();
            for &(h_semis, h_level, h_pan) in &stack[..n_stack] {
                for k in 0..copies {
                    let off = if copies == 1 {
                        0.0
                    } else {
                        (k as f32 / (copies - 1) as f32) * 2.0 - 1.0
                    };
                    // Source-vs-output sample-rate compensation (see Voice::with_rate_scale).
                    let sr_scale = data.sample_rate as f64 / self.sample_rate as f64;
                    let h_cents = f64::from(h_semis) * 100.0;
                    let (h_rate, h_shift) = if self.resample_transpose { (h_cents, 0.0) } else { (0.0, h_cents) };
                    let u_rate = rate * 2f64.powf(((off * det_cents * 0.5) as f64 + h_rate) / 1200.0) * sr_scale;
                    let u_pan = (z.pan + off * width + h_pan + self.patch.spec.performance.instrument_pan).clamp(-1.0, 1.0);
                    let mut voice = Voice::with_rate(
                        data.clone(),
                        note,
                        voice_kind.clone(),
                        u_rate,
                        gain * comp * h_level,
                        self.release_frames,
                    )
                    .with_mic_index(mic_index)
                    .with_line(line)
                    .with_artic_class(artic_class)
                    .with_choke_group(choke_group)
                    .with_pan_law(u_pan, self.patch.spec.performance.mono_balance_pan)
                    .with_attack(self.attack_frames)
                    .with_decay(self.decay_frames, self.sustain_level)
                    .with_amp_points(self.amp_points.clone(), self.sample_rate)
                    .with_filter_env(self.new_voice_filter(note))
                    .with_vibrato(self.vibrato)
                    .with_pitch_cents(transpose_cents + h_shift)
                    .with_sample_window(z.sample_start as usize, (z.sample_end > 0).then_some(z.sample_end as usize));
                    if z.playback_mode.eq_ignore_ascii_case("reverse") {
                        voice = voice.reversed();
                    } else if zone_is_alternating_loop(z) {
                        voice = voice.with_alternating_loop(z.loop_start as usize, z.loop_end as usize);
                    } else {
                        voice = voice.with_forward_loop(z.loop_start as usize, z.loop_end as usize);
                    }
                    self.voices.spawn(voice);
                }
            }
        }
    }

    /// Controller `controller` is at `value` already, put there before this
    /// engine heard it: as [`cc`](Self::cc), and nothing sounds of its move
    /// (a pedal's noise).
    pub fn told_cc(&mut self, controller: u8, value: u8) {
        self.told = true;
        self.cc(controller, value);
        self.told = false;
    }

    /// Reset All Controllers, as MIDI's recommended practice has it for what
    /// is played here: the pedal up, expression open (where it was moved), the
    /// wheel centred. The modulation wheel stays: it's the dynamics.
    fn reset_controllers(&mut self) {
        self.cc(64, 0);
        if self.cc_sent[11] {
            self.cc(11, 127);
        }
        self.pitch_bend(8192);
    }

    /// Process a MIDI CC event.
    pub fn cc(&mut self, controller: u8, value: u8) {
        if controller == RESET_ALL_CONTROLLERS {
            self.reset_controllers();
            return;
        }
        self.cc_line(0, controller, value);
        // A fixed controller ignores MIDI on every line, not just line 0
        // (`dynamics.fixed_ccs`; CSB holds CC2 at 126): broadcasting it put a
        // later phrase, allocated to another line, at CC2 0 — its release
        // curves read 0 and the release never played.
        if self.patch.spec.dynamics.fixed_ccs.iter().any(|f| f.cc == controller) {
            return;
        }
        // Live single-channel dispatch: CC1 (dynamics) and CC2 (vibrato) are the
        // one player's mod / expression wheel and govern EVERY mono-legato /
        // auto-divisi line the allocator may place a note on — not just line 0.
        // Without this, a note the live divisi allocator routes to a line ≠ 0
        // renders at that line's STALE CC1 (init default 64), which flattens the
        // entire CC1 dynamic sweep (every SUS-DYN note came out at the cc1=64
        // level regardless of the mod wheel). Document mode addresses CCs by the
        // event's real channel via `cc_line()` and is unaffected.
        if matches!(controller, 1 | 2) {
            for l in 1..MAX_LINES {
                match controller {
                    1 => self.lines[l].cc1 = value,
                    2 => self.lines[l].cc2 = value,
                    _ => {}
                }
                self.set_active_line(l as LineId);
                if controller == 2 {
                    self.next_cc_ramp = Some(ms_to_frames(self.patch.spec.performance.voice_timing.cc2_lag_ms, self.sample_rate));
                }
                self.update_sustain_gains();
            }
            self.set_active_line(0);
        }
    }

    /// Line-addressed CC. CC1 (dynamics) and CC2 (vibrato) are per-line
    /// state — a divisi line's expression rides its own controller lane and
    /// re-levels only that line's held voices. Every other controller
    /// (CC58 articulation/mode, CC64 pedal, CC11 volume, …) is engine-global:
    /// divisi desks of one section share articulation, pedal, and output
    /// level. Document CCs carry their channel; the scheduler resolves it to
    /// a line before calling this.
    pub fn cc_line(&mut self, line: LineId, controller: u8, value: u8) {
        self.players_cc(controller, value);
        // a fixed controller ignores MIDI (`dynamics.fixed_ccs`)
        if self.patch.spec.dynamics.fixed_ccs.iter().any(|f| f.cc == controller) {
            return;
        }
        self.set_active_line(line);
        self.cc_sent[usize::from(controller & 127)] = true;
        let old_value = self.cc_values.get(controller as usize).copied().unwrap_or(0);
        if let Some(slot) = self.cc_values.get_mut(controller as usize) {
            *slot = value;
        }
        // a script copying this controller to another (`performance.mirror_ccs`)
        for i in 0..self.patch.spec.performance.mirror_ccs.len() {
            let m = &self.patch.spec.performance.mirror_ccs[i];
            if m.from == controller {
                let to = usize::from(m.to & 127);
                self.cc_values[to] = value;
                self.cc_sent[to] = true;
            }
        }
        if self.patch.is_zoned() {
            self.trigger_cc_zones(controller, old_value, value);
        }
        // Latched-CC articulation selector (spec `selector uacc`): the
        // selector's CC number is data-configured, so it's matched here
        // rather than in the fixed-CC arms below. Engine-global, like CC58.
        // r[impl signal.sampling.articulation.select]
        if self.latched_cc_selector.as_ref().is_some_and(|sel| sel.cc == controller) {
            self.apply_latched_cc_selector(value);
        }
        match controller {
            1 => {
                self.cc1 = value;
                self.line_mut().cc1 = value;
                // Short-note articulations use CC1 to select sub-type (spiccato/
                // staccato/pizzicato/etc.); sustain articulations use it for dynamics.
                let is_short = self
                    .patch
                    .spec
                    .articulation(&self.articulation)
                    .is_some_and(|a| a.kind == ArticulationKind::Short);
                if is_short {
                    // KSP-confirmed model: CC1 selects the short TYPE via
                    // `short_note_cc1_map` (the reference collapses every short to
                    // the CC1=90 type); VELOCITY selects the dynamic layer at
                    // trigger time. CC1 is never the short DYNAMIC axis.
                    self.apply_cc1_short_select();
                } else {
                    self.update_sustain_gains();
                }
            }
            2 => {
                self.cc2 = value;
                self.line_mut().cc2 = value;
                // CC2 (vibrato crossfade) re-levels over its decoded 1000 ms lag.
                self.next_cc_ramp = Some(ms_to_frames(self.patch.spec.performance.voice_timing.cc2_lag_ms, self.sample_rate));
                self.update_sustain_gains();
            }
            58 => {
                self.cc58 = value;
                self.apply_cc58();
            }
            59 => {
                // CC59: round-robin reset (v1.7). Value is the 0-based starting
                // index. Resets all RR counters so the next short-note passage
                // plays back the same RR sequence every time.
                self.rr.borrow_mut().reset_to(value as usize);
                self.zone_rr_counter = value as usize;
                self.sustain_rr_counter = value as usize;
                self.zone_rr_last_slots.clear();
                self.note_rr = [0; 128];
                self.short_key_rr = [0; 128];
                // Short sequence counters `:= CC59 mod 16`, no-repeat tables 0.
                self.seq_rr_counter.clear();
                self.seq_rr_last.clear();
                self.short_rr_hist = [[u8::MAX; 4]; 128];
                self.seq_rr_base = usize::from(value) % 16;
                // KSP SetRR: the first-note body-variant counter too
                // (`$2ekvq := CC59 mod 18`).
                let n = self.patch.spec.legato_cfg().first_note_variants.len();
                if n > 0 {
                    self.variant_counter = value as usize % n;
                }
            }
            64 => {
                let was_held = self.cc64_held;
                let was_at = std::mem::replace(&mut self.cc64_value, value);
                self.cc64_held = value >= 64;

                // Sustain-pedal articulation swap: some libraries ship a full
                // distinct pedal-down BODY keymap (a different string
                // resonance) that replaces the played articulation while the
                // pedal is held. `find_pedal_pair` returns only genuine
                // full-span bodies — pedal NOISE (`lacrped`) is handled
                // separately below so it never masquerades as the body.
                if !was_held && self.cc64_held {
                    // Only notes whose keys are still down: a note released
                    // before the pedal arrived is already damped.
                    let held: arrayvec::ArrayVec<u8, 128> = self.held_notes.keys().copied().take(128).collect();
                    let restored = self.voices.repedal_held(&|n| held.contains(&n));
                    if restored > 0 {
                        tracing::debug!(restored, "pedal down repedal");
                    }
                    if self.patch.is_zoned() {
                        self.trigger_event_zones(ZoneTrigger::PedalDown, value);
                    }
                    if let Some(pedal_id) = self.find_pedal_pair(&self.articulation) {
                        self.no_pedal_articulation = Some(self.articulation);
                        self.articulation = pedal_id;
                    }
                    // Felt + mechanical pedal-down noise — one-shot ambience
                    // layer, independent of any body swap. No-ops silently
                    // when the pack ships no pedal-noise samples.
                    self.trigger_pedal_noise(true);
                } else if was_held && !self.cc64_held {
                    // One picked by a keyswitch under the pedal stays.
                    if let Some(orig) = self.no_pedal_articulation.take()
                        && self.find_pedal_pair(&orig) == Some(self.articulation)
                    {
                        self.articulation = orig;
                    }
                    if self.patch.is_zoned() {
                        self.trigger_event_zones(ZoneTrigger::PedalUp, value);
                    }
                    // Pedal-up release noise (damper drop + mechanical return).
                    self.trigger_pedal_noise(false);
                }

                // On its way up past the middle: what it let go of on the way
                // is damped as much as it is now.
                if !was_held && value < was_at {
                    self.voices.quicken_pedal_releases(self.pedal_release_length());
                }

                if was_held && !self.cc64_held {
                    let release_frames = self.pedal_release_frames();
                    // Lengths by how long a key was held are the pack's own,
                    // wherever the pedal is.
                    let by_held = !self.own_release
                        && self
                            .patch
                            .spec
                            .articulation(&self.articulation)
                            .is_some_and(|a| !a.release_ms_by_held.is_empty());
                    // Pedal released — release only notes that received note-off
                    // while the pedal was down. Notes still physically held have
                    // no deferred note-off entry and must keep sounding.
                    let notes: arrayvec::ArrayVec<(u8, u8), 128> = self
                        .deferred_note_off_velocities
                        .iter()
                        .map(|(&note, &release_velocity)| (note, release_velocity))
                        .take(128)
                        .collect();
                    tracing::debug!(
                        deferred = notes.len(),
                        still_held = self.held_notes.len().saturating_sub(notes.len()),
                        "pedal up release"
                    );
                    self.deferred_note_off_velocities.clear();
                    // A legato line doesn't fall back to a note whose key is
                    // up; the one it's on ends as at a key-up.
                    let on = self.cur_line;
                    for (note, _) in &notes {
                        self.lines.iter_mut().for_each(|line| line.order.retain(|each| each != note));
                    }
                    for (note, velocity) in notes {
                        let mut ended = false;
                        if self.patch.is_zoned() {
                            // Every line on it: two may play in unison.
                            for line in 0..self.lines.len() {
                                if self.lines[line].note == Some(note) {
                                    self.set_active_line(line);
                                    self.note_off_with_velocity_on_line(note, velocity);
                                    self.set_active_line(on);
                                    ended = true;
                                }
                            }
                        }
                        if ended {
                            if !by_held {
                                self.voices.released_by_pedal(note, self.pedal_release_length());
                            }
                            continue;
                        }
                        self.held_notes.remove(&note);
                        if self.patch.is_zoned() {
                            if self.releases_enabled {
                                let struck = self.note_strike_vel[usize::from(note & 127)];
                                self.trigger_zoned(note, struck, ZoneTrigger::Release, false);
                            }
                            self.spawn_piano_release(note);
                            // As long as the key alone let go of it.
                            let release = self.key_up_frames(note, release_frames);
                            self.voices.note_off_with_release_frames(note, Some(release));
                        } else {
                            self.do_note_off_with_release_frames(note, velocity, release_frames);
                        }
                        if !by_held {
                            self.voices.released_by_pedal(note, self.pedal_release_length());
                        }
                    }
                }
            }
            // CSS "Volume" — master output level (separate from CC1 dynamics).
            11 => {
                self.cc11_volume = value as f32 / 127.0;
                // Nothing sounds that it could step.
                if self.voices.active_count() == 0 {
                    self.cc11_heard = self.cc11_volume;
                }
            }
            // CSS "Portamento Volume" — level of the portamento glide.
            5 => self.cc5_porta_volume = value as f32 / 127.0,
            // All Sound Off (immediate) / All Notes Off (release held) — standard
            // MIDI panic CCs, so they work through the one MIDI dispatch path.
            120 => self.panic(),
            123 => self.all_notes_off(),
            _ => {}
        }
    }

    pub fn channel_aftertouch(&mut self, value: u8) {
        let old_value = self.channel_aftertouch;
        self.channel_aftertouch = value;
        if self.patch.is_zoned() {
            self.trigger_aftertouch_zones(None, old_value, value);
        }
    }

    pub fn poly_aftertouch(&mut self, note: u8, value: u8) {
        let old_value = self.poly_aftertouch.get(note as usize).copied().unwrap_or(0);
        if let Some(slot) = self.poly_aftertouch.get_mut(note as usize) {
            *slot = value;
        }
        if self.patch.is_zoned() {
            self.trigger_aftertouch_zones(Some(note), old_value, value);
        }
    }
}

/// A tempo-synced length's take and speed % at `quarter_us` µs per quarter
/// (MOJO 2's GetDesiredSwellOrCrescLengthMS, GetBestCrescOrSwellNum and
/// the speed, 20249-20328, all in the script's integers).
pub(crate) fn timed_length_take(t: &crate::spec::TimedLengthSpec, quarter_us: u32, beats: i32) -> Option<(usize, i32)> {
    let bpm = 60_000_000 / i64::from(quarter_us.max(1));
    let desired = ((60_000_000 / bpm.max(1)) * i64::from(beats)) as f64 / 1000.0;
    let desired = desired as i64;
    if t.rec_ms.is_empty() || desired <= 0 {
        return None;
    }
    let mut best = 0;
    for (i, &r) in t.rec_ms.iter().enumerate() {
        if (i64::from(r) - desired).abs() <= (i64::from(t.rec_ms[best]) - desired).abs() {
            best = i;
        }
    }
    let pct = |i: usize| (f64::from(t.rec_ms[i]) / desired as f64 * 100.0) as i32;
    if pct(best) < t.min_speed_pct && best + 1 < t.rec_ms.len() {
        best += 1;
    }
    Some((best, pct(best).max(1)))
}

/// `items` sorted by `key`, equal keys kept in their order (as `sort_by_key`),
/// in place: an insertion sort, which needs no buffer (the standard stable
/// sort allocates one past 20 items, on the audio thread here).
fn sort_stable_in_place<T: Copy, K: Ord>(items: &mut [T], key: impl Fn(&T) -> K) {
    for i in 1..items.len() {
        let mut j = i;
        while j > 0 && key(&items[j - 1]) > key(&items[j]) {
            items.swap(j - 1, j);
            j -= 1;
        }
    }
}

#[cfg(test)]
mod timed_tests {
    use super::timed_length_take;
    use crate::spec::TimedLengthSpec;

    fn spec(rec: &[i32], min: i32) -> TimedLengthSpec {
        TimedLengthSpec {
            takes: vec!["L1".into(), "L2".into(), "L3".into()],
            rec_ms: rec.to_vec(),
            min_speed_pct: min,
            beats_cc: 20,
            beats: 4,
        }
    }

    /// The decode's table at 120 BPM (KONTRA's trace): Trumpet swell 4 beats
    /// L2 115 %, Trumpet crescendo 5 beats L2 106 %, Alto swell L1 76 %,
    /// Alto crescendo 7 beats L3 153 % (L2 at 65 % is under 70, bumped).
    #[test]
    fn swell_and_crescendo_takes_at_120() {
        assert_eq!(timed_length_take(&spec(&[769, 2307, 5384], 65), 500_000, 4), Some((1, 115)));
        assert_eq!(timed_length_take(&spec(&[1333, 2666, 5333], 65), 500_000, 5), Some((1, 106)));
        assert_eq!(timed_length_take(&spec(&[1538, 3076, 6153], 70), 500_000, 4), Some((0, 76)));
        assert_eq!(timed_length_take(&spec(&[769, 2307, 5384], 70), 500_000, 7), Some((2, 153)));
    }
}
