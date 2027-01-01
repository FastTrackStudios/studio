//! Charts made or changed with nobody signed in: put away on the device as
//! they change, so a page closed, reloaded or thrown out by a phone loses
//! none. They are listed again by the next page, signed in or not, and are
//! written to a person's Drive only when they say so ([`crate::made_here`]).

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use dioxus::prelude::{ReadableExt as _, WritableExt as _};
use drive_access::device::Device;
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
    /// Each place as this page last read or wrote it: anything else in it is another tab's.
    seen: Rc<RefCell<BTreeMap<String, Vec<u8>>>>,
    /// Where this page's charts go whose place another tab changed, and the number after their names.
    beside: Rc<RefCell<BTreeMap<String, (String, usize)>>>,
    /// Those that went to an account, until they're changed again.
    gone: Rc<RefCell<BTreeSet<String>>>,
}

impl<S: Device> Here<S> {
    pub fn new(device: S) -> Here<S> {
        Here {
            device,
            changed: Rc::default(),
            seen: Rc::default(),
            beside: Rc::default(),
            gone: Rc::default(),
        }
    }

    async fn list(&self) -> Vec<String> {
        let list = self.device.get(LIST).await;
        list.and_then(|json| serde_json::from_slice(&json).ok()).unwrap_or_default()
    }

    /// `chart` put away. Whether it is there now: a browser may refuse
    /// (a private window, a full device), and says so to no one. Another
    /// tab's chart in its place stays, and this goes beside it.
    pub async fn put(&self, chart: &OpenChart) -> bool {
        // Its last change was still on its way here as it went.
        if self.gone.borrow().contains(&chart.from) {
            return true;
        }
        let (from, json) = loop {
            let (from, title) = self.place(&chart.from, &chart.title);
            let Ok(json) = serde_json::to_vec(&(&title, &chart.text)) else {
                return false;
            };
            let there = self.device.get(&format!("{LIST}{from}")).await;
            if there.is_none_or(|there| there == json || self.seen.borrow().get(&from) == Some(&there)) {
                break (from, json);
            }
            let beside = self.free_beside(&chart.from).await;
            self.beside.borrow_mut().insert(chart.from.clone(), beside);
        };
        let key = format!("{LIST}{from}");
        self.device.put(&key, json.clone()).await;
        if self.device.get(&key).await.as_ref() != Some(&json) {
            return false;
        }
        self.seen.borrow_mut().insert(from.clone(), json);
        // A chart that isn't listed is never found again. Another tab may write
        // the list at the same moment, without this one.
        for _ in 0..4 {
            let mut list = self.list().await;
            if list.contains(&from) {
                return true;
            }
            list.push(from.clone());
            let Ok(json) = serde_json::to_vec(&list) else { return false };
            self.device.put(LIST, json).await;
        }
        false
    }

    /// Where the chart this page has at `from` is here, and what `title` is there.
    fn place(&self, from: &str, title: &str) -> (String, String) {
        match self.beside.borrow().get(from) {
            Some((beside, number)) => (beside.clone(), format!("{title} {number}")),
            None => (from.to_owned(), title.to_owned()),
        }
    }

    /// A place beside `from` that nothing is in, and its number.
    async fn free_beside(&self, from: &str) -> (String, usize) {
        let stem = from.strip_suffix(".kf").unwrap_or(from);
        let mut number = 2;
        loop {
            let from = format!("{stem} {number}.kf");
            let is_ours = self.changed.borrow().contains_key(&from);
            if !is_ours && self.device.get(&format!("{LIST}{from}")).await.is_none() {
                return (from, number);
            }
            number += 1;
        }
    }

    /// What `chart` is called here, when it was put beside another tab's.
    fn kept_as(&self, chart: &OpenChart) -> Option<String> {
        let (from, title) = self.place(&chart.from, &chart.title);
        (from != chart.from).then_some(title)
    }

    /// The charts here that don't read, as they are.
    pub async fn unread(&self) -> Vec<(String, Vec<u8>)> {
        let mut found = Vec::new();
        for from in self.list().await {
            let kept = self.device.get(&format!("{LIST}{from}")).await;
            let unread = kept.filter(|json| serde_json::from_slice::<(String, String)>(json).is_err());
            found.extend(unread.map(|json| (from, json)));
        }
        found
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
        self.gone.borrow_mut().remove(&chart.from);
        self.changed.borrow_mut().insert(chart.from.clone(), entry);
    }

    /// What's here, and what this page has that isn't: it couldn't be put
    /// here, or another tab has written in its place since.
    pub async fn all(&self) -> Vec<Entry> {
        let there = self.read().await;
        let seen = self.seen.borrow().clone();
        let mut charts: Vec<Entry> = there.iter().map(|(chart, _)| chart.clone()).collect();
        let changed: Vec<Entry> = self.changed.borrow().values().cloned().collect();
        for mut changed in changed {
            (changed.from, changed.title) = self.place(&changed.from, &changed.title);
            let Some(at) = there.iter().position(|(chart, _)| chart.from == changed.from) else {
                charts.push(changed);
                continue;
            };
            let (chart, json) = &there[at];
            if seen.get(&changed.from) == Some(json) {
                charts[at] = changed;
            } else if chart.text != changed.text {
                let (from, number) = self.free_beside(&changed.from).await;
                changed.title = format!("{} {number}", changed.title);
                changed.from = from;
                charts.push(changed);
            }
        }
        charts
    }

    /// What's here, oldest first: what the page shows of each place, from now on.
    pub async fn charts(&self) -> Vec<Entry> {
        let there = self.read().await;
        let mut seen = self.seen.borrow_mut();
        there
            .into_iter()
            .map(|(chart, json)| {
                seen.insert(chart.from.clone(), json);
                chart
            })
            .collect()
    }

    /// Each chart here that reads, and as it is kept.
    async fn read(&self) -> Vec<(Entry, Vec<u8>)> {
        let mut charts = Vec::new();
        for from in self.list().await {
            let Some(json) = self.device.get(&format!("{LIST}{from}")).await else {
                continue;
            };
            let Ok((title, text)) = serde_json::from_slice(&json) else {
                continue;
            };
            let chart = Entry {
                title,
                from,
                text,
                song: None,
                snippet: false,
                unread: false,
            };
            charts.push((chart, json));
        }
        charts
    }

    /// `chart`, one of [`Here::all`], gone from here: it is in an account.
    /// False: it is something else here by now, and stays.
    pub async fn forget(&self, chart: &Entry) -> bool {
        let as_it_was = |now: &Entry| now.title == chart.title && now.text == chart.text;
        if !self.all().await.iter().any(|now| now.from == chart.from && as_it_was(now)) {
            return false;
        }
        // The page's own name for it, where it was put beside another tab's.
        let here = |from: &String| self.place(from, "").0 == chart.from;
        let ours: Vec<String> = self.changed.borrow().keys().filter(|from| here(from)).cloned().collect();
        for from in &ours {
            self.changed.borrow_mut().remove(from);
        }
        self.gone.borrow_mut().extend(ours);
        self.device.remove(&format!("{LIST}{}", chart.from)).await;
        self.seen.borrow_mut().remove(&chart.from);
        let mut list = self.list().await;
        list.retain(|from| *from != chart.from);
        if let Ok(json) = serde_json::to_vec(&list) {
            self.device.put(LIST, json).await;
        }
        true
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
            let mut beside = None;
            while let Some((_, chart)) = next {
                kept &= here.put(&chart).await;
                beside = here.kept_as(&chart);
                next = waiting.done();
            }
            if !kept {
                saving.set(Saving::Failed(
                    "this browser keeps nothing: save a copy before you sign in or close this page".to_owned(),
                ));
                own.tell(keyflow, &was, How::Nothing);
                return;
            }
            // Until the browser agrees to keep it, it's there for now: it may take its time.
            let how = answer.get().unwrap_or(How::ForNow);
            saving.set(beside.map_or(line(how), Saving::KeptAs));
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
