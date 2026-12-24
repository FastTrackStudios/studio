//! The rigs open at once, as the tabs show them: which are open, in what
//! order, which one the player is on, and which are pinned (heard whatever
//! tab is on). Values and their rules; the host loads and plays them.

/// An open rig's tab, the same for as long as it's open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TabId(pub u32);

/// One open rig.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenRig {
    pub id: TabId,
    /// The rig's name (its file's).
    pub name: String,
    /// It has changes its file hasn't.
    pub unsaved: bool,
    /// Heard whatever tab is on.
    pub pinned: bool,
}

/// The rigs open, in their tabs' order, and the one the player is on.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OpenRigs {
    rigs: Vec<OpenRig>,
    active: Option<TabId>,
    /// The number the next tab gets.
    next: u32,
}

impl OpenRigs {
    /// The rigs, in order.
    #[must_use]
    pub fn rigs(&self) -> &[OpenRig] {
        &self.rigs
    }

    /// The tab the player is on: none only while nothing is open.
    #[must_use]
    pub fn active(&self) -> Option<TabId> {
        self.active
    }

    /// The rig the player is on.
    #[must_use]
    pub fn active_rig(&self) -> Option<&OpenRig> {
        self.active.and_then(|id| self.get(id))
    }

    #[must_use]
    pub fn get(&self, id: TabId) -> Option<&OpenRig> {
        self.rigs.iter().find(|rig| rig.id == id)
    }

    /// The tab rig `name` is open in.
    #[must_use]
    pub fn named(&self, name: &str) -> Option<TabId> {
        self.rigs.iter().find(|rig| rig.name == name).map(|rig| rig.id)
    }

    /// Go to rig `name`: its tab when it's open already, else a new one
    /// after the others.
    pub fn open(&mut self, name: &str) -> TabId {
        let id = self.named(name).unwrap_or_else(|| self.add(name));
        self.active = Some(id);
        id
    }

    /// Rig `name` in a tab after the others, the player left where they are
    /// (on it, when it's the first).
    pub fn add(&mut self, name: &str) -> TabId {
        self.named(name).unwrap_or_else(|| self.add_beside(name))
    }

    /// Rig `name` in a tab of its own, even beside another of that name (a
    /// song brings its own Worship Guitar). The player stays where they are.
    pub fn add_beside(&mut self, name: &str) -> TabId {
        let id = TabId(self.next);
        self.next += 1;
        self.rigs.push(OpenRig {
            id,
            name: name.to_owned(),
            unsaved: false,
            pinned: false,
        });
        self.active.get_or_insert(id);
        id
    }

    /// Go to tab `id`. False: no such tab.
    pub fn show(&mut self, id: TabId) -> bool {
        let there = self.get(id).is_some();
        if there {
            self.active = Some(id);
        }
        there
    }

    /// Close tab `id`. When the player was on it, they go to the next tab,
    /// else the one before.
    pub fn close(&mut self, id: TabId) -> Option<OpenRig> {
        let at = self.rigs.iter().position(|rig| rig.id == id)?;
        let closed = self.rigs.remove(at);
        if self.active == Some(id) {
            self.active = self.rigs.get(at).or(self.rigs.last()).map(|rig| rig.id);
        }
        Some(closed)
    }

    /// Pin tab `id`, or let it go.
    pub fn pin(&mut self, id: TabId, pinned: bool) {
        self.change(id, |rig| rig.pinned = pinned);
    }

    /// Whether tab `id` has changes its file hasn't. True when that's news.
    pub fn set_unsaved(&mut self, id: TabId, unsaved: bool) -> bool {
        let news = self.get(id).is_some_and(|rig| rig.unsaved != unsaved);
        self.change(id, |rig| rig.unsaved = unsaved);
        news
    }

    /// Tab `id` holds rig `name` from now on (renamed, or a song's rig in
    /// its place).
    pub fn rename(&mut self, id: TabId, name: &str) {
        self.change(id, |rig| name.clone_into(&mut rig.name));
    }

    /// The tab `by` along from the one the player is on, round the ends.
    #[must_use]
    pub fn along(&self, by: isize) -> Option<TabId> {
        let at = self.rigs.iter().position(|rig| Some(rig.id) == self.active)?;
        let to = (at as isize + by).rem_euclid(self.rigs.len() as isize) as usize;
        self.rigs.get(to).map(|rig| rig.id)
    }

    /// Whether tab `id` is heard: it's the one on, or pinned.
    #[must_use]
    pub fn heard(&self, id: TabId) -> bool {
        self.active == Some(id) || self.get(id).is_some_and(|rig| rig.pinned)
    }

    /// The tabs in the order their rigs are loaded in: the one the player
    /// is on, the pinned ones, then the rest, so a switch finds them ready.
    #[must_use]
    pub fn loading_order(&self) -> Vec<TabId> {
        let mut order: Vec<&OpenRig> = self.rigs.iter().collect();
        order.sort_by_key(|rig| (self.active != Some(rig.id), !rig.pinned));
        order.into_iter().map(|rig| rig.id).collect()
    }

    fn change(&mut self, id: TabId, change: impl FnOnce(&mut OpenRig)) {
        if let Some(rig) = self.rigs.iter_mut().find(|rig| rig.id == id) {
            change(rig);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(names: &[&str]) -> (OpenRigs, Vec<TabId>) {
        let mut rigs = OpenRigs::default();
        let ids = names.iter().map(|name| rigs.open(name)).collect();
        (rigs, ids)
    }

    #[test]
    fn a_rig_open_already_is_gone_to_not_opened_twice() {
        let (mut rigs, ids) = open(&["Guitar", "Bass"]);
        assert_eq!(rigs.active(), Some(ids[1]));
        assert_eq!(rigs.open("Guitar"), ids[0]);
        assert_eq!((rigs.active(), rigs.rigs().len()), (Some(ids[0]), 2));
    }

    #[test]
    fn a_rig_added_leaves_the_player_where_they_are() {
        let (mut rigs, ids) = open(&["Guitar"]);
        rigs.add("Bass");
        assert_eq!(rigs.active(), Some(ids[0]));
        let mut none = OpenRigs::default();
        let first = none.add("Bass");
        assert_eq!(none.active(), Some(first), "the first one open is the one on");
    }

    #[test]
    fn closing_goes_to_the_next_tab_else_the_one_before_else_none() {
        let (mut rigs, ids) = open(&["A", "B", "C"]);
        rigs.show(ids[1]);
        assert_eq!(rigs.close(ids[1]).map(|rig| rig.name), Some("B".into()));
        assert_eq!(rigs.active(), Some(ids[2]));
        rigs.close(ids[2]);
        assert_eq!(rigs.active(), Some(ids[0]));
        rigs.close(ids[0]);
        assert_eq!(rigs.active(), None);
        assert_eq!(rigs.close(ids[0]), None, "closed already");
    }

    #[test]
    fn closing_another_tab_leaves_the_player_where_they_are() {
        let (mut rigs, ids) = open(&["A", "B"]);
        rigs.close(ids[0]);
        assert_eq!(rigs.active(), Some(ids[1]));
        assert!(!rigs.show(ids[0]), "gone");
        assert_ne!(rigs.open("A"), ids[0], "a tab's number isn't given again");
    }

    #[test]
    fn stepping_goes_round_the_ends() {
        let (mut rigs, ids) = open(&["A", "B", "C"]);
        assert_eq!(rigs.along(1), Some(ids[0]));
        rigs.show(ids[0]);
        assert_eq!(rigs.along(-1), Some(ids[2]));
        assert_eq!(OpenRigs::default().along(1), None);
    }

    #[test]
    fn the_rig_on_and_the_pinned_ones_are_heard_and_loaded_first() {
        let (mut rigs, ids) = open(&["A", "B", "C", "D"]);
        rigs.pin(ids[2], true);
        rigs.show(ids[1]);
        assert_eq!(ids.iter().map(|id| rigs.heard(*id)).collect::<Vec<_>>(), [false, true, true, false]);
        assert_eq!(rigs.loading_order(), [ids[1], ids[2], ids[0], ids[3]]);
        rigs.pin(ids[2], false);
        assert!(!rigs.heard(ids[2]));
    }

    #[test]
    fn unsaved_is_news_once() {
        let (mut rigs, ids) = open(&["A"]);
        assert!(rigs.set_unsaved(ids[0], true));
        assert!(!rigs.set_unsaved(ids[0], true));
        assert!(rigs.active_rig().is_some_and(|rig| rig.unsaved));
    }
}
