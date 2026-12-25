//! An open chart's document in this page: a copy of its own with no one to
//! share it with yet, so an edit is the document's action and undo is the
//! document's, as on a computer.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use architect::Traced;
use keyflow_pages::live::Live;
use keyflow_pages::state::Entry;
use project::{Project as _, ProjectAction};
use project_document::ProjectDocument;

/// This page's person and device: alone on its document.
const ME: session::Author = session::Author {
    person: session::PersonId(1),
    device: session::DeviceId(1),
};

/// `entry`'s document, holding what was read from its file. None: it
/// doesn't read as one (edited without undo, said in the log).
#[must_use]
pub fn live(entry: &Entry) -> Option<Live> {
    held(entry).map(|(live, _)| live)
}

/// [`live`], and the document itself: what another copy is joined to.
pub(crate) fn held(entry: &Entry) -> Option<(Live, Arc<Traced<ProjectDocument>>)> {
    let document = Arc::new(Traced(ProjectDocument::new(ME.peer())));
    let changes = Arc::new(AtomicU64::new(0));
    let counted = changes.clone();
    document.0.on_change(move |_| {
        counted.fetch_add(1, Ordering::AcqRel);
    });
    // Made on a copy of its own and taken in: the chart as it opened is no
    // one's step to undo.
    let opened = ProjectDocument::new(ME.peer() ^ 0x5EED);
    let seed = match seed(entry) {
        Ok(seed) => seed,
        Err(why) => {
            tracing::warn!(keyflow.chart = %entry.title, %why, "keyflow: the song has no document");
            return None;
        }
    };
    match opened.execute_all(&seed) {
        Ok(change) => document.0.import_all(&[change]),
        Err(why) => {
            tracing::warn!(keyflow.chart = %entry.title, %why, "keyflow: the chart has no document");
            return None;
        }
    };
    // What's edited is what's saved: a document that doesn't hold the whole
    // song is no document of it (the song is then edited as it was read).
    if let Some(song) = &entry.song
        && session_text::to_text(&document.latest().project) != session_text::to_text(song)
    {
        tracing::warn!(keyflow.chart = %entry.title, "keyflow: the document doesn't hold the whole song");
        return None;
    }
    let me = session_host::Me {
        author: ME,
        name: "You".to_owned(),
        role: session::Role::Member,
        device: session::DeviceKind::Desktop,
    };
    let host = session_host::Host::new(document.clone(), ME.peer(), Some(me), now_ms());
    let live = Live {
        project: document.clone(),
        host: Arc::new(host),
        me: ME,
        changes,
        clock: Arc::new(now_ms),
        keeper: keyflow_pages::live::Keeper::default(),
        open_already: false,
        keep: Arc::new(()),
    };
    Some((live, document))
}

/// What `entry`'s file says, as the actions that make it.
fn seed(entry: &Entry) -> Result<Vec<ProjectAction>, session_text::TextError> {
    match &entry.song {
        Some(song) => session_text::import(&session_text::to_text(song), &project::ProjectState::default()),
        None if entry.text.trim().is_empty() => Ok(Vec::new()),
        None => Ok(vec![ProjectAction::SongChart(song_chart::SongChartAction::SetChart {
            text: entry.text.clone(),
        })]),
    }
}

/// Milliseconds since 1970.
fn now_ms() -> f64 {
    web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map_or(0.0, |since| since.as_secs_f64() * 1000.0)
}
