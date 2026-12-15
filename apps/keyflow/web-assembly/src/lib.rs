//! Keyflow in a browser, wired (`keyflow.fasttrackstudio.app`): the demo
//! set's charts (keyflow's own fixture charts, never anyone's real music)
//! laid out in memory, so the page opens with something to read. The
//! account's setlists (the VPS vault, through fts-auth) come next, and
//! following a Session needs its web gateway: a browser can't open the
//! show link's socket, so a join says so instead of hanging.

use keyflow_pages::KeyflowHost;
use keyflow_pages::model::{Chart, Following, JoinCode, Library, Link, Set, Song};

/// The demo set's id.
pub const DEMO_SET: &str = "demo";

/// Why a browser doesn't follow yet, as Home says it.
pub const NO_GATEWAY: &str = "a browser joins through Session's web gateway, which isn't served yet: use the Keyflow app";

/// Keyflow's host in a browser.
#[derive(Default)]
pub struct Web {
    tried: std::cell::RefCell<Option<JoinCode>>,
}

impl KeyflowHost for Web {
    fn library(&self) -> Library {
        demo()
    }

    fn join(&self, code: &JoinCode) {
        *self.tried.borrow_mut() = Some(code.clone());
    }

    fn leave(&self) {
        *self.tried.borrow_mut() = None;
    }

    fn following(&self) -> Following {
        let link = match &*self.tried.borrow() {
            Some(code) => Link::Failed {
                to: code.address.clone(),
                why: NO_GATEWAY.to_owned(),
            },
            None => Link::Off,
        };
        Following {
            link,
            ..Following::default()
        }
    }
}

/// The demo set: the made-up library's songs, each charted as a song.
#[must_use]
pub fn demo() -> Library {
    let songs = library_bundle::MADE_UP
        .iter()
        .zip(1_u64..)
        .filter_map(|((title, text), entry)| {
            let project = library_bundle::charted(text, title)
                .inspect_err(|why| tracing::warn!(%why, "keyflow: a demo chart doesn't lay out"))
                .ok()?;
            let chart = Chart {
                label: part_charts::MASTER_RHYTHM.to_owned(),
                text: (*text).to_owned(),
                page: chart_editing::page(&project, title),
                tempo: project.tempo.clone(),
            };
            Some(Song {
                entry,
                title: (*title).to_owned(),
                charts: vec![chart],
            })
        })
        .collect();
    Library {
        sets: vec![Set {
            id: DEMO_SET.to_owned(),
            name: library_bundle::MADE_UP_SET.to_owned(),
            when: Some("Demo".to_owned()),
            songs,
        }],
    }
}

#[cfg(test)]
mod tests;
