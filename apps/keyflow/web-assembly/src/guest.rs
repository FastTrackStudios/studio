//! The page opened by someone's link: the link's chart and nothing else, with
//! nobody signed in to anything. Whoever keeps the chart is one of its own
//! people; what a guest changes is theirs to write ([`crate::rooms`]).

use std::cell::Cell;
use std::future::Future;
use std::rc::Rc;

use dioxus::prelude::WritableExt as _;
use drive_access::{DriveAccess, DriveError, Level, ShareLink};
use keyflow_drive::{Account, Listed};
use keyflow_pages::chart::OpenChart;
use keyflow_pages::state::Keyflow;
use keyflow_pages::supply::{Banner, Offer, Placer, Saving};

use crate::library::{self, Unsaved};
use crate::own::OpenSets;
use crate::rooms::{Guest, Rooms};
use crate::site::{Keeps, Ready};

/// What's said when a link opens nothing.
const GONE: &str = "This link doesn't open a chart any more. Ask whoever sent it for a new one.";
/// What's said to a new chart, or one brought in.
const ELSEWHERE: &str = "This page is somebody else's chart: open Keyflow itself for your own";
/// What's said where Drive shows a link's chart but lets nobody work on it with the others.
pub const NOT_LIVE: &str = "This is the chart as it was last saved. Following it live and editing by link aren't on this Drive yet.";
/// How often it's looked whether a guest's change has reached whoever keeps the chart, and for how long.
const LOOK_MS: u32 = 100;
const LOOKS: usize = 80;

/// What the page of a link says of itself.
fn banner(level: Level, meets: bool) -> &'static str {
    match (meets, level) {
        (false, _) => NOT_LIVE,
        (true, Level::Edit) => "Shared with you by a link: you can edit while one of the chart's own people has it open.",
        (true, Level::View | Level::Comment) => "Shared with you by a link, to look at.",
    }
}

/// What a link opens, or why it doesn't.
pub enum Opened {
    Chart(Box<Ready>),
    Not { why: String, again: bool },
}

/// `link` opened over `drive`, its charts' rooms made by `rooms` (told what
/// they may do); `meets`: Drive lets a guest in, asked once the link is open.
pub async fn open<D: DriveAccess + Clone + 'static>(
    drive: D,
    link: &ShareLink,
    meets: impl Future<Output = bool>,
    rooms: impl FnOnce(Account<D>, Guest) -> Rooms,
) -> Opened {
    let shared = match drive.open_share(link).await {
        Ok(shared) => shared,
        Err(DriveError::Unreachable { .. }) => {
            return Opened::Not {
                why: "No connection, so the link can't be opened.".to_owned(),
                again: true,
            };
        }
        Err(_) => {
            return Opened::Not {
                why: GONE.to_owned(),
                again: false,
            };
        }
    };
    let songs: Vec<Listed> = shared
        .files
        .iter()
        .filter(|file| file.path.as_str().ends_with(".session"))
        .map(|file| Listed {
            title: keyflow_drive::title_of(&file.path),
            path: file.path.clone(),
            hash: None,
        })
        .collect();
    if songs.is_empty() {
        return Opened::Not {
            why: "This link has no chart in it.".to_owned(),
            again: false,
        };
    }
    let meets = meets.await;
    let account = Account::new(drive, link.org.clone());
    let rooms = rooms(
        account.clone(),
        Guest {
            edits: shared.level == Level::Edit,
            meets,
        },
    );
    let said = Banner {
        text: banner(shared.level, meets).to_owned(),
        offer: None::<Offer>,
    };
    let mut supply = library::supply(&account, &Unsaved::default(), said);
    // Nothing of theirs is kept here: no new charts, none brought in.
    supply.place = Some(Placer(Rc::new(|_, _| Err(ELSEWHERE.to_owned()))));
    supply.alone = true;
    supply.open_first = true;
    supply.take = None;
    supply.import_blocked = Some(ELSEWHERE.to_owned());
    let sharing = rooms.clone();
    Opened::Chart(Box::new(Ready {
        library: library::entries(&songs),
        supply,
        keeps: Keeps(Rc::new(move |keyflow: Keyflow| {
            let (rooms, looking) = (sharing.clone(), Rc::new(Cell::new(0_u64)));
            Rc::new(move |chart: OpenChart| handed_over(&rooms, keyflow, &chart.from, &looking))
        })),
        media: None,
        sets: None,
        open_sets: OpenSets::default(),
        own: None,
        sign_in: None,
        rooms: Some(rooms),
    }))
}

/// The chart kept at `from` changed here: Saved once whoever keeps it has it
/// all. `looking` counts the changes, so only the last is waited for.
fn handed_over(rooms: &Rooms, keyflow: Keyflow, from: &str, looking: &Rc<Cell<u64>>) {
    let mut saving = keyflow.saving;
    let Some(together) = rooms.of(from) else { return };
    let (mine, looking) = (looking.get() + 1, looking.clone());
    looking.set(mine);
    saving.set(Saving::Saving);
    dioxus::core::spawn_forever(async move {
        for look in 0.. {
            if looking.get() != mine {
                return;
            }
            if together.room().is_handed_over() {
                saving.set(Saving::Saved);
                return;
            }
            if look == LOOKS {
                let why = "nobody who keeps this chart has your last change yet. Leave this page open until they do";
                saving.set(Saving::Failed(why.to_owned()));
            }
            web_page::sleep(if look < LOOKS { LOOK_MS } else { 10 * LOOK_MS }).await;
        }
    });
}
