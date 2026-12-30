//! In-memory test double only. No network listener or real credentials.
use mix_review::album::drive::{Bar, Manifest, Media, Note, Post, Rights, Section, Song, Version};
use review_view::album::{Page, Player, Screen};

pub const DAY: u64 = 86_400_000;

pub struct Home {
    pub all: Manifest,
    pub rights: Option<Rights>,
    pub password: String,
    pub now: u64,
    pub online: bool,
    pub archived: Vec<Version>,
    pub alias: String,
    serial: u64,
}

fn render(id: String, n: u64, length: u64) -> Version {
    let rate = 48_000u32;
    let seconds = length / u64::from(rate);
    let start = if n % 2 == 0 { 2 } else { 0 };
    let sections = [
        ("Intro", 0, [135, 149, 217]),
        ("Verse", 11, [98, 186, 251]),
        ("Chorus", 32, [255, 168, 107]),
        ("Verse", 50, [98, 186, 251]),
        ("Chorus", 67, [255, 168, 107]),
        ("End", 90, [172, 140, 236]),
    ];
    Version {
        lossless: Some(Media {
            changed: false,
            online: true,
            size: seconds * 288000,
            mime: "audio/wav".into(),
        }),
        id,
        label: format!("Mix {n}"),
        rate,
        length,
        start: 0,
        changed: false,
        online: true,
        mime: "audio/mpeg".into(),
        size: seconds * 32_000,
        lufs: Some(if n % 2 == 0 { -11.8 } else { -13.2 }),
        note: String::new(),
        published: Some(n * DAY),
        bars: (0..(seconds - start) / 2)
            .map(|i| Bar {
                beats: Some(4),
                number: i as i32 + 1,
                at: (start + i * 2) * u64::from(rate),
            })
            .collect(),
        sections: sections
            .into_iter()
            .map(|(name, percent, rgb)| Section {
                name: name.into(),
                at: length * percent / 100,
                rgb: Some(rgb),
            })
            .collect(),
        waveform: (0..180)
            .flat_map(|i| {
                let h = match i {
                    0..20 | 162.. => 11000.,
                    58..90 | 121..162 => 31500.,
                    _ => 21500.,
                };
                let peak = (h * (0.4 + 0.6 * (i as f64 * 2.68 + n as f64).sin().abs()) / 32768.) as f32;
                [-peak, peak]
            })
            .collect(),
    }
}

impl Home {
    pub fn new() -> Self {
        let songs = [
            "Glass Harbor",
            "Paper Moon",
            "Low Tide",
            "Empty Atlas",
            "South of Dawn",
            "Still Water",
        ]
        .into_iter()
        .enumerate()
        .map(|(i, title)| {
            let length = [198, 222, 249, 195, 263, 193][i] * 48_000;
            Song {
                id: format!("s{i}"),
                title: title.into(),
                versions: vec![render(format!("s{i}v3"), 3, length), render(format!("s{i}v2"), 2, length + 96000)],
            }
        })
        .collect();
        Self {
            all: Manifest {
                artist: Some("Vera Vale".into()),
                artwork: None,
                title: "After Light".into(),
                songs,
                comments: true,
                expires: 0,
                threads: vec![],
            },
            rights: None,
            password: String::new(),
            now: 1798617600000,
            online: true,
            archived: vec![],
            alias: String::new(),
            serial: 3,
        }
    }

    pub fn open(&self, password: &str) -> Result<Manifest, u16> {
        let r = self.rights.as_ref().ok_or(410u16)?;
        if self.now >= r.expires {
            return Err(410);
        }
        if self.password != password {
            return Err(401);
        }
        let mut data = self.all.select(r);
        for v in data.songs.iter_mut().flat_map(|s| &mut s.versions) {
            v.online = self.online;
            if let Some(media) = &mut v.lossless {
                media.online = self.online;
            }
        }
        Ok(data)
    }

    pub fn record(&mut self, password: Option<&str>, post: Post) -> Result<(), u16> {
        let visible = match password {
            Some(key) => self.open(key)?,
            None => self.all.clone(),
        };
        if !visible.accepts(&post) {
            return Err(403);
        }
        self.serial += 1;
        if password.is_some() {
            self.alias = post.by.clone();
        }
        self.all.threads.push(Note {
            member: password.is_none(),
            id: format!("n{}", self.serial),
            post,
            done: false,
            written: self.now,
        });
        Ok(())
    }

    pub fn publish(&mut self, i: usize, label: String, note: String) {
        let song = &mut self.all.songs[i];
        self.serial += 1;
        let mut v = render(format!("v{}", self.serial), self.serial, song.versions[0].length);
        v.label = label;
        v.note = note;
        v.published = Some(self.now);
        song.versions.insert(0, v);
        self.archived.extend(song.versions.drain(2..));
    }

    pub fn screen(&self) -> Screen {
        Screen {
            data: self.all.clone(),
            player: Player {
                song: 1,
                version: 0,
                seconds: 78.,
                playing: false,
                matched: false,
                lossless: false,
                alignment: None,
            },
            owner: true,
            page: Page::Versions,
            cover: "cover.svg".into(),
            artist: "Vera Vale".into(),
            mark: "session.svg".into(),
            notice: String::new(),
            now: self.now,
            alias: "Studio".into(),
            draft: None,
            sending: false,
            active_link: self.rights.is_some(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fake_rights_and_history() {
        let mut h = Home::new();
        h.rights = Some(Rights {
            songs: vec!["s1".into()],
            lossless: true,
            both: false,
            comments: true,
            expires: h.now + DAY,
        });
        h.password = "test".into();
        assert_eq!(h.open("").unwrap_err(), 401);
        h.online = false;
        let m = h.open("test").unwrap();
        assert_eq!((m.songs.len(), m.songs[0].versions.len()), (1, 1));
        assert!(!m.songs[0].versions[0].online);
        h.rights.as_mut().unwrap().lossless = false;
        assert!(h.open("test").unwrap().songs[0].versions[0].lossless.is_none());
        assert!(h.all.songs[1].versions[0].lossless.is_some());
        let p = Post {
            song: "s1".into(),
            version: "s1v3".into(),
            at: 48000,
            until: Some(96000),
            by: "Ada".into(),
            body: "<b>plain</b>".into(),
            parent: None,
        };
        assert!(
            h.record(
                Some("test"),
                Post {
                    version: "s1v2".into(),
                    ..p.clone()
                }
            )
            .is_err()
        );
        h.record(Some("test"), p.clone()).unwrap();
        let note = &h.all.threads[0];
        let comment = note.comment("grant", "s1", &m.songs[0].versions[0]).unwrap();
        assert_eq!((comment.at.seconds, comment.until.unwrap().seconds), (1., 2.));
        h.record(
            Some("test"),
            Post {
                parent: Some(note.id.clone()),
                ..p.clone()
            },
        )
        .unwrap();
        h.all.threads.reverse();
        let local = h.all.project("one", "s1", &comment::Comments::default()).unwrap();
        assert_eq!(local.all().len(), 2);
        assert_eq!(local, h.all.project("one", "s1", &local).unwrap());
        h.all.threads[1].done = true;
        assert!(h.all.project("one", "s1", &local).unwrap().all().iter().any(|c| c.done));
        h.publish(1, "Fourth".into(), String::new());
        assert!(h.open("test").unwrap().threads.is_empty());
        h.rights.as_mut().unwrap().both = true;
        assert_eq!(h.open("test").unwrap().threads.len(), 2);
        h.publish(1, "Fifth".into(), String::new());
        assert!(h.open("test").unwrap().threads.is_empty());
        assert_eq!(h.archived.len(), 2);
        h.rights.as_mut().unwrap().comments = false;
        assert_eq!(
            h.record(
                Some("test"),
                Post {
                    version: h.all.songs[1].versions[0].id.clone(),
                    ..p
                }
            )
            .unwrap_err(),
            403
        );
        h.now += DAY;
        assert_eq!(h.open("test").unwrap_err(), 410);
        h.rights = None;
        assert_eq!(h.open("test").unwrap_err(), 410);
    }
}
