//! A worker may still borrow the device callback's stack. Leave the entire
//! call intact. Play the document on another device until that block exits.
//! The writer, history, editors and live input belong only to the original.
use crate::{Config, Device, DmxOutput, Engine, Standby};
use project::Project as _;
use std::{
    sync::{
        Arc, Weak,
        atomic::Ordering::{Acquire, Release},
    },
    time::Duration,
};
use transport::{Transport as _, TransportAction, TransportState};

impl super::Watch {
    fn reserve(&mut self, now: u64, recording: bool) -> Option<u64> {
        let incident = self.incident.as_mut()?;
        if recording || self.recovering || incident.attempted || now < self.retry_after || now.saturating_sub(incident.since) < 1500 {
            return None;
        }
        incident.attempted = true;
        self.recovering = true;
        self.retry_after = now.saturating_add(60_000);
        Some(self.blocks)
    }
}

impl Engine {
    // The device keeper can itself be busy reopening a card. The observer
    // holds neither a device lock nor a strong engine handle between ticks.
    pub(crate) fn watch_device(self: &Arc<Self>) {
        use jobs::Jobs as _;
        let Some(clock) = self.sound_clock.clone() else { return };
        let mut watch = self.sound_watch.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if watch.watching {
            return;
        }
        let weak = Arc::downgrade(self);
        watch.watching = std::thread::Builder::new()
            .name("sound observer".into())
            .spawn(move || {
                while let Some(engine) = weak.upgrade() {
                    let (_, last) = clock.progress();
                    let jobs = if clock.now_ms().saturating_sub(last) >= 900 {
                        engine.jobs.list()
                    } else {
                        Vec::new()
                    };
                    if engine.sound_warning(&jobs).is_some() {
                        engine.recover_sound();
                    }
                    drop(engine);
                    std::thread::park_timeout(Duration::from_millis(100));
                }
            })
            .is_ok();
    }

    fn recover_sound(self: &Arc<Self>) {
        let Some(clock) = &self.sound_clock else { return };
        let now = clock.now_ms();
        let Some(blocks) = self
            .sound_watch
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .reserve(now, self.recorder.state().recording())
        else {
            return;
        };
        let weak = Arc::downgrade(self);
        if std::thread::Builder::new()
            .name("sound recovery".into())
            .spawn(move || {
                let Some(engine) = weak.upgrade() else { return };
                let recovery = Recovery {
                    original: weak,
                    blocks,
                    revision: engine.wake.revision.load(Acquire),
                    sent: engine.transport.sent(),
                    number: now,
                };
                let result = recovery.prepare(&engine);
                drop(engine);
                match result {
                    Ok(Some(copy)) => recovery.play(copy),
                    Ok(None) => (),
                    Err(why) => tracing::warn!(target: "studio::audio", %why, "could not start temporary playback"),
                }
                if let Some(engine) = recovery.original.upgrade() {
                    engine
                        .sound_watch
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .recovering = false;
                }
            })
            .is_err()
        {
            self.sound_watch
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .recovering = false;
        }
    }
}

struct Recovery {
    original: Weak<Engine>,
    blocks: u64,
    revision: u64,
    sent: TransportState,
    number: u64,
}

impl Recovery {
    fn unchanged(&self, engine: &Engine) -> bool {
        self.sent.playing
            && !engine.recorder.state().recording()
            && engine.transport.sent() == self.sent
            && engine.wake.revision.load(Acquire) == self.revision
    }

    fn stalled(&self, engine: &Engine) -> bool {
        engine.sound_clock.as_ref().is_some_and(|clock| clock.progress().0 == self.blocks)
    }

    fn prepare(&self, engine: &Engine) -> Result<Option<Engine>, &'static str> {
        if !self.unchanged(engine) || !self.stalled(engine) {
            return Ok(None);
        }
        let choice = match &*engine.device.try_lock().map_err(|_| "device busy")? {
            Device::Offline(_) => return Ok(None),
            Device::SoundCard(card) => Some(card.choice().clone()),
            Device::Null(_) => None,
        };
        let (hosting, built_ins) = {
            let mix = engine.mix.try_lock().map_err(|_| "mix busy")?;
            if mix.elsewhere || mix.following || mix.hearing.is_reference() || mix.compared.on {
                return Ok(None);
            }
            (mix.hosting.clone(), mix.built_ins.clone())
        };
        let state = engine.project.state();
        let mut stopped = self.sent;
        stopped.anchor = self.sent.position_at(engine.transport.now());
        stopped.anchor_clock = 0;
        stopped.locating = None;
        stopped.playing = false;
        let copy = crate::start_output(
            Config {
                transport: Some(stopped),
                inputs: 0,
                dmx: DmxOutput::Off,
                keep_beside_media: false,
                waits_for_card: false,
                on_audio_thread: None,
                tape_frames: 0,
                buffer_guard: None,
                ..engine.config
            },
            hosting,
            built_ins,
            None,
            Some(Standby {
                project: engine.project.clone(),
                resident: engine.resident.clone(),
                monitor: engine.monitor_pair.clone(),
                choice,
                outgoing: engine.outgoing.clone(),
                source: engine.sound_source.clone(),
                number: self.number,
            }),
        )
        .map_err(|_| "output unavailable")?;
        copy.media_moves(&engine.media_folder_now());
        // Follow the already-built state directly. Replaying every document
        // action would create a second undo history on the way back to sound.
        {
            let mut mix = copy.mix.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            // As when opening in the window, start with just the clips
            // under the playhead and the next two seconds.
            mix.opening_at = Some(stopped.rate.seconds(stopped.anchor).0);
            mix.follow(&state);
        }
        Ok(Some(copy))
    }

    fn play(&self, mut copy: Engine) {
        // Restore the original even when control-side preparation unwinds.
        struct Restore<'a>(&'a std::sync::atomic::AtomicU64);
        impl Drop for Restore<'_> {
            fn drop(&mut self) {
                self.0.store(0, Release);
            }
        }
        let restore = Restore(&copy.sound_source);
        self.until_return(&copy);
        drop(restore);
        // The replacement may itself take time to return. The original is
        // audible again before we wait, and its device is never closed.
        match copy.device.get_mut().unwrap_or_else(std::sync::PoisonError::into_inner) {
            Device::SoundCard(card) => {
                if card.rest().is_err() {
                    // We cannot prove the callback has relinquished its instances.
                    return;
                }
            }
            Device::Null(null) => null.stop(),
            Device::Offline(_) => (),
        }
        copy.release_plugins();
    }

    fn until_return(&self, copy: &Engine) {
        let Some(engine) = self.original.upgrade() else { return };
        if !self.unchanged(&engine) || !self.stalled(&engine) {
            return;
        }
        engine.sound_source.store(self.number, Release);
        if copy.transport.execute(TransportAction::Play).is_err() {
            return;
        }
        {
            let mut watch = engine.sound_watch.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(event) = &mut watch.incident {
                event.line = event.line.replace("Sound is standing still", "Playing on a temporary engine");
            }
        }
        drop(engine);
        let mut more = true;
        while let Some(engine) = self.original.upgrade() {
            if !self.unchanged(&engine) {
                let mut watch = engine.sound_watch.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if let Some(event) = &mut watch.incident {
                    event.line = event.line.replace("Playing on a temporary engine", "Sound is standing still");
                }
                break;
            }
            if !self.stalled(&engine) {
                let seconds = copy.playhead();
                if engine.transport.execute(TransportAction::SeekNow { seconds }).is_ok() {
                    // Keep the stale block and the locate out of the output.
                    let before = engine.transport.now();
                    for _ in 0..50 {
                        if engine.transport.now() > before {
                            break;
                        }
                        std::thread::park_timeout(Duration::from_millis(1));
                    }
                }
                break;
            }
            drop(engine);
            if more && let Ok(mut mix) = copy.mix.try_lock() {
                more = mix.next_audio();
                continue;
            }
            std::thread::park_timeout(Duration::from_millis(10));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Incident, Watch};

    #[test]
    fn sound_recovery_respects_recording_deadline_and_cooldown() {
        let incident = || Incident {
            line: String::new(),
            attempted: false,
            claims: Vec::new(),
            unwoken: Vec::new(),
            callback_since: None,
            load: None,
            since: 100,
        };
        let mut watch = Watch {
            incident: Some(incident()),
            blocks: 45,
            ..Watch::default()
        };
        assert_eq!(watch.reserve(1599, false), None);
        assert_eq!(watch.reserve(1600, true), None);
        assert_eq!(watch.reserve(1600, false), Some(45));
        watch.recovering = false;
        assert_eq!(watch.reserve(63_000, false), None);
        watch.incident = Some(incident());
        assert_eq!(watch.reserve(61_599, false), None);
        assert_eq!(watch.reserve(61_600, false), Some(45));
    }
}
