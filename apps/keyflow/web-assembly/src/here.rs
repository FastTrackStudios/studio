//! Charts made or changed with nobody signed in: put away on the device as
//! they change, so a page closed, reloaded or thrown out by a phone loses
//! none. They are listed again by the next page, signed in or not, and are
//! never written to anyone's Drive.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

use dioxus::prelude::{ReadableExt as _, WritableExt as _};
use kept_drive_access::Device;
use keyflow_drive::Debounce;
use keyflow_pages::chart::OpenChart;
use keyflow_pages::state::{Entry, Keyflow};
use keyflow_pages::supply::Saving;

use crate::own::{How, Own};

/// How long after the last change a chart is put away.
const KEEP_AFTER_MS: u32 = 300;
/// The key of the list of what's here: a device isn't asked what it has.
const LIST: &str = "here/";

/// The charts of this device `S`, no account's.
#[derive(Clone)]
pub struct Here<S> {
    device: S,
    /// What was changed while this page is open: there whether the device took it or not.
    changed: Rc<RefCell<BTreeMap<String, Entry>>>,
}

impl<S: Device> Here<S> {
    pub fn new(device: S) -> Here<S> {
        Here {
            device,
            changed: Rc::default(),
        }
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

    /// `chart` as this page has it now, wherever it can be put.
    pub fn had(&self, chart: &OpenChart) {
        let entry = Entry {
            title: chart.title.clone(),
            from: chart.from.clone(),
            text: chart.text.clone(),
            song: None,
            snippet: false,
            unread: false,
        };
        self.changed.borrow_mut().insert(chart.from.clone(), entry);
    }

    /// What's here, and what this page has that couldn't be put here.
    pub async fn all(&self) -> Vec<Entry> {
        let mut charts = self.charts().await;
        for (from, changed) in &*self.changed.borrow() {
            match charts.iter_mut().find(|chart| chart.from == *from) {
                Some(chart) => *chart = changed.clone(),
                None => charts.push(changed.clone()),
            }
        }
        charts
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

/// A window's way of keeping its charts here: told each change. `own` says
/// how well, on Home after what it said before (`was`), and beside the chart.
pub fn keeps<S: Device + Clone + 'static>(here: Here<S>, own: Own, was: String, keyflow: Keyflow) -> impl Fn(OpenChart) {
    let waiting = Rc::new(Debounce::<OpenChart>::default());
    // How the browser answered, once it has.
    let answer = Rc::new(Cell::new(None::<How>));
    move |chart: OpenChart| {
        let mut saving = keyflow.saving;
        saving.set(Saving::Saving);
        here.had(&chart);
        let (own, was, answer) = (own.clone(), was.clone(), answer.clone());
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
            if !kept {
                saving.set(Saving::Failed(
                    "this browser keeps nothing: save a copy, or sign in, before you close this page".to_owned(),
                ));
                own.tell(keyflow, &was, How::Nothing);
                return;
            }
            // Until the browser agrees to keep it, it's there for now: it may take its time.
            let how = answer.get().unwrap_or(How::ForNow);
            saving.set(line(how));
            own.tell(keyflow, &was, how);
            if answer.get().is_none() {
                let how = own.how().await;
                answer.set(Some(how));
                if *saving.peek() == Saving::HereForNow {
                    saving.set(line(how));
                }
                own.tell(keyflow, &was, how);
            }
        });
    }
}

/// What the chart's line says of it.
fn line(how: How) -> Saving {
    match how {
        How::Lasts => Saving::Here,
        How::ForNow | How::Nothing => Saving::HereForNow,
    }
}
