//! The snapshot a large history gets the first time it's opened without one,
//! so the next opening reads that alone.
//!
//! Only opening asks for it: no edit is in it that the history file lacks.
//! So nobody waits for it: it's made from the updates as they were read, on
//! a thread of its own once the song is open, and written by the writer's
//! thread, queued by the next edit or look at how the writing goes
//! ([`Writer::queue_aside`](crate::writer::Writer::queue_aside)). A song
//! closed before then gets it the next time.

use std::thread::JoinHandle;

use loro_project::LoroProject;

use crate::{Folder, fresh_peer};

/// Where a history's first snapshot is.
#[derive(Default)]
pub(super) enum FirstSnapshot {
    /// It has one, or is too small to want one.
    #[default]
    None,
    /// To take, of these updates: the whole log as it was read.
    Due(Vec<Vec<u8>>),
    /// Being taken.
    #[cfg_attr(not(test), expect(dead_code, reason = "only the tests wait for it"))]
    Taking(JoinHandle<()>),
}

impl Folder {
    /// Take the first snapshot, if one is due.
    pub(super) fn take_first_snapshot(&mut self) {
        let FirstSnapshot::Due(updates) = std::mem::take(&mut self.first_snapshot) else {
            return;
        };
        let aside = self.store.aside();
        let taking = std::thread::Builder::new().name("first snapshot".into()).spawn(move || {
            let snapshot = LoroProject::restore(fresh_peer(), &updates)
                .ok()
                .and_then(|doc| doc.replay_snapshot());
            let Some(snapshot) = snapshot else { return };
            aside.put(move |store| {
                if let Err(error) = store.cache_initial(updates.len() as i64, snapshot) {
                    tracing::warn!(%error, "the song's first snapshot wasn't written: it's taken the next time it's opened");
                }
            });
        });
        match taking {
            Ok(taking) => self.first_snapshot = FirstSnapshot::Taking(taking),
            Err(error) => tracing::warn!(%error, "no thread for the song's first snapshot"),
        }
    }
}

#[cfg(test)]
impl crate::SessionHistory {
    /// The update the history file's snapshot goes up to, once one being
    /// taken is written; 0 with none.
    pub(super) fn first_snapshot_taken(&self) -> i64 {
        let taking = self
            .inner()
            .folder
            .as_mut()
            .map(|folder| std::mem::take(&mut folder.first_snapshot));
        if let Some(FirstSnapshot::Taking(taking)) = taking {
            taking.join().expect("the first snapshot is taken");
        }
        // As the window asks, now and then.
        assert_eq!(self.trouble(), std::task::Poll::Ready(None));
        self.snapshot_in_file()
    }

    /// The update the history file's snapshot goes up to now; 0 with none.
    pub(super) fn snapshot_in_file(&self) -> i64 {
        let inner = self.inner();
        inner
            .folder
            .as_ref()
            .expect("a folder is open")
            .store
            .store()
            .last_snapshot()
            .expect("it reads")
    }
}
