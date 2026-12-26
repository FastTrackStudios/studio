//! The monitor follows edits immediately. A single worker catches the
//! print up to the newest revision, discarding superseded measurements.
use super::*;

impl State {
    pub(super) fn preview(&self, cue: &mut Cue) -> Result<Option<f64>, String> {
        let mut matched = None;
        if let Some((_, start)) = &cue.isolated
            && let Some(t) = cue.audio.tracks.iter().find(|t| t.start == *start)
            && let Some(song) = self.cache.iter().find(|s| s.stats.entry == t.stats.entry)
            && let Some((other, lu)) = &song.alternate
            && *lu > render::SILENCE
        {
            let level = t.stats.loudness.integrated_lufs;
            let switching = self
                .pending
                .iter()
                .any(|(id, s)| Some(*id) == t.stats.entry && s.version_b == other.version_b);
            let target = (level + 20. * f64::from(cue.gain).log10()).min(*lu);
            matched = Some(target);
            cue.gain = 10f32.powf(((target - if switching { *lu } else { level }) / 20.) as f32);
        }
        for (i, track) in cue.audio.tracks.iter().enumerate() {
            if track.stats.entry.is_none()
                || cue.at >= track.end
                || cue.end <= track.start
                || (cue.isolated.is_some() && cue.end != track.end)
            {
                continue;
            }
            let Some(song) = self.cache.iter().find(|c| c.stats.entry == track.stats.entry) else {
                continue;
            };
            let pending = self.pending.iter().find(|(id, _)| Some(*id) == track.stats.entry);
            // A seek into an existing print retains the complete filter
            // history. New songs start with their own live processor state.
            if pending.is_none() && (cue.at > track.start || song.stats.chain.is_empty()) {
                continue;
            }
            let mut master = song.master.clone();
            if let Some((_, settings)) = pending {
                master.settings = settings.clone();
                master.guard = 1.;
            }
            let chain = (master.make)(&master.settings)?;
            let mut incoming = 0;
            let mut outgoing = 0;
            if cue.isolated.is_none() {
                if i > 0 {
                    incoming = cue.audio.tracks[i - 1].end.saturating_sub(track.start);
                }
                if let Some(next) = cue.audio.tracks.get(i + 1) {
                    outgoing = track.end.saturating_sub(next.start);
                }
            }
            cue.live.push(Live {
                peaks: [0.; 3],
                start: track.start,
                end: track.end,
                incoming,
                outgoing,
                old: song.samples.clone(),
                gain: master.gain(),
                master,
                chain,
                buffer: [0.; master::BLOCK * 2],
                buffered: 0..0,
                attenuation: if cue.isolated.is_some() {
                    1.
                } else {
                    cue.audio.attenuation.unwrap_or(1.)
                },
            });
        }
        Ok(matched)
    }

    fn playing(&mut self) -> Result<Option<Cue>, String> {
        let (Some(cursor), Some(audio)) = (&self.cursor, &self.prepared) else {
            return Ok(None);
        };
        let at = cursor.position.load(Ordering::Relaxed);
        if at >= cursor.end {
            return Ok(None);
        }
        let Some(&(entry, start)) = cursor.entries.iter().rev().find(|(_, p)| *p <= at) else {
            return Ok(None);
        };
        let mut cue = audio.cue(entry, at - start, cursor.matched || self.report.stale)?;
        if !cursor.matched {
            cue.gain = 1.;
        }
        cue.position = cursor.position.clone();
        cue.trace = self.traces(&cue, entry);
        let target = self.preview(&mut cue)?;
        if cursor.matched {
            self.report.matched_lufs = target.or_else(|| {
                self.report
                    .measured
                    .iter()
                    .find(|m| m.entry == entry)
                    .map(|m| m.loudness.integrated_lufs + 20. * f64::from(cue.gain).log10())
            });
        }
        Ok(Some(cue))
    }
}

impl Album {
    pub fn revise(&self, set: &str, id: u64, settings: Settings) -> bool {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.check();
        if state.report.setlist != set || state.prepared.is_none() || !state.cache.iter().any(|s| s.stats.entry == Some(id)) {
            return false;
        }
        state.pending.retain(|(entry, _)| *entry != id);
        state.pending.push((id, settings));
        state.revision = state.revision.wrapping_add(1);
        self.monitor_changes(&mut state);
        true
    }

    pub(super) fn check_sources(&self, state: &mut State) {
        let revision = state.revision;
        state.check();
        if !state.pending.is_empty() && (!state.report.measuring || revision != state.revision) {
            self.monitor_changes(state);
        }
    }

    fn monitor_changes(&self, state: &mut State) {
        state.report.error = None;
        if let Err(e) = state
            .playing()
            .and_then(|c| if let Some(c) = c { self.send(Some(c)) } else { Ok(()) })
        {
            state.report.error = Some(e);
        }
        if !state.report.measuring {
            state.report.measuring = true;
            let worker = self.clone();
            if let Err(e) = std::thread::Builder::new()
                .name("album-master".into())
                .spawn(move || worker.remeasure())
            {
                state.report.measuring = false;
                state.report.error = Some(e.to_string());
            }
        }
    }

    fn remeasure(&self) {
        loop {
            let (rev, old, mut cache, pending) = {
                let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
                if !state.report.measuring {
                    return;
                }
                let Some(audio) = state.prepared.clone() else {
                    return;
                };
                (state.revision, audio, state.cache.clone(), state.pending.clone())
            };
            let cancelled = || self.state.lock().unwrap_or_else(PoisonError::into_inner).revision != rev;
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<_, String> {
                for (id, settings) in pending {
                    let song = cache.iter_mut().find(|s| s.stats.entry == Some(id)).ok_or("Song removed")?;
                    if settings.version_b != song.master.settings.version_b {
                        song.alternate = Some((song.master.settings.clone(), song.stats.loudness.integrated_lufs));
                    }
                    song.master.settings = settings;
                    song.samples = song.master.print(self.rate, &mut song.stats, cancelled)?;
                    song.stats.reused = true;
                    // Publish this song as soon as its meter is ready.
                    // The programme meter can take longer on a long set.
                    let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
                    if state.revision != rev {
                        return Err("newer edit".into());
                    }
                    if let Some(m) = state.report.measured.iter_mut().find(|m| m.entry == Some(id)) {
                        m.clone_from(&song.stats);
                    }
                }
                if cancelled() {
                    return Err("newer edit".into());
                }
                let mut next = Prepared::default();
                next.audio.try_reserve_exact(old.audio.len()).map_err(|e| e.to_string())?;
                for t in &old.tracks {
                    if cancelled() {
                        return Err("newer edit".into());
                    }
                    if let Some(id) = t.stats.entry {
                        let song = cache.iter().find(|s| s.stats.entry == Some(id)).ok_or("Song removed")?;
                        next.join(song, self.rate, song.spacing)?;
                    } else {
                        next.audio.extend_from_slice(&old.audio[t.start * 2..t.end * 2]);
                        next.tracks.push(Track {
                            start: t.start,
                            end: t.end,
                            stats: t.stats.clone(),
                            original: None,
                        });
                    }
                }
                let meter = next.finish(cancelled)?;
                Ok((next, meter))
            }))
            .unwrap_or_else(|_| Err("Master processor stopped".into()));
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            if state.revision != rev {
                continue;
            }
            state.report.measuring = false;
            state.pending.clear();
            match result {
                Ok((audio, meter)) => {
                    state.report.measured = audio.tracks.iter().map(|t| t.stats.clone()).collect();
                    state.report.album = Some(meter);
                    state.report.error = None;
                    state.cache = cache;
                    state.prepared = Some(Arc::new(audio));
                    state.check();
                }
                Err(why) => state.report.error = Some(why),
            }
            if let Ok(Some(cue)) = state.playing() {
                let _ = self.send(Some(cue));
            }
            return;
        }
    }
}
