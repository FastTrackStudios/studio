//! The file's groups and buses as a [`TrackTemplate`]: every group a
//! template track in the order names are tried (each folder before what's
//! in it), then every bus, each inside its parent bus; a group's `bus`
//! its [`TemplateTrack::routes_to`].

use mixer::Look;
use track_template::{TemplateKey, TemplateTrack, TrackTemplate, Vocabulary};

use crate::file::{Golden, Group};

/// Why the file's groups and buses don't make a template.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum TemplateProblem {
    #[error("{group} feeds {bus}, which isn't one of the buses")]
    NoSuchBus { group: String, bus: String },
    #[error("bus {bus} is inside {parent}, which isn't a bus before it")]
    NoSuchParent { bus: String, parent: String },
}

fn track(group: &Group, parent: Option<TemplateKey>) -> TemplateTrack {
    TemplateTrack {
        parent,
        patterns: group.patterns.clone(),
        exclude: group.exclude.clone(),
        priority: group.priority,
        requires_parent_match: group.requires_parent_match,
        transparent: group.transparent,
        look: Look {
            color: group.color,
            icon: group.icon.clone(),
            notes: None,
        },
        vocabulary: Vocabulary {
            prefix: group.prefix.clone(),
            inherit_prefix: group.inherit_prefix,
            blocked_prefixes: group.blocked_prefixes.clone(),
            uses: group.uses.clone(),
            fields: group.fields.clone(),
            descriptors: group.descriptors.clone(),
            collection: group.collection.clone(),
            defaults: group.defaults.clone(),
            grouping: group.grouping.clone(),
            nest_secondary_mics: group.nest_secondary_mics,
            band: group.band.clone(),
        },
        ..TemplateTrack::new(group.name.clone())
    }
}

impl Golden {
    /// The groups and buses as a template.
    pub fn template(&self) -> Result<TrackTemplate, TemplateProblem> {
        let mut tracks: Vec<TemplateTrack> = Vec::new();
        let mut feeds: Vec<(usize, String)> = Vec::new();
        fn add(group: &Group, parent: Option<TemplateKey>, tracks: &mut Vec<TemplateTrack>, feeds: &mut Vec<(usize, String)>) {
            let at = tracks.len();
            tracks.push(track(group, parent));
            if let Some(bus) = &group.bus {
                feeds.push((at, bus.clone()));
            }
            for child in &group.groups {
                add(child, Some(TemplateKey(at as u32)), tracks, feeds);
            }
        }
        for group in self.groups.iter().filter(|group| !group.metadata_only) {
            add(group, None, &mut tracks, &mut feeds);
        }
        let first_bus = tracks.len();
        for bus in &self.buses {
            let parent = match &bus.parent {
                None => None,
                Some(parent) => {
                    let at = self
                        .buses
                        .iter()
                        .position(|other| other.name == *parent)
                        .filter(|at| first_bus + at < tracks.len());
                    Some(TemplateKey(
                        at.ok_or_else(|| TemplateProblem::NoSuchParent {
                            bus: bus.name.clone(),
                            parent: parent.clone(),
                        })? as u32
                            + first_bus as u32,
                    ))
                }
            };
            tracks.push(TemplateTrack {
                parent,
                patterns: Vec::new(),
                aliases: bus.aliases.clone(),
                look: Look {
                    color: bus.color,
                    icon: None,
                    notes: None,
                },
                ..TemplateTrack::new(bus.name.clone())
            });
        }
        for (at, bus) in feeds {
            let to = self
                .buses
                .iter()
                .position(|each| each.name == bus)
                .ok_or_else(|| TemplateProblem::NoSuchBus {
                    group: tracks[at].name.clone(),
                    bus: bus.clone(),
                })?;
            tracks[at].routes_to = Some(TemplateKey((first_bus + to) as u32));
        }
        Ok(TrackTemplate {
            name: self.name.clone(),
            tracks,
            metadata: self.metadata.clone(),
        })
    }
}
