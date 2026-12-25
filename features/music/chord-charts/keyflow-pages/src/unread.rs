//! Text typed in a song's chart that doesn't read yet, remembered on the
//! device: the song can't hold it, so without this it was gone with its tab
//! or its window, and everything typed after it too.

use dioxus::prelude::*;

use crate::chart::OpenChart;
use crate::state::Keyflow;

/// What was typed and isn't the song's, and the song's text it was typed over.
#[derive(Debug, PartialEq, Eq)]
struct Unread {
    had: String,
    typed: String,
}

/// What the text of the chart kept at `from` is remembered under: a name a
/// file can have (FNV-1a, the same in every build).
fn place(from: &str) -> String {
    let hash = from.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("{TEXT}{hash:016x}")
}

/// What every chart's text is remembered under begins so.
const TEXT: &str = "unread-";

/// Whether `what` is remembered of a chart's text, not of the person's choices.
#[must_use]
pub fn is_text(what: &str) -> bool {
    what.starts_with(TEXT)
}

impl Unread {
    /// As it's remembered: whose it is, how long the first text is, the two,
    /// and a mark at the end (what remembers it may trim).
    fn written(&self, from: &str) -> String {
        format!("{from}\n{}\n{}{}.", self.had.len(), self.had, self.typed)
    }

    /// None: nothing remembered, or another chart's.
    fn read(from: &str, kept: &str) -> Option<Unread> {
        let (length, texts) = kept.strip_prefix(from)?.strip_prefix('\n')?.split_once('\n')?;
        let (had, typed) = texts.strip_suffix('.')?.split_at_checked(length.parse().ok()?)?;
        Some(Unread {
            had: had.to_owned(),
            typed: typed.to_owned(),
        })
    }
}

impl Keyflow {
    /// What the chart kept at `from` is remembered as: a song of an account
    /// with whose it is, a file of this device by its path alone.
    fn remembered_as(self, from: &str) -> String {
        let supply = self.supply.peek();
        match supply.as_ref().and_then(|supply| supply.whose.as_ref()) {
            Some(whose) if !std::path::Path::new(from).is_absolute() => format!("{whose} {from}"),
            _ => from.to_owned(),
        }
    }

    /// `chart`'s typed text remembered while the song hasn't taken it, and
    /// forgotten once it has (`was`: it hadn't, a moment ago).
    pub(crate) fn remember_unread(self, chart: &OpenChart, was: bool) {
        let Some(memory) = self.supply.peek().as_ref().and_then(|supply| supply.memory.clone()) else {
            return;
        };
        if chart.from.is_empty() {
            return;
        }
        let whose = self.remembered_as(&chart.from);
        match &chart.untaken {
            Some(had) => {
                let unread = Unread {
                    had: had.clone(),
                    typed: chart.text.clone(),
                };
                memory.0.set(&place(&whose), &unread.written(&whose));
            }
            None if was => memory.0.set(&place(&whose), ""),
            None => {}
        }
    }

    /// The chart just shown given back what was typed in it before and
    /// didn't read, over what its song has now.
    pub(crate) fn take_up_unread(self) {
        let (from, text) = {
            let chart = self.chart.peek();
            if chart.song.is_none() || chart.untaken.is_some() || chart.from.is_empty() {
                return;
            }
            (chart.from.clone(), chart.text.clone())
        };
        let memory = self.supply.peek().as_ref().and_then(|supply| supply.memory.clone());
        let whose = self.remembered_as(&from);
        let kept_as = |whose: &str| Unread::read(whose, &memory.as_ref()?.0.get(&place(whose))?);
        // Kept before it was with whose it is: theirs when the song is the one it was typed over.
        let unnamed = || kept_as(&from).filter(|unread| unread.had == text);
        let Some(Unread { had, typed }) = kept_as(&whose).or_else(unnamed) else {
            return;
        };
        if let Some(memory) = memory.as_ref().filter(|_| whose != from) {
            memory.0.set(&place(&from), "");
        }
        self.change_as(true, |chart| chart.type_text(crate::live::rebase(&had, &typed, &text)));
        self.text_follows();
        self.remember_unread(&self.chart.peek().clone(), true);
    }

    /// What was typed in the chart kept at `from` that its song hasn't taken,
    /// as its whole text.
    #[must_use]
    pub fn typed_unread(self, from: &str) -> Option<String> {
        let memory = self.supply.peek().as_ref().and_then(|supply| supply.memory.clone())?;
        let whose = self.remembered_as(from);
        Some(Unread::read(&whose, &memory.0.get(&place(&whose))?)?.typed)
    }

    /// Nothing is remembered of the chart kept at `from` any more.
    pub fn forget_typed(self, from: &str) {
        let memory = self.supply.peek().as_ref().and_then(|supply| supply.memory.clone());
        let at = place(&self.remembered_as(from));
        if let Some(memory) = memory.filter(|memory| memory.0.get(&at).is_some_and(|kept| !kept.is_empty())) {
            memory.0.set(&at, "");
        }
    }

    /// What's remembered of the chart at `from` is of the one at `to` from now on.
    pub(crate) fn carry_unread(self, from: &str, to: &str) {
        let Some(memory) = self.supply.peek().as_ref().and_then(|supply| supply.memory.clone()) else {
            return;
        };
        let (from, to) = (&self.remembered_as(from), &self.remembered_as(to));
        if let Some(unread) = memory.0.get(&place(from)).and_then(|kept| Unread::read(from, &kept)) {
            memory.0.set(&place(to), &unread.written(to));
            memory.0.set(&place(from), "");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::collections::BTreeMap;
    use std::rc::Rc;

    use dioxus::prelude::*;
    use headless_window::Headless;

    use super::{Unread, place};
    use crate::state::{Entry, Keyflow};
    use crate::supply::{Memory, Remembers, Supply};
    use crate::window::KeyflowWindow;

    const FROM: &str = "/no-such-folder-keyflow/Steady.session";

    #[derive(Default)]
    struct Device(RefCell<BTreeMap<String, String>>);

    impl Remembers for Device {
        fn get(&self, what: &str) -> Option<String> {
            Some(self.0.borrow().get(what)?.trim().to_owned())
        }
        fn set(&self, what: &str, value: &str) {
            self.0.borrow_mut().insert(what.to_owned(), value.to_owned());
        }
    }

    thread_local! {
        static OPENED: Cell<Option<Keyflow>> = const { Cell::new(None) };
        static DEVICE: Rc<Device> = Rc::default();
    }

    #[component]
    fn Root() -> Element {
        let entry = Entry {
            title: "Steady".into(),
            from: FROM.into(),
            text: String::new(),
            song: Some(Box::new(crate::tests::song())),
            snippet: false,
            unread: false,
        };
        let supply = use_hook(|| Supply {
            memory: Some(Memory(DEVICE.with(Rc::clone))),
            ..Supply::default()
        });
        rsx! { KeyflowWindow { title: "Keyflow", library: vec![entry.clone()], open: Some(entry), supply: Some(supply), ready: move |keyflow| OPENED.with(|opened| opened.set(Some(keyflow))) } }
    }

    fn window() -> (Headless, Keyflow) {
        let mut window = Headless::new(VirtualDom::new(Root), (1440, 900), 0.0);
        window.settle(10.0);
        (window, OPENED.with(Cell::get).expect("the window told its state"))
    }

    /// A window closed on a line that doesn't read, with a chord changed
    /// after it: the next has both, on the page's text and in the panel's.
    #[test]
    fn text_that_doesnt_read_is_there_in_the_next_window_until_it_is_mended() {
        let (mut first, keyflow) = window();
        let (had, typed) = first.in_runtime(|| {
            let had = keyflow.chart.peek().text.clone();
            let typed = format!("{}\nCH 2 {{\n", had.replacen("Em", "Em7", 1));
            assert_ne!(typed, format!("{had}\nCH 2 {{\n"), "a chord changed too");
            keyflow.change_as(true, |chart| chart.type_text(typed.clone()));
            assert!(keyflow.chart.peek().untaken.is_some(), "it doesn't read");
            (had, typed)
        });
        drop(first);

        let (mut next, keyflow) = window();
        next.in_runtime(|| {
            assert_eq!(keyflow.chart.peek().text, typed);
            assert_eq!(keyflow.editor.peek().doc.to_string(), typed);
            assert_eq!(keyflow.chart.peek().untaken.as_deref(), Some(had.as_str()));
            // Mended: the song's, and nothing is remembered.
            keyflow.change_as(true, |chart| chart.type_text(typed.replace("\nCH 2 {\n", "")));
            assert!(keyflow.chart.peek().untaken.is_none());
        });
        assert_eq!(DEVICE.with(|device| device.get(&place(FROM))).as_deref(), Some(""));
    }

    /// Two people's songs of one name are at one place: what one typed isn't
    /// the other's to see. A chart of the device is whose device it is.
    #[test]
    fn a_song_of_an_account_is_remembered_with_whose_it_is() {
        let (mut window, keyflow) = window();
        window.in_runtime(|| {
            let song = "Studio/Songs/Steady/Steady.session";
            let as_whom = |whose: Option<&str>, from: &str| {
                let mut supply = keyflow.supply;
                supply.write().as_mut().expect("supplied").whose = whose.map(str::to_owned);
                keyflow.remembered_as(from)
            };
            assert_ne!(as_whom(Some("band/ann"), song), as_whom(Some("band/bob"), song));
            assert_eq!(as_whom(Some("band/ann"), FROM), as_whom(None, FROM));
        });
    }

    #[test]
    fn what_is_remembered_reads_back_and_only_as_its_own_charts() {
        let unread = Unread {
            had: "Mi título\nC\n".to_owned(),
            typed: "Mi título\nC {\n\n".to_owned(),
        };
        let kept = unread.written(FROM);
        assert_eq!(Unread::read(FROM, kept.trim()), Some(unread));
        assert_eq!(Unread::read("/another.session", &kept), None);
        assert_eq!(Unread::read(FROM, ""), None);
    }
}
