//! Charts made or changed with nobody signed in: put away on the device as
//! they change, so a page closed, reloaded or thrown out by a phone loses
//! none. They are listed again by the next page, signed in or not, and are
//! never written to anyone's Drive.

use std::rc::Rc;

use dioxus::prelude::WritableExt as _;
use kept_drive_access::Device;
use keyflow_drive::Debounce;
use keyflow_pages::chart::OpenChart;
use keyflow_pages::state::{Entry, Keyflow};
use keyflow_pages::supply::Saving;

/// How long after the last change a chart is put away.
const KEEP_AFTER_MS: u32 = 300;
/// The key of the list of what's here: a device isn't asked what it has.
const LIST: &str = "here/";

/// The charts of this device `S`, no account's.
#[derive(Debug, Clone)]
pub struct Here<S> {
    device: S,
}

impl<S: Device> Here<S> {
    pub fn new(device: S) -> Here<S> {
        Here { device }
    }

    async fn list(&self) -> Vec<String> {
        let list = self.device.get(LIST).await;
        list.and_then(|json| serde_json::from_slice(&json).ok()).unwrap_or_default()
    }

    /// `chart` put away. Whether it is there now: a browser may refuse
    /// (a private window, a full device), and says so to no one.
    pub async fn put(&self, chart: &OpenChart) -> bool {
        let key = format!("{LIST}{}", chart.from);
        let Ok(json) = serde_json::to_vec(&(&chart.title, &chart.text)) else {
            return false;
        };
        self.device.put(&key, json.clone()).await;
        if self.device.get(&key).await.as_ref() != Some(&json) {
            return false;
        }
        // A chart that isn't listed is never found again. Another tab may write
        // the list at the same moment, without this one.
        for _ in 0..4 {
            let mut list = self.list().await;
            if list.contains(&chart.from) {
                return true;
            }
            list.push(chart.from.clone());
            let Ok(json) = serde_json::to_vec(&list) else { return false };
            self.device.put(LIST, json).await;
        }
        false
    }

    /// What's here, oldest first.
    pub async fn charts(&self) -> Vec<Entry> {
        let mut charts = Vec::new();
        for from in self.list().await {
            let kept = self.device.get(&format!("{LIST}{from}")).await;
            let Some((title, text)) = kept.and_then(|json| serde_json::from_slice(&json).ok()) else {
                continue;
            };
            charts.push(Entry {
                title,
                from,
                text,
                song: None,
                snippet: false,
                unread: false,
            });
        }
        charts
    }
}

/// `library` with what's `here` in it: a chart changed here in its place, one made here first.
#[must_use]
pub fn joined(library: Vec<Entry>, here: Vec<Entry>) -> Vec<Entry> {
    let (changed, mut made): (Vec<_>, Vec<_>) = here
        .into_iter()
        .partition(|chart| library.iter().any(|entry| entry.from == chart.from));
    made.reverse();
    made.extend(
        library
            .into_iter()
            .map(|entry| changed.iter().find(|chart| chart.from == entry.from).cloned().unwrap_or(entry)),
    );
    made
}

/// A window's way of keeping its charts here: told each change.
pub fn keeps<S: Device + Clone + 'static>(here: Here<S>, keyflow: Keyflow) -> impl Fn(OpenChart) {
    let waiting = Rc::new(Debounce::<OpenChart>::default());
    move |chart: OpenChart| {
        let mut saving = keyflow.saving;
        saving.set(Saving::Saving);
        let ticket = waiting.changed(&chart.from.clone(), chart);
        let (waiting, here) = (waiting.clone(), here.clone());
        dioxus::core::spawn_forever(async move {
            web_page::sleep(KEEP_AFTER_MS).await;
            if !waiting.due(ticket) {
                return;
            }
            // None: one is writing, and takes this when it's done.
            let mut next = waiting.begin();
            if next.is_none() {
                return;
            }
            let mut kept = true;
            while let Some((_, chart)) = next {
                kept &= here.put(&chart).await;
                next = waiting.done();
            }
            saving.set(if kept {
                Saving::Saved
            } else {
                Saving::Failed("this browser keeps nothing: sign in to keep your charts".to_owned())
            });
        });
    }
}
