//! Published mixes. IDs name immutable pins at home, never paths or public URLs.
//! These are application values. Drive decides which projection a guest receives.

use comment::{Comment, CommentAction};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Album {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub artwork: Option<String>,
    /// Play order, independent of publication order.
    pub songs: Vec<Song>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Song {
    pub id: String,
    pub title: String,
    pub current: Version,
    pub previous: Option<Version>,
}

/// Render-relative seconds, including any lead-in. Consecutive bar boundaries
/// include the end of the last full bar.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Version {
    pub id: String,
    pub label: String,
    pub published_ms: u64,
    pub note: String,
    pub duration: f64,
    pub lufs: Option<f64>,
    pub bars: Vec<Bar>,
    pub peaks: Vec<u8>,
    pub sections: Vec<Section>,
    pub comments: Vec<Comment>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bar {
    pub number: i32,
    pub seconds: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Section {
    pub name: String,
    pub seconds: f64,
    pub rgb: [u8; 3],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Alignment {
    Bar(i32),
    Time,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Switch {
    pub seconds: f64,
    pub alignment: Alignment,
}

impl Version {
    /// Map the fraction through a bar, including different tempos and pickups.
    /// Outside either grid the UI calls out the time fallback.
    #[must_use]
    pub fn switch_to(&self, next: &Self, seconds: f64) -> Switch {
        for pair in self.bars.windows(2) {
            let (start, end) = (&pair[0], &pair[1]);
            if !(start.seconds..end.seconds).contains(&seconds) || start.number.checked_add(1) != Some(end.number) {
                continue;
            }
            if let Some(other) = next.bars.windows(2).find(|bars| {
                bars[0].number == start.number
                    && bars[1].number == end.number
                    && bars[0].seconds >= 0.
                    && bars[1].seconds > bars[0].seconds
                    && bars[1].seconds <= next.duration
            }) {
                let fraction = (seconds - start.seconds) / (end.seconds - start.seconds);
                return Switch {
                    seconds: other[0].seconds + fraction * (other[1].seconds - other[0].seconds),
                    alignment: Alignment::Bar(start.number),
                };
            }
        }
        Switch {
            seconds: seconds.max(0.).min(next.duration.max(0.)),
            alignment: Alignment::Time,
        }
    }

    /// Linear gain on this version. Only attenuate the louder one.
    #[must_use]
    pub fn matched_gain(&self, other: &Self) -> Option<f64> {
        let (here, there) = (self.lufs?, other.lufs?);
        (here.is_finite() && there.is_finite()).then(|| 10f64.powf((there - here).min(0.) / 20.))
    }

    /// Only this version's public threads enter the song. Internal notes
    /// never travel in the opposite direction by enumeration.
    pub fn additions(&self) -> impl Iterator<Item = CommentAction> + '_ {
        self.comments.iter().cloned().map(|comment| CommentAction::AddComment { comment })
    }
}

impl Song {
    /// After both renditions are pinned. The displaced version is returned
    /// for local history. Nothing in this operation can delete its files.
    pub fn publish(&mut self, version: Version) -> Result<Option<Version>, &'static str> {
        if version.id.is_empty() || version.id == self.current.id || self.previous.as_ref().is_some_and(|v| v.id == version.id) {
            return Err("Use a new version ID.");
        }
        if version.label.trim().is_empty() || !version.duration.is_finite() || version.duration <= 0. {
            return Err("A version needs a name and a playable render.");
        }
        Ok(self.previous.replace(std::mem::replace(&mut self.current, version)))
    }
}

pub mod drive;

#[cfg(test)]
mod tests {
    use super::*;

    fn version(id: &str, start: f64, end: f64, lufs: f64) -> Version {
        Version {
            id: id.into(),
            label: id.into(),
            published_ms: 0,
            note: String::new(),
            duration: end,
            lufs: Some(lufs),
            bars: vec![Bar { number: 2, seconds: start }, Bar { number: 3, seconds: end }],
            peaks: vec![],
            sections: vec![],
            comments: vec![],
        }
    }

    #[test]
    fn publishing_returns_oldest_and_rejects_replacement() {
        let mut song = Song {
            id: "one".into(),
            title: "One".into(),
            current: version("a", 0., 2., -12.),
            previous: None,
        };
        assert_eq!(song.publish(version("b", 0., 3., -10.)).unwrap(), None);
        let saved = song.clone();
        assert!(song.publish(version("a", 0., 1., -9.)).is_err());
        assert_eq!(song, saved);
        let archived = song.publish(version("c", 0., 4., -8.)).unwrap().unwrap();
        assert_eq!(
            (song.current.id.as_str(), song.previous.unwrap().id.as_str(), archived.id.as_str()),
            ("c", "b", "a")
        );
    }

    #[test]
    fn compare_by_bar_or_time_and_never_boost() {
        let a = version("a", 1., 5., -12.);
        let b = version("b", 0., 2., -18.);
        assert_eq!(
            a.switch_to(&b, 3.),
            Switch {
                seconds: 1.,
                alignment: Alignment::Bar(2)
            }
        );
        assert_eq!(a.switch_to(&b, 0.5).alignment, Alignment::Time);
        assert_eq!(a.switch_to(&b, 5.).seconds, 2.);
        assert!((a.matched_gain(&b).unwrap() - 0.501187).abs() < 0.00001);
        assert_eq!(b.matched_gain(&a), Some(1.));
    }
}
