//! Changes not written to Drive yet, put away on the device: a page closed
//! (or killed, as a phone does) with no network loses none, and the next one
//! opened here writes them as the first would have.

use std::cell::RefCell;
use std::rc::Rc;

use drive_access::device::{Claim, Device};
use drive_access::{DocPath, DriveAccess, OrgId};
use keyflow_drive::{Account, Waiting};
use keyflow_pages::chart::OpenChart;

/// One person's unwritten changes in one org, on the device `S`. Each open
/// page keeps its own in a place of its own (clones are one page's).
#[derive(Clone)]
pub struct Unwritten<S> {
    device: S,
    whose: String,
    /// This page's place, from when it is first needed.
    own: Rc<RefCell<Option<Place>>>,
}

/// How many pages on one device each have a place of their own.
const PLACES: usize = 8;

struct Place {
    at: String,
    /// None: as many pages as there are places are open, and this one shares the last.
    _claim: Option<Claim>,
}

/// Where a change at `key` that a page couldn't read is set aside.
fn unread(key: &str) -> String {
    format!("{key}/unread")
}

impl<S: Device> Unwritten<S> {
    pub fn new(device: S, org: &OrgId, who: Option<&str>) -> Unwritten<S> {
        Unwritten {
            device,
            whose: format!("{}/{}", org.0, who.unwrap_or_default()),
            own: Rc::default(),
        }
    }

    /// The store it's in, that outlasts a sign-in.
    pub fn device(&self) -> &S {
        &self.device
    }

    /// The places, the first where it always was.
    fn places(&self) -> impl Iterator<Item = String> + use<S> {
        let whose = self.whose.clone();
        (0..PLACES).map(move |n| match n {
            0 => format!("unwritten/{whose}"),
            n => format!("unwritten/{whose}/@{n}"),
        })
    }

    /// This page's place: the first no other open page has.
    async fn own(&self) -> String {
        let had = || self.own.borrow().as_ref().map(|place| place.at.clone());
        if let Some(at) = had() {
            return at;
        }
        let mut found = Place {
            at: self.places().last().unwrap_or_default(),
            _claim: None,
        };
        for at in self.places() {
            if let Some(claim) = self.device.claim(&at).await {
                found = Place { at, _claim: Some(claim) };
                break;
            }
        }
        // Found by another call meanwhile: that one stands.
        had().unwrap_or_else(|| self.own.borrow_mut().insert(found).at.clone())
    }

    /// Which songs `place` has: a list of its own, as a device isn't asked what it has.
    async fn songs(&self, place: &str) -> Vec<String> {
        let list = self.device.get(&format!("{place}/")).await;
        list.and_then(|json| serde_json::from_slice(&json).ok()).unwrap_or_default()
    }

    async fn list(&self, place: &str, songs: &[String]) -> bool {
        match serde_json::to_vec(songs) {
            Ok(json) => self.device.put(&format!("{place}/"), json).await,
            Err(_) => false,
        }
    }

    async fn keep(&self, place: &str, at: &str, json: Vec<u8>) -> bool {
        let key = format!("{place}/{at}");
        // A newer page's change to the song, that this one can't read, is set
        // aside for one that can.
        if let Some(there) = self.device.get(&key).await
            && serde_json::from_slice::<Waiting>(&there).is_err()
        {
            let aside = self.device.get(&unread(&key)).await;
            if aside.is_some_and(|aside| aside != there) || !self.device.put(&unread(&key), there).await {
                return false;
            }
        }
        if !self.device.put(&key, json).await {
            return false;
        }
        let mut songs = self.songs(place).await;
        if songs.iter().any(|song| song == at) {
            return true;
        }
        songs.push(at.to_owned());
        self.list(place, &songs).await
    }

    /// The change to `at` put away in `place` goes: it's written. One this
    /// page can't read isn't that one, and stays.
    async fn forget(&self, place: &str, at: &str) {
        let key = format!("{place}/{at}");
        let there = self.device.get(&key).await;
        if there.is_some_and(|there| serde_json::from_slice::<Waiting>(&there).is_err()) {
            return;
        }
        if self.device.get(&unread(&key)).await.is_none() {
            let mut songs = self.songs(place).await;
            songs.retain(|song| song != at);
            self.list(place, &songs).await;
        }
        self.device.remove(&key).await;
    }

    /// The change to `at` left in `place`: one set aside by a page that
    /// couldn't read it, when it's the only one, is in its place again.
    async fn left(&self, place: &str, at: &str) -> Option<Vec<u8>> {
        let key = format!("{place}/{at}");
        if let Some(json) = self.device.get(&key).await {
            return Some(json);
        }
        let aside = self.device.get(&unread(&key)).await?;
        serde_json::from_slice::<Waiting>(&aside).ok()?;
        if self.device.put(&key, aside.clone()).await {
            self.device.remove(&unread(&key)).await;
        }
        Some(aside)
    }

    /// `chart`, about to be written to the song at `at`, put away until it
    /// is. Whether it was: a device may have no room.
    pub async fn put<D: DriveAccess>(&self, account: &Account<D>, at: &str, chart: &OpenChart) -> bool {
        let (Some(path), Some(song)) = (DocPath::new(at), &chart.song) else {
            return false;
        };
        let Some(waiting) = account.waiting(&path, &chart.title, song) else {
            return false;
        };
        let Ok(json) = serde_json::to_vec(&waiting) else {
            return false;
        };
        let own = self.own().await;
        self.keep(&own, at, json).await
    }

    /// The song at `at` is written.
    pub async fn done(&self, at: &str) {
        let own = self.own().await;
        self.forget(&own, at).await;
    }

    /// What closed pages couldn't write, each to be written by this one, and
    /// from now on in its place. Of a song that two of them changed, one's
    /// change: the other's stays for the next page, which writes it over this one's.
    pub async fn resume<D: DriveAccess>(&self, account: &Account<D>) -> Vec<OpenChart> {
        let own = self.own().await;
        let mut charts: Vec<OpenChart> = Vec::new();
        let others = self.places().filter(|place| *place != own);
        for place in std::iter::once(own.clone()).chain(others) {
            let mine = place == own;
            let claim = if mine { None } else { self.device.claim(&place).await };
            if !mine && claim.is_none() {
                continue; // an open page's
            }
            for at in self.songs(&place).await {
                if charts.iter().any(|chart| chart.from == at) {
                    continue;
                }
                let Some(json) = self.left(&place, &at).await else {
                    continue;
                };
                let Ok(waiting) = serde_json::from_slice::<Waiting>(&json) else {
                    continue;
                };
                match account.resume(&waiting) {
                    Ok(song) => {
                        if !mine && self.keep(&own, &at, json).await {
                            self.forget(&place, &at).await;
                        }
                        charts.push(OpenChart {
                            from: at,
                            ..OpenChart::of_song(waiting.title, song)
                        });
                    }
                    // Left where it is: nothing of anyone's work is thrown away.
                    Err(why) => tracing::warn!(song = at, %why, "a change put away doesn't read back"),
                }
            }
        }
        charts
    }
}
