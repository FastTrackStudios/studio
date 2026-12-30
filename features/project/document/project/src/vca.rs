//! A dedicated VCA uses existing document fields so its membership, gain,
//! mute and automation round-trip even in versions without the badge.
use super::{Cow, Mixer, ProjectState, TrackId, Vec};
use group::{Family, Role};

impl ProjectState {
    /// An empty control strip with no parent output, leading a VCA-only
    /// group. Audio tracks leading imported VCAs retain their ordinary
    /// mute and solo buttons.
    pub fn vca_control(&self, id: TrackId) -> bool {
        !self.routing.parent_send(id)
            && self
                .groups
                .all()
                .any(|(_, g)| g.linked.len() == 1 && g.role(id, Family::Vca) == Some(Role::Lead))
            && self.items.on(id).next().is_none()
            && !self.tracks.all().iter().any(|track| track.parent == Some(id))
            && self.routing.receives(id).next().is_none()
            && self.routing.sends_from(id).next().is_none()
    }

    /// The fader remains set. Its output follows all controlling mutes.
    pub fn vca_muted(&self, id: TrackId) -> bool {
        self.groups
            .vca_leads(id)
            .into_iter()
            .any(|lead| self.mixer.strip(lead).muted && self.vca_control(lead))
    }

    /// Resolve a solo of a control strip before computing routing, including
    /// folder children, sends and solo-safe tracks. Never store these solos.
    pub fn solo_mix(&self) -> Cow<'_, Mixer> {
        let leads: Vec<_> = self
            .mixer
            .strips()
            .filter_map(|(id, strip)| (strip.soloed && self.vca_control(id)).then_some(id))
            .collect();
        if leads.is_empty() {
            return Cow::Borrowed(&self.mixer);
        }
        let followers = self.tracks.all().iter().filter_map(|track| {
            let above = self.groups.vca_leads(track.id);
            leads.iter().any(|lead| above.contains(lead)).then_some(track.id)
        });
        Cow::Owned(self.mixer.with_solo_followers(followers))
    }
}
