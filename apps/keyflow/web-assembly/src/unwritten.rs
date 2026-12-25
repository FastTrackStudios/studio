//! Changes not written to Drive yet, put away on the device: a page closed
//! (or killed, as a phone does) with no network loses none, and the next one
//! opened here writes them as the first would have.

use drive_access::{DocPath, DriveAccess, OrgId};
use kept_drive_access::Device;
use keyflow_drive::{Account, Waiting};
use keyflow_pages::chart::OpenChart;

/// One person's unwritten changes in one org, on the device `S`.
#[derive(Debug, Clone)]
pub struct Unwritten<S> {
    device: S,
    whose: String,
}

impl<S: Device> Unwritten<S> {
    pub fn new(device: S, org: &OrgId, who: Option<&str>) -> Unwritten<S> {
        Unwritten {
            device,
            whose: format!("{}/{}", org.0, who.unwrap_or_default()),
        }
    }

    /// The store it's in, that outlasts a sign-in.
    pub fn device(&self) -> &S {
        &self.device
    }

    fn key(&self, at: &str) -> String {
        format!("unwritten/{}/{at}", self.whose)
    }

    /// Which songs have one: a list of its own, as a device isn't asked what it has.
    async fn songs(&self) -> Vec<String> {
        let list = self.device.get(&self.key("")).await;
        list.and_then(|json| serde_json::from_slice(&json).ok()).unwrap_or_default()
    }

    async fn list(&self, songs: &[String]) -> bool {
        match serde_json::to_vec(songs) {
            Ok(json) => self.device.put(&self.key(""), json).await,
            Err(_) => false,
        }
    }

    /// `chart`, about to be written to the song at `at`, put away until it is.
    /// Whether the device has it.
    pub async fn put<D: DriveAccess>(&self, account: &Account<D>, at: &str, chart: &OpenChart) -> bool {
        let (Some(path), Some(song)) = (DocPath::new(at), &chart.song) else {
            return false;
        };
        let Some(waiting) = account.waiting(&path, &chart.title, song) else {
            return false;
        };
        let Ok(json) = serde_json::to_vec(&waiting) else { return false };
        if !self.device.put(&self.key(at), json).await {
            return false;
        }
        let mut songs = self.songs().await;
        if !songs.iter().any(|song| song == at) {
            songs.push(at.to_owned());
            return self.list(&songs).await;
        }
        true
    }

    /// The song at `at` is written.
    pub async fn done(&self, at: &str) {
        let mut songs = self.songs().await;
        songs.retain(|song| song != at);
        self.list(&songs).await;
        self.device.remove(&self.key(at)).await;
    }

    /// What an earlier page couldn't write, each to be written by this one.
    pub async fn resume<D: DriveAccess>(&self, account: &Account<D>) -> Vec<OpenChart> {
        let mut charts = Vec::new();
        for at in self.songs().await {
            let Some(waiting) = self
                .device
                .get(&self.key(&at))
                .await
                .and_then(|json| serde_json::from_slice::<Waiting>(&json).ok())
            else {
                continue;
            };
            match account.resume(&waiting) {
                Ok(song) => charts.push(OpenChart {
                    from: at,
                    ..OpenChart::of_song(waiting.title, song)
                }),
                // Left where it is: nothing of anyone's work is thrown away.
                Err(why) => tracing::warn!(song = at, %why, "a change put away doesn't read back"),
            }
        }
        charts
    }
}
