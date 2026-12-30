//! What the launcher may show while a computer is asleep. A refusal, unlike
//! a timeout, removes its rows. The account and pairings decide what stays.
use std::collections::{BTreeMap, BTreeSet};

use home_machine::desk::Listing;
use launcher_model::{OnDevice, SessionCard};
use launcher_view::OtherList;
use serde::{Deserialize, Serialize};

use crate::Known;

#[derive(Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct Library {
    rows: BTreeMap<String, Vec<Listing>>,
    #[serde(skip)]
    online: BTreeSet<String>,
}

impl Library {
    pub fn retain(&mut self, known: &Known) {
        let offers = |key: &String| known.computers.iter().any(|machine| machine.offers && machine.key == *key);
        self.rows.retain(|key, _| offers(key));
        self.online.retain(offers);
    }

    pub fn refused(&mut self, key: &str) {
        self.rows.remove(key);
        self.online.remove(key);
    }

    pub fn heard(&mut self, key: &str, rows: Option<Vec<Listing>>) {
        if let Some(rows) = rows {
            self.online.insert(key.into());
            self.rows.insert(key.into(), rows);
        } else {
            self.online.remove(key);
        }
    }

    pub fn list(&self, known: &Known, opening: Option<&(String, u64)>) -> OtherList {
        let there = known.there.as_ref().filter(|there| there.inside);
        let mut list = OtherList {
            current: there.and_then(|there| Some((there.key.clone(), there.open_id?))),
            problem: known.problem.clone(),
            ..Default::default()
        };
        for machine in known.computers.iter().filter(|machine| machine.offers) {
            let key = &machine.key;
            let online = self.online.contains(key);
            if online {
                list.places.push((key.clone(), machine.name.clone()));
            }
            let current = there.filter(|there| there.key == *key);
            let mut rows = self.rows.get(key).cloned().unwrap_or_default();
            if let Some(there) = current
                && let (Some(id), Some(name)) = (there.open_id, &there.open)
                && !rows.iter().any(|row| row.project.id == id)
            {
                rows.insert(
                    0,
                    home_machine::desk::Offered {
                        id,
                        name: name.clone(),
                        at_ms: 0,
                    }
                    .into(),
                );
            }
            for row in rows {
                let project = row.project.id;
                let device = OnDevice {
                    key: key.clone(),
                    name: machine.name.clone(),
                    project,
                    online: online || current.is_some(),
                    open: current.map_or(online && row.open, |there| there.open_id == Some(project)),
                    opening: opening.is_some_and(|(at, id)| at == key && *id == project),
                };
                list.rows.push(SessionCard {
                    path: format!("device:{key}:{project}"),
                    folders: row.folders,
                    title: row.project.name,
                    artist: row.artist,
                    saved: i64::try_from(row.project.at_ms).unwrap_or_default(),
                    device: Some(device),
                    song_id: row.song,
                    revision: row.revision,
                    ..Default::default()
                });
            }
        }
        list
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use home_machine::{desk::Offered, machines::Machine};

    #[test]
    fn only_a_timeout_keeps_a_computers_songs() {
        let known = Known {
            computers: vec![Machine {
                key: "key".into(),
                name: "Desk".into(),
                offers: true,
                named_itself: false,
                may: Default::default(),
                by_account: None,
            }],
            ..Default::default()
        };
        let mut cache = Library::default();
        let songs = || {
            Some(vec![
                Offered {
                    id: 4,
                    name: "Song".into(),
                    at_ms: 1,
                }
                .into(),
            ])
        };
        cache.heard("key", songs());
        let ready = cache.list(&known, Some(&("key".into(), 4)));
        assert_eq!(ready.places.len(), 1);
        assert!(ready.rows[0].device.as_ref().is_some_and(|d| d.online && d.opening));
        cache.heard("key", None);
        let asleep = cache.list(&known, None);
        assert!(asleep.places.is_empty());
        assert!(asleep.rows[0].device.as_ref().is_some_and(|d| !d.online));
        cache.heard("key", songs());
        cache.refused("key");
        let refused = cache.list(&known, None);
        assert!(refused.places.is_empty() && refused.rows.is_empty());
        cache.heard("key", songs());
        cache.retain(&Known::default());
        assert!(cache.list(&known, None).rows.is_empty());
    }
}
