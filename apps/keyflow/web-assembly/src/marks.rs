//! A person's own marks over the charts, in a browser: put away on the
//! device at once, so a page closed or without a network loses none, then
//! brought together with Drive's when someone is signed in.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use annotations::Annotations;
use drive_access::device::Device;
use drive_access::{DocPath, DriveAccess, DriveError};
use keyflow_drive::Account;
use keyflow_pages::supply::MarksKept;

/// The marks of one person in this browser: `account` and their name there;
/// none: only this browser's.
pub fn kept<D: DriveAccess + Clone + 'static, S: Device + Clone + 'static>(device: S, account: Option<(Account<D>, String)>) -> MarksKept {
    // The songs being written now, with what was marked meanwhile.
    let writing: Rc<RefCell<BTreeMap<String, Option<Annotations>>>> = Rc::default();
    MarksKept(Rc::new(move |from: &str, mine: Annotations| {
        let (device, account, writing, from) = (device.clone(), account.clone(), writing.clone(), from.to_owned());
        Box::pin(async move {
            let whose = account.as_ref().map_or("", |(_, who)| who);
            let key = key(whose, &from);
            let (mut mine, mut on_device) = put(&device, &key, &mine).await;
            const NO_ROOM: &str = "there is no room on this device to keep your marks";
            let (Some((account, who)), Some(song)) = (account, DocPath::new(&from)) else {
                return if on_device { Ok(mine) } else { Err(NO_ROOM.to_owned()) };
            };
            // One write of a song at a time: what's marked meanwhile goes in the next.
            if let Some(next) = writing.borrow_mut().get_mut(&from) {
                *next = Some(mine.clone());
                return Ok(mine);
            }
            writing.borrow_mut().insert(from.clone(), None);
            let wrote = loop {
                match account.keep_marks(&song, &who, &mine).await {
                    Ok(both) => mine = mine.merge(&both),
                    // On this device until Drive is back: the next mark, or the next opening, writes them.
                    Err(DriveError::Unreachable { .. } | DriveError::SignedOut) if on_device => break Ok(()),
                    Err(DriveError::Unreachable { .. }) => break Err(format!("no connection, and {NO_ROOM}")),
                    Err(why) => break Err(why.to_string()),
                }
                let next = writing.borrow_mut().get_mut(&from).and_then(Option::take);
                match next {
                    Some(next) => (mine, on_device) = put(&device, &key, &mine.merge(&next)).await,
                    None => break Ok(()),
                }
            };
            writing.borrow_mut().remove(&from);
            (mine, _) = put(&device, &key, &mine).await;
            wrote.map(|()| mine)
        })
    }))
}

/// Marks on the charts `made` on this device kept `here`, on any other as the
/// `account` keeps them: Drive has no song of the first to put them beside.
#[must_use]
pub fn apart(made: BTreeSet<String>, account: MarksKept, here: MarksKept) -> MarksKept {
    MarksKept(Rc::new(move |from: &str, mine: Annotations| {
        let whose = if made.contains(from) { &here } else { &account };
        (whose.0)(from, mine)
    }))
}

/// What `whose` marks on the song at `from` are kept under.
fn key(whose: &str, from: &str) -> String {
    format!("marks/{whose}/{from}")
}

/// `whose` marks on the song at `from`, as this device has them.
pub async fn here<S: Device>(device: &S, whose: &str, from: &str) -> Option<Annotations> {
    serde_json::from_slice(&device.get(&key(whose, from)).await?).ok()
}

/// Whether marks of `whose` on the song at `from` are kept here that don't
/// read: a newer version's.
pub(crate) async fn has_unread<S: Device>(device: &S, whose: &str, from: &str) -> bool {
    let key = key(whose, from);
    let is_unread = |json: Vec<u8>| serde_json::from_slice::<Annotations>(&json).is_err();
    device.get(&key).await.is_some_and(is_unread) || device.get(&format!("{key}/unread")).await.is_some()
}

/// `whose` marks on the song at `from`, which are on Drive, gone from this
/// device. Those that don't read aren't known to be there, and stay.
pub(crate) async fn forget<S: Device>(device: &S, whose: &str, from: &str) {
    if !has_unread(device, whose, from).await {
        device.remove(&key(whose, from)).await;
    }
}

/// `marks` brought together with those the device has now (another tab's may
/// be among them) and kept there: them all, and whether they are kept.
async fn put<S: Device>(device: &S, key: &str, marks: &Annotations) -> (Annotations, bool) {
    let unread = format!("{key}/unread");
    // Set aside by a page that couldn't read them: this one may.
    let aside = device.get(&unread).await;
    let taken = aside.is_some();
    let aside: Option<Annotations> = aside.and_then(|json| serde_json::from_slice(&json).ok());
    let here = match device.get(key).await {
        Some(json) => match serde_json::from_slice::<Annotations>(&json) {
            Ok(here) => here,
            // A newer page's: kept as they are, beside what is drawn here.
            Err(_) => {
                if taken || !device.put(&unread, json).await {
                    return (marks.clone(), false);
                }
                Annotations::default()
            }
        },
        None => Annotations::default(),
    };
    let all = match &aside {
        Some(aside) => here.merge(aside).merge(marks),
        None => here.merge(marks),
    };
    let kept = all == here
        || match serde_json::to_vec(&all) {
            Ok(json) => device.put(key, json).await,
            Err(_) => false,
        };
    if kept && aside.is_some() {
        device.remove(&unread).await;
    }
    (all, kept)
}
