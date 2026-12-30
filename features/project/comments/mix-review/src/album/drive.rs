//! Drive's guest projection. No home locations, paths or credentials.

use comment::{Comment, CommentId, Moment, Writer};
use serde::{Deserialize, Serialize};

#[derive(Default, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub artist: Option<String>,
    pub artwork: Option<String>,
    pub title: String,
    pub songs: Vec<Song>,
    pub comments: bool,
    pub expires: u64,
    pub threads: Vec<Note>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Song {
    pub id: String,
    pub title: String,
    pub versions: Vec<Version>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Version {
    pub id: String,
    pub label: String,
    pub rate: u32,
    pub length: u64,
    pub start: i64,
    pub sections: Vec<Section>,
    pub waveform: Vec<f32>,
    pub lossless: Option<Media>,
    #[serde(default)]
    pub changed: bool,
    pub online: bool,
    pub size: u64,
    pub mime: String,
    #[serde(default)]
    pub bars: Vec<Bar>,
    pub lufs: Option<f64>,
    pub published: Option<u64>,
    #[serde(default)]
    pub note: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Media {
    #[serde(default)]
    pub changed: bool,
    pub online: bool,
    pub size: u64,
    pub mime: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bar {
    pub beats: Option<u32>,
    pub number: i32,
    pub at: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Section {
    pub name: String,
    pub at: u64,
    pub rgb: Option<[u8; 3]>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Post {
    pub song: String,
    pub version: String,
    pub at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub until: Option<u64>,
    pub by: String,
    pub body: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Note {
    #[serde(default)]
    pub member: bool,
    pub id: String,
    #[serde(flatten)]
    pub post: Post,
    pub done: bool,
    pub written: u64,
}

impl Note {
    /// Preserve the version and grant in the identity, even when labels repeat.
    #[must_use]
    pub fn comment(&self, grant: &str, song: &str, version: &Version) -> Option<Comment> {
        let p = &self.post;
        if p.song != song
            || p.version != version.id
            || version.rate == 0
            || p.at >= version.length
            || p.until.is_some_and(|end| end <= p.at || end > version.length)
        {
            return None;
        }
        let at = |sample: u64| Moment::at(((sample as f64 + version.start as f64) / f64::from(version.rate)).max(0.));
        let id = |key: &str| CommentId(format!("review:{grant}:{}:{key}", version.id));
        Some(Comment {
            id: id(&self.id),
            to: p.parent.as_deref().map(id),
            at: at(p.at),
            until: p.until.map(at),
            track: None,
            text: p.body.clone(),
            by: Writer {
                id: format!("{}:{grant}:{}", if self.member { "review-member" } else { "guest" }, self.id),
                name: if self.member { p.by.clone() } else { format!("Guest · {}", p.by) },
                agent: false,
            },
            written: self.written,
            done: self.done,
        })
    }
}

impl Version {
    #[must_use]
    pub fn timing(&self) -> super::Version {
        let seconds = |n: u64| n as f64 / f64::from(self.rate.max(1));
        super::Version {
            id: self.id.clone(),
            label: self.label.clone(),
            published_ms: self.published.unwrap_or_default(),
            note: self.note.clone(),
            duration: seconds(self.length),
            lufs: self.lufs,
            bars: self
                .bars
                .iter()
                .map(|b| super::Bar {
                    number: b.number,
                    seconds: seconds(b.at),
                })
                .collect(),
            peaks: vec![],
            sections: vec![],
            comments: vec![],
        }
    }
}

/// Link choices. Passwords go only in the creation/exchange request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rights {
    pub songs: Vec<String>,
    pub lossless: bool,
    pub both: bool,
    pub comments: bool,
    pub expires: u64,
}

impl Manifest {
    /// The selection Session sends on create or update. The server still
    /// enforces scope on every read, write and media request.
    #[must_use]
    pub fn select(&self, rights: &Rights) -> Self {
        let mut result = self.clone();
        result.expires = rights.expires;
        result.comments = rights.comments;
        result.songs.retain(|s| rights.songs.contains(&s.id));
        for song in &mut result.songs {
            if !rights.lossless {
                for version in &mut song.versions {
                    version.lossless = None;
                }
            }
            song.versions.truncate(if rights.both { 2 } else { 1 });
        }
        result.threads.retain(|n| {
            rights.comments
                && result
                    .songs
                    .iter()
                    .any(|s| s.id == n.post.song && s.versions.iter().any(|v| v.id == n.post.version))
        });
        result
    }

    #[must_use]
    pub fn accepts(&self, p: &Post) -> bool {
        self.comments
            && (1..=60).contains(&p.by.chars().count())
            && !p.by.trim().is_empty()
            && (1..=2000).contains(&p.body.chars().count())
            && !p.body.trim().is_empty()
            && self.songs.iter().any(|s| {
                s.id == p.song
                    && s.versions
                        .iter()
                        .any(|v| v.id == p.version && p.at < v.length && p.until.is_none_or(|end| end > p.at && end <= v.length))
            })
            && p.parent.as_ref().is_none_or(|id| {
                self.threads
                    .iter()
                    .any(|n| &n.id == id && n.post.parent.is_none() && n.post.song == p.song && n.post.version == p.version)
            })
    }
}

impl Manifest {
    /// Pull only public notes into the song's own comments, parents first.
    /// Repeated polls produce no new actions. Nothing local is exported.
    pub fn project(&self, grant: &str, song: &str, local: &comment::Comments) -> Result<comment::Comments, comment::CommentError> {
        use comment::CommentAction;
        let mut merged = local.clone();
        let Some(entry) = self.songs.iter().find(|s| s.id == song) else {
            return Ok(merged);
        };
        for replies in [false, true] {
            for note in self
                .threads
                .iter()
                .filter(|note| note.post.parent.is_some() == replies && note.post.song == song)
            {
                let Some(v) = entry.versions.iter().find(|v| v.id == note.post.version) else {
                    continue;
                };
                let Some(comment) = note.comment(grant, song, v) else { continue };
                if let Some(old) = merged.get(&comment.id) {
                    if !replies && old.done != note.done {
                        merged = merged.apply(&CommentAction::SetCommentDone {
                            id: comment.id,
                            done: note.done,
                            by: comment.by,
                        })?;
                    }
                } else {
                    merged = merged.apply(&CommentAction::AddComment { comment })?;
                }
            }
        }
        Ok(merged)
    }
}
