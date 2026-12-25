//! What waits to be written kept on the page's device ([`Device`]), so a
//! page closed with no network loses nothing: each open page in a place of
//! its own, what closed ones left taken up by the next.

use std::rc::Rc;

use drive_access::device::{Claim, Device};
use drive_access::{DriveAccess, OrgId};
use setlist::SetlistStore;
use text_files::InMemory;

use crate::{Library, PutAway, Waiting};

/// Where `who`'s changes to `org`'s setlists are kept.
#[must_use]
pub fn key(org: &OrgId, who: Option<&str>) -> String {
    format!("setlists/{}/{}", org.0, who.unwrap_or_default())
}

/// Whether something is kept under `key`: a page left it, or has it open.
pub async fn left_something<S: Device>(device: &S, key: &str) -> bool {
    for place in places(key) {
        if device.get(&place).await.is_some() {
            return true;
        }
    }
    false
}

/// What closed pages left on `device` done in `library` again, and from now
/// on kept there in this page's own place. [`Library::waits`] then says
/// whether there is something to save.
pub async fn keep<D, T, S>(library: &Library<D, T>, device: S, key: &str)
where
    D: DriveAccess,
    T: InMemory + SetlistStore,
    S: Device + Clone + 'static,
{
    let Left { own, others, waiting } = left(&device, key).await;
    library.resume(waiting, put_away(device.clone(), own));
    // Theirs goes once it's in this page's.
    if library.kept().await {
        for (place, _claim) in others {
            device.remove(&place).await;
        }
    }
}

/// How many pages on one device each keep what waits in a place of their own.
const PLACES: usize = 8;

/// The places under `key`, the first where it always was.
fn places(key: &str) -> impl Iterator<Item = String> {
    (0..PLACES).map(move |n| match n {
        0 => key.to_owned(),
        n => format!("{key}/{n}"),
    })
}

/// What's kept that this build can't read, beside its place: never thrown away.
fn unread(place: &str) -> String {
    format!("{place}/unread")
}

/// What waits on this device and no open page has.
struct Left {
    /// This page's own place; none when as many pages as there are places are open.
    own: Option<(String, Claim)>,
    /// Those of closed pages.
    others: Vec<(String, Claim)>,
    waiting: Vec<Waiting>,
}

async fn left<S: Device>(device: &S, key: &str) -> Left {
    let mut left = Left {
        own: None,
        others: Vec::new(),
        waiting: Vec::new(),
    };
    for place in places(key) {
        let Some(claim) = device.claim(&place).await else { continue };
        let kept = device.get(&place).await;
        let had = kept.is_some();
        if let Some(kept) = kept {
            match Waiting::from_json(&kept) {
                Some(waiting) => left.waiting.push(waiting),
                None if device.put(&unread(&place), kept).await => {
                    tracing::warn!(
                        setlists.place = place,
                        "setlist changes put away don't read, and are kept as they are"
                    );
                }
                // Left where it is, and the place with it.
                None => continue,
            }
        }
        match had {
            _ if left.own.is_none() => left.own = Some((place, claim)),
            true => left.others.push((place, claim)),
            false => {}
        }
    }
    left
}

/// What waits put away on `device` in this page's `own` place.
fn put_away<S: Device + Clone + 'static>(device: S, own: Option<(String, Claim)>) -> PutAway {
    let own = Rc::new(own);
    Rc::new(move |json| {
        let (device, own) = (device.clone(), own.clone());
        Box::pin(async move {
            let Some((place, _claim)) = &*own else { return false };
            if json.is_empty() {
                device.remove(place).await;
                return true;
            }
            device.put(place, json).await
        })
    })
}
