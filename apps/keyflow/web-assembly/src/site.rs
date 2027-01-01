//! Keyflow's page starting: which charts it opens on. The deploy's
//! `config.json` says where Drive is; signed in, the account's songs; not
//! signed in, the made-up charts, said to be examples, and what was made in
//! this browser ([`crate::here`]); with no Drive here (`?fixture`, or no
//! `config.json`), the examples alone, changes to them not kept.

use std::collections::BTreeSet;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;

use dioxus::prelude::WritableExt as _;
use drive_access::device::Device;
use drive_access::{DocPath, DriveAccess, DriveError, OrgId, ShareLink};
use kept_drive_access::Kept;
use kept_drive_access::browser::Browser;
use keyflow_drive::{Account, Listed};
use keyflow_pages::chart::OpenChart;
use keyflow_pages::state::{Entry, Keyflow};
use keyflow_pages::supply::{Banner, Offer, Saving, Supply};
use web_drive_access::{WebDrive, sign_in};

use crate::here::{self, Here};
use crate::library::{self, Keeper};
use crate::made_here::FromHere;
use crate::own::{OpenSets, Own};
use crate::playback::Resolver;
use crate::rooms::Rooms;
use crate::unwritten::Unwritten;

/// What Home says to somebody not signed in, before they've made anything.
const EXAMPLES: &str = "These are examples. What you make here is kept in this browser only. Sign in to open your own charts.";

/// What the page opens on.
pub enum Start {
    /// The issuer sent the person back and the page is going to where they began.
    GoingBack,
    /// The window, over these charts.
    Ready(Box<Ready>),
}

/// What the window opens with.
#[derive(Clone)]
pub struct Ready {
    pub library: Vec<Entry>,
    pub supply: Supply,
    /// Makes the window's way of keeping a chart, once it has its state.
    pub keeps: Keeps,
    /// Where a recording beside a song is streamed from: its account's Drive.
    /// None with no account: the examples have no recordings.
    pub media: Option<Resolver>,
    /// The setlists, read when they're first looked at: the account's, or
    /// with nobody signed in those kept on this device. None: no Drive here.
    pub sets: Option<crate::sets::Reads>,
    /// The page's own setlists, once they're read, with nobody signed in.
    pub open_sets: OpenSets,
    /// What's in this browser and nowhere else; none with somebody signed in.
    pub own: Option<Own>,
    /// Nobody is signed in: how to.
    pub sign_in: Option<Offer>,
    /// Where the account's open charts are shared; none with nobody signed in.
    pub rooms: Option<Rooms>,
}

impl PartialEq for Ready {
    fn eq(&self, other: &Ready) -> bool {
        self.keeps == other.keeps
            && self.supply == other.supply
            && self.library == other.library
            && self.media == other.media
            && self.sets == other.sets
            && self.sign_in == other.sign_in
            && self.rooms == other.rooms
    }
}

/// How a chart's changes are kept, as the window's state is known: told each change.
pub type Keep = dyn Fn(OpenChart);

/// Makes a [`Keep`] for a window.
#[derive(Clone)]
pub struct Keeps(pub Rc<dyn Fn(Keyflow) -> Rc<Keep>>);

impl PartialEq for Keeps {
    fn eq(&self, other: &Keeps) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// The page's start, for an app served under `base` (`""` on a domain of its
/// own), `home` the address a sign-in returns to when it can't read its own.
pub async fn start(base: &str, home: &str) -> Start {
    let (_, query) = web_page::address();
    let config = if web_page::has_flag(&query, "fixture") {
        None
    } else {
        web_page::config(base).await
    };
    let Some(config) = config else {
        let mut ready = examples(
            "These are examples. This page has no account to open your charts from.",
            None,
            false,
        );
        ready.supply.import_blocked = Some("This page has no account to keep imported charts in".to_owned());
        return Start::Ready(ready);
    };
    if sign_in::is_callback(&config.callback) {
        return match sign_in::finish(&config.callback, home).await {
            Ok(()) => Start::GoingBack,
            Err(why) => Start::Ready(kept_here(examples(&format!("Signing in didn't work: {why}. These are examples."), None, true)).await),
        };
    }
    if let Some(link) = crate::sharing::opened_by(&crate::place::fragment()) {
        return Start::Ready(by_link(&config.drive, link).await);
    }
    // What is read is kept on the device: with no network, the songs it last had.
    let web = WebDrive::new(&config.drive, None);
    let drive = Kept::new(
        web.clone(),
        Browser {
            name: "kept-drive",
            signed_in: sign_in::signed_in,
            work: false,
        },
    );
    let reload = || Offer {
        label: "Try again".to_owned(),
        press: Rc::new(web_page::reload),
    };
    let session = match drive.session().await {
        Ok(session) => session,
        Err(why) => {
            let said = match why {
                DriveError::Unreachable { .. } => {
                    "No connection, and this device has none of your songs yet. These are examples.".to_owned()
                }
                why => format!("Your account can't be reached ({why}). These are examples."),
            };
            return Start::Ready(kept_here(examples(&said, Some(reload()), true)).await);
        }
    };
    if !session.signed_in {
        let (callback, home) = (config.callback.clone(), home.to_owned());
        let offer = session.sign_in.map(|issuer| Offer {
            label: "Sign in".to_owned(),
            press: Rc::new(move || sign_in::begin(&issuer, &callback, &home)),
        });
        let mut ready = kept_here(examples(EXAMPLES, offer.clone(), true)).await;
        ready.sign_in = offer;
        ready.sets = Some(crate::sets::reads_here(drive, unwritten_device(), ready.open_sets.clone()));
        return Start::Ready(ready);
    }
    let Some(org) = session.default.clone().or_else(|| session.orgs.first().cloned()) else {
        return Start::Ready(
            kept_here(examples(
                "You're signed in, but not in an organization yet, so there are no songs to open. These are examples.",
                None,
                true,
            ))
            .await,
        );
    };
    let unwritten = Unwritten::new(unwritten_device(), &org, session.who.as_deref());
    // What was made here before signing in is listed too, and stays here unless the person moves it.
    let here = Here::new(here_device());
    let mut ready = account(drive, web, unwritten, here.clone(), org, session.who).await;
    let charts = here.charts().await;
    if !charts.is_empty() {
        let made: BTreeSet<String> = charts.iter().map(|chart| chart.from.clone()).collect();
        ready.library.extend(charts);
        let was = ready.supply.banner.as_ref().map(|banner| banner.text.clone()).unwrap_or_default();
        let marks_here = crate::marks::kept::<WebDrive, Browser>(marks_device(), None);
        ready.supply.marks = ready
            .supply
            .marks
            .map(|account| crate::marks::apart(made.clone(), account, marks_here));
        ready.keeps = apart(made, ready.keeps, here, was);
    }
    Start::Ready(Box::new(ready))
}

/// The page somebody's link opens; none: the address holds no link that reads.
async fn by_link(drive: &str, link: Option<ShareLink>) -> Box<Ready> {
    use crate::guest::{Opened, open};
    let opened = match &link {
        Some(link) => {
            let web = WebDrive::by_link(drive, link.clone());
            let (asked, over) = (web.clone(), web.clone());
            let org = link.org.clone();
            let meets = async move { asked.meets_guests().await.unwrap_or(false) };
            let rooms = move |account, guest| Rooms::new(over, org, "Guest", account).for_guest(guest);
            open(web, link, meets, rooms).await
        }
        None => Opened::Not {
            why: "This link isn't whole: copy all of it.".to_owned(),
            again: false,
        },
    };
    match opened {
        Opened::Chart(ready) => ready,
        Opened::Not { why, again } => {
            let offer = again.then(|| Offer {
                label: "Try again".to_owned(),
                press: Rc::new(web_page::reload),
            });
            let mut ready = examples(&why, offer, true);
            ready.library.clear();
            ready
        }
    }
}

/// Where what isn't written is put away: a store of its own, that outlasts
/// a sign-in. Sets made with nobody signed in are here too.
fn unwritten_device() -> Browser {
    Browser {
        name: "keyflow-unwritten",
        // What isn't written outlasts a sign-in.
        signed_in: || None,
        work: true,
    }
}

/// Where charts made with nobody signed in are put away: a store of its own, that outlasts a sign-in.
fn here_device() -> Browser {
    Browser {
        name: "keyflow-here",
        signed_in: || None,
        work: true,
    }
}

/// A person's work in this browser and nowhere else; `open`: the setlists the page reads.
fn own_of(here: &Here<Browser>, open: OpenSets, signed_in: bool) -> Own {
    let lasting = || -> Pin<Box<dyn Future<Output = bool>>> { Box::pin(kept_drive_access::browser::lasting()) };
    Own::new(here.clone(), unwritten_device(), open, marks_device(), Rc::new(lasting), signed_in)
}

/// `ready`, its charts kept on this device as they change, with those kept before.
async fn kept_here(mut ready: Box<Ready>) -> Box<Ready> {
    let (here, open) = (Here::new(here_device()), OpenSets::default());
    let charts = here.charts().await;
    // Asked at once when there is something: this browser may clear it.
    let some = !charts.is_empty() || setlist_drive::on_device::left_here(&unwritten_device()).await;
    ready.library = here::joined(ready.library, charts);
    let own = own_of(&here, open.clone(), false);
    // That these are examples goes without saying once there is something else.
    let was = ready.supply.banner.as_ref().map(|banner| banner.text.clone());
    let was = was.filter(|was| was != EXAMPLES).unwrap_or_default();
    ready.own = Some(own.clone());
    ready.open_sets = open;
    ready.keeps = Keeps(Rc::new(move |keyflow: Keyflow| {
        if some {
            own.say(keyflow, &was);
        }
        Rc::new(here::keeps(here.clone(), own.clone(), was.clone(), keyflow))
    }));
    ready
}

/// Changes to the charts `made` here kept here, any other's as `account`
/// keeps them. `was`: what Home says of the account.
fn apart(made: BTreeSet<String>, account: Keeps, here: Here<Browser>, was: String) -> Keeps {
    let own = own_of(&here, OpenSets::default(), true);
    Keeps(Rc::new(move |keyflow: Keyflow| {
        own.say(keyflow, &was);
        let ours = here::keeps(here.clone(), own.clone(), was.clone(), keyflow);
        let (theirs, made) = ((account.0)(keyflow), made.clone());
        Rc::new(move |chart: OpenChart| if made.contains(&chart.from) { ours(chart) } else { theirs(chart) })
    }))
}

/// Where a person's marks are put away: a store of its own, that outlasts a sign-in.
fn marks_device() -> Browser {
    Browser {
        name: "keyflow-marks",
        signed_in: || None,
        work: true,
    }
}

/// The made-up charts, said to be examples (`why`), changes to them not kept.
/// `home_first`: the page
/// opens on Home (there is an account to sign in to), not on an example.
fn examples(why: &str, offer: Option<Offer>, home_first: bool) -> Box<Ready> {
    let keeps = Keeps(Rc::new(|keyflow: Keyflow| {
        Rc::new(move |_: OpenChart| {
            let mut saving = keyflow.saving;
            saving.set(Saving::Failed("these are examples: sign in to keep your own charts".to_owned()));
        })
    }));
    Box::new(Ready {
        library: crate::made_up(),
        supply: Supply {
            banner: Some(Banner {
                text: why.to_owned(),
                offer,
            }),
            home_first,
            // Marks on the examples are this browser's, for no account.
            marks: Some(crate::marks::kept::<WebDrive, Browser>(marks_device(), None)),
            ..Supply::default()
        },
        keeps,
        media: None,
        sets: None,
        open_sets: OpenSets::default(),
        own: None,
        sign_in: None,
        rooms: None,
    })
}

/// How long after opening the songs start to be kept on the device: what the
/// person opened first goes first.
const KEEP_AFTER_MS: u32 = 8000;
/// Songs in a row that couldn't be read, after which keeping them stops until the page is next opened.
const MISSES: usize = 3;

/// Each of `songs` kept on the device at the version listed, one at a time:
/// a song never opened here opens too when there is no network.
async fn keep_ahead<D: DriveAccess, S: Device>(drive: Kept<D, S>, org: OrgId, songs: Vec<Listed>) {
    web_page::sleep(KEEP_AFTER_MS).await;
    let mut misses = 0;
    for song in songs {
        let Some(hash) = &song.hash else { continue };
        misses = if drive.keep(&org, &song.path, hash).await { 0 } else { misses + 1 };
        if misses == MISSES {
            return;
        }
    }
}

/// `org`'s songs on `drive`, listed (none read).
async fn account<D: DriveAccess + Clone + 'static, S: Device + Clone + 'static>(
    drive: Kept<D, S>,
    web: WebDrive,
    unwritten: Unwritten<S>,
    here: Here<S>,
    org: OrgId,
    who: Option<String>,
) -> Ready {
    let account = Account::new(drive.clone(), org.clone());
    let sets = crate::sets::reads(drive.clone(), org.clone(), unwritten.device().clone(), who.as_deref());
    let person = who.clone().unwrap_or_default();
    let by = crate::sharing::ByLink {
        drive: web.clone(),
        org: org.clone(),
        who: person.clone(),
        home: crate::place::home(),
        meets: Rc::new({
            let web = web.clone();
            move || {
                let web = web.clone();
                Box::pin(async move { web.meets_guests().await })
            }
        }),
    };
    let rooms = Rooms::new(web, org.clone(), &person, account.clone());
    let whose = who.map_or_else(|| org.0.clone(), |who| format!("{who} · {}", org.0));
    let listed = account.songs(|_| {}).await;
    let away = drive.away();
    let (mut entries, said) = match &listed {
        Ok(songs) if away => (
            library::entries(songs),
            "No connection: your songs as last seen here. Your changes are kept, and saved once it is back.".to_owned(),
        ),
        Ok(songs) if songs.is_empty() => (Vec::new(), format!("Your songs ({whose}): none yet. New chart makes the first.")),
        Ok(songs) => (library::entries(songs), format!("Your songs ({whose})")),
        Err(why) => (Vec::new(), format!("Your songs couldn't be listed: {why}")),
    };
    if let (Ok(songs), false) = (&listed, away) {
        dioxus::core::spawn_forever(keep_ahead(drive, org.clone(), songs.clone()));
    }
    let offer = (listed.is_err() || away).then(|| Offer {
        label: "Try again".to_owned(),
        press: Rc::new(web_page::reload),
    });
    let unsaved = library::Unsaved::default();
    for chart in unwritten.resume(&account).await {
        // One made with no network isn't on Drive to be listed.
        if entries.iter().all(|entry| entry.from != chart.from) {
            entries.push(Entry {
                title: chart.title.clone(),
                from: chart.from.clone(),
                text: String::new(),
                song: None,
                snippet: false,
                unread: true,
            });
        }
        unsaved.changed(&chart.from.clone(), chart);
    }
    let mut supply = library::supply(&account, &unsaved, Banner { text: said, offer });
    supply.sharing = Some(keyflow_pages::sharing::Sharing(Rc::new(by)));
    supply.whose = Some(format!("{}/{person}", org.0));
    let marks = crate::marks::kept(marks_device(), Some((account.clone(), person.clone())));
    supply.marks = Some(marks.clone());
    let from_here = Rc::new(FromHere {
        account: account.clone(),
        org: org.clone(),
        who: person,
        sets: sets.clone(),
        here,
        device: unwritten.device().clone(),
        marks_here: marks_device(),
        marks,
    });
    if listed.is_err() {
        // Nothing listed, nothing to make a new song's name from: no new chart until it is.
        supply.place = None;
        supply.take = None;
        supply.import_blocked =
            Some("Your songs couldn't be listed, so there is nothing to name an imported chart from: try again".to_owned());
    }
    let media = Resolver(Rc::new({
        let account = account.clone();
        move |id: String| {
            let account = account.clone();
            Box::pin(async move {
                let path = DocPath::new(&id).ok_or_else(|| format!("{id} is no place on Drive"))?;
                account.media_url(&path).await.map_err(|why| why.to_string())
            })
        }
    }));
    let sharing = rooms.clone();
    let keeps = Keeps(Rc::new(move |keyflow: Keyflow| {
        let keeper = Keeper::new(account.clone(), keyflow, unsaved.clone(), unwritten.clone(), Some(sharing.clone()));
        keeper.resume();
        dioxus::core::spawn_forever(from_here.clone().offer(keyflow));
        dioxus::core::spawn_forever(library::name_the_unnamed(account.clone(), keyflow));
        Rc::new(move |chart: OpenChart| keeper.changed(chart))
    }));
    Ready {
        library: entries,
        supply,
        keeps,
        media: Some(media),
        sets: Some(sets),
        sign_in: None,
        open_sets: OpenSets::default(),
        own: None,
        rooms: Some(rooms),
    }
}
