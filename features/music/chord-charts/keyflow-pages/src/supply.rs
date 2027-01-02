//! What an app supplies when its library isn't a folder on a disk (the web's
//! is an account's songs on Drive): how a song listed but not read is read,
//! where a new chart goes, and what Home says about the library. An app that
//! supplies none keeps the desktop's behaviour: every chart read when
//! listed, a new chart beside the open one.

use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;

use annotations::Annotations;

use crate::state::Entry;

/// What the app gives the window besides the charts themselves.
#[derive(Clone, Default, PartialEq)]
pub struct Supply {
    /// Reads a song that was listed but not read (`Entry::unread`).
    pub read: Option<Reader>,
    /// Makes the chart a New chart opens, and says where it's kept.
    pub place: Option<Placer>,
    /// What Home says of the library, above it.
    pub banner: Option<Banner>,
    /// More to press beside the banner's own button, quieter than it (Sign out).
    pub also: Vec<Offer>,
    /// An account's songs, listed on Home under a name of their own, below
    /// this device's charts; none: Home has one list.
    pub shelf: Option<Shelf>,
    /// Keeps a chart brought in from a file ([`crate::import`]) in the library.
    pub take: Option<Taker>,
    /// Picks the files Import brings in, where the page's own file input
    /// can't (a phone's app): they come back to [`crate::state::Keyflow::import_read`].
    pub pick: Option<Picker>,
    /// The system's own paste button, laid over the page's dialog where only
    /// that may read the clipboard unasked (iOS): what it's pressed with
    /// comes to [`crate::state::Keyflow::brought`].
    pub paste_button: Option<PasteButton>,
    /// Puts words on the clipboard where the page itself can't (iOS); none: the page does.
    pub copy: Option<Copier>,
    /// Charts aren't shared with other programs here (a phone's app): Home doesn't speak of editing together.
    pub alone: bool,
    /// Why Import can't keep a chart here, when it can't: said instead of
    /// opening the file picker (nobody is signed in, so there's no account to keep it in).
    pub import_blocked: Option<String>,
    /// The window opens on Home even when it has charts it could open (the
    /// examples shown to someone not signed in: Home is where Sign in is).
    pub home_first: bool,
    /// The window opens on a new chart, over whatever it would open on
    /// (the landing page's Open the editor).
    pub new_first: bool,
    /// The window opens on the library's first chart, read then, on a phone
    /// too (the one chart a link is for).
    pub open_first: bool,
    /// Prints the chart and saves it as a file ([`crate::handout`]); none:
    /// the window doesn't offer to.
    pub hand_out: Option<crate::handout::HandsOut>,
    /// Keeps the person's own marks over each chart; none: they last as long as the window.
    pub marks: Option<MarksKept>,
    /// Remembers what this person chose, on this device; none: it lasts as long as the window.
    pub memory: Option<Memory>,
    /// Whose the songs of an account are, as long as one is open: a song's
    /// place is the same in every account. None: every chart is this device's.
    pub whose: Option<String>,
    /// The folder a new chart is kept in when no chart is open or listed to
    /// keep it beside (the desktop's own, opened with nothing named).
    pub folder: Option<std::path::PathBuf>,
    /// What the MIDI keyboards play ([`crate::keyboard_in`]); none: notes
    /// are entered with the computer's keys and the mouse alone.
    pub keyboard: Option<crate::keyboard_in::MidiKeys>,
    /// The setlists ([`crate::setlists`]); none: the window has no page of them.
    pub sets: Option<crate::setlists::Setlists>,
    /// An account's setlists, on the same page as `sets`, one or the other shown.
    pub account_sets: Option<crate::setlists::AccountSets>,
    /// Shares the open chart by a link ([`crate::sharing`]); none: the window doesn't offer to.
    pub sharing: Option<crate::sharing::Sharing>,
    /// What is on this device and could be the account's: moved when the
    /// person says so. None: nobody is signed in, or there is nothing.
    pub made_here: Option<crate::made_here::MadeHere>,
}

/// A person's own choices, kept on their device (the app's).
pub trait Remembers {
    fn get(&self, what: &str) -> Option<String>;
    fn set(&self, what: &str, value: &str);
    /// What this window had, before its page was loaded again; none where a
    /// window doesn't outlast what it shows.
    fn get_here(&self, what: &str) -> Option<String> {
        let _ = what;
        None
    }
    /// Kept as long as this window is.
    fn set_here(&self, what: &str, value: &str) {
        let _ = (what, value);
    }
}

/// What remembers them: equal to itself only.
#[derive(Clone)]
pub struct Memory(pub Rc<dyn Remembers>);

impl PartialEq for Memory {
    fn eq(&self, other: &Memory) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// The marks kept, or why they couldn't be.
pub type Keeping = Pin<Box<dyn Future<Output = Result<Annotations, String>>>>;

/// Brings a person's marks on the chart from a place together with those
/// kept of it, keeps the two, and answers them. No marks: only reads.
pub type KeepsMarks = dyn Fn(&str, Annotations) -> Keeping;

/// Keeps a person's own marks over the charts (the app's).
#[derive(Clone)]
pub struct MarksKept(pub Rc<KeepsMarks>);

impl PartialEq for MarksKept {
    fn eq(&self, other: &MarksKept) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// The song read: the entry again with its chart in it, or why it can't be.
pub type Reading = Pin<Box<dyn Future<Output = Result<Entry, String>>>>;

/// What reads a listed song (the app's).
pub type Reads = dyn Fn(&Entry) -> Reading;

/// Reads a listed song when it's opened.
#[derive(Clone)]
pub struct Reader(pub Rc<Reads>);

impl PartialEq for Reader {
    fn eq(&self, other: &Reader) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// Shows the system's file picker (the app's).
#[derive(Clone)]
pub struct Picker(pub Rc<dyn Fn()>);

impl PartialEq for Picker {
    fn eq(&self, other: &Picker) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// Shows the system's paste button over this rectangle of the page (left, top,
/// width and height, logical px), or takes it away (the app's).
#[derive(Clone)]
pub struct PasteButton(pub Rc<dyn Fn(Option<[f64; 4]>)>);

impl PartialEq for PasteButton {
    fn eq(&self, other: &PasteButton) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// Puts words on the system's clipboard, and says whether they are there (the app's).
#[derive(Clone)]
pub struct Copier(pub Rc<dyn Fn(&str) -> bool>);

impl PartialEq for Copier {
    fn eq(&self, other: &Copier) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// What makes a new chart, given the library as it is and what it's to be
/// called: its entry, numbered when a chart of the library has that name, and
/// where it's kept. Refused: why.
pub type Places = dyn Fn(&[Entry], &str) -> Result<Entry, String>;

/// Decides where a new chart goes (the app's).
#[derive(Clone)]
pub struct Placer(pub Rc<Places>);

impl PartialEq for Placer {
    fn eq(&self, other: &Placer) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// A chart read from a file: what the app is asked to keep as a song.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Brought {
    /// What the song is called: the chart's own title, else the file's name.
    pub title: String,
    /// The chart as Keyflow text.
    pub text: String,
}

/// A chart the app kept: its entry (named by a name nothing had), and how it
/// changed the chart in being kept (nothing: it is as written).
#[derive(Debug, Clone, PartialEq)]
pub struct Taken {
    pub entry: Entry,
    /// What the song doesn't hold of the chart.
    pub lost: Vec<String>,
    /// How the song writes the chart that isn't how it was written.
    pub notes: Vec<String>,
}

/// What keeps a chart brought in, given the library as it is. Refused: why.
pub type Takes = dyn Fn(&[Entry], &Brought) -> Result<Taken, String>;

/// Keeps a chart brought in from a file (the app's).
#[derive(Clone)]
pub struct Taker(pub Rc<Takes>);

impl PartialEq for Taker {
    fn eq(&self, other: &Taker) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// A line above Home's library, and the one thing it offers to do.
#[derive(Clone, PartialEq)]
pub struct Banner {
    pub text: String,
    pub offer: Option<Offer>,
}

/// The songs of the library that are an account's, not this device's.
#[derive(Clone)]
pub struct Shelf {
    /// What Home calls them.
    pub name: String,
    /// Whether the chart kept there is one of them.
    pub holds: fn(&str) -> bool,
    /// Moves a chart of this device among them, asked for on its row.
    pub bring: Rc<dyn Fn(&Entry)>,
}

impl PartialEq for Shelf {
    fn eq(&self, other: &Shelf) -> bool {
        self.name == other.name && Rc::ptr_eq(&self.bring, &other.bring)
    }
}

/// A button: its words, and what it does.
#[derive(Clone)]
pub struct Offer {
    pub label: String,
    pub press: Rc<dyn Fn()>,
}

impl PartialEq for Offer {
    fn eq(&self, other: &Offer) -> bool {
        self.label == other.label && Rc::ptr_eq(&self.press, &other.press)
    }
}

/// Whether a song is being read to open, or couldn't be.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Opening {
    /// Nothing is being opened.
    #[default]
    Idle,
    /// `title` is being read.
    Reading { title: String },
    /// `title` couldn't be opened, for `why`.
    Failed { title: String, why: String },
}

impl Opening {
    /// What Home says of it, none while idle.
    #[must_use]
    pub fn said(&self) -> Option<String> {
        match self {
            Opening::Idle => None,
            Opening::Reading { title } => Some(format!("Opening {title}…")),
            Opening::Failed { title, why } => Some(format!("Couldn't open {title}: {why}")),
        }
    }
}

/// Where the open chart is on its way to being kept: the app tells the
/// window as it writes, the status line says it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Saving {
    /// Nothing changed yet.
    #[default]
    Idle,
    /// Changed, and being written (or about to be).
    Saving,
    /// Written.
    Saved,
    /// Kept on this device, with nobody signed in: as kept as it gets.
    Here,
    /// [`Saving::Here`], where the browser hasn't agreed not to clear it.
    HereForNow,
    /// Kept on this device until the account can be written, and what that waits for.
    Waiting(String),
    /// Written, with a change made elsewhere meanwhile merged into it.
    Merged,
    /// Changed elsewhere first, and overlapping: this version is kept as the
    /// song called this, and the original is as it was left.
    KeptAs(String),
    /// Not written, and why: the change is only in this page.
    Failed(String),
}

impl Saving {
    /// The words for the status line, none when nothing changed.
    #[must_use]
    pub fn said(&self) -> Option<String> {
        match self {
            Saving::Idle => None,
            Saving::Saving => Some("Saving…".to_owned()),
            Saving::Saved => Some("Saved".to_owned()),
            Saving::Here => Some("Kept on this device".to_owned()),
            Saving::HereForNow => Some("Kept on this device for now: this browser may clear it".to_owned()),
            Saving::Waiting(why) => Some(why.clone()),
            Saving::Merged => Some("Saved, with a change made elsewhere merged in".to_owned()),
            Saving::KeptAs(title) => Some(format!(
                "Changed elsewhere first: your version is kept as “{title}”, the original is as it was left"
            )),
            Saving::Failed(why) => Some(format!("Not saved: {why}")),
        }
    }

    /// Whether the open chart has changes that aren't kept anywhere: what
    /// leaving the page should warn about.
    #[must_use]
    pub fn unsaved(&self) -> bool {
        matches!(self, Saving::Saving | Saving::Failed(_))
    }
}
