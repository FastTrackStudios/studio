//! Taking a patch from another profile into the one loaded (the
//! Browser's Profiles): a menu of its patches by stack, then where it goes
//! (into one of this profile's stacks, or a new stack named as its own).
//! Each a `ProfileEdit` given the patch: ruled, kept and undoable.

use signal_performance::{Patch, PatchFrom, Profile, ProfileEdit, Stack, free_name};

use super::menu::{Item, Picked};

const INTO: &str = "into:";
const NEW_STACK: &str = "new_stack";

/// The patches of `source` to take, by stack.
#[must_use]
pub fn source_items(source: &Profile) -> Vec<Item> {
    let mut items = Vec::new();
    for (s, stack) in source.stacks.iter().enumerate() {
        items.push(Item::head(stack.name.clone()));
        items.extend(
            stack
                .patches
                .iter()
                .enumerate()
                .map(|(p, patch)| Item::run(format!("{s}/{p}"), patch.name.clone())),
        );
    }
    items
}

/// The patch a pick in [`source_items`] takes, with its stack.
#[must_use]
pub fn source_picked<'a>(source: &'a Profile, picked: &Picked) -> Option<(&'a Stack, &'a Patch)> {
    let (s, p) = picked.id.split_once('/')?;
    let stack = source.stacks.get(s.parse::<usize>().ok()?)?;
    Some((stack, stack.patches.get(p.parse::<usize>().ok()?)?))
}

/// Where `patch` (of `from`, a stack of another profile) can go in `loaded`.
#[must_use]
pub fn target_items(loaded: &Profile, from: &Stack, patch: &Patch) -> Vec<Item> {
    let mut items = vec![Item::head(format!("Add {} into", patch.name))];
    items.extend(
        loaded
            .stacks
            .iter()
            .map(|stack| Item::run(format!("{INTO}{}", stack.id.0), stack.name.clone())),
    );
    items.push(Item::Sep);
    let names: Vec<&str> = loaded.stacks.iter().map(|s| s.name.as_str()).collect();
    items.push(Item::run(NEW_STACK, format!("A new stack, {}", free_name(&from.name, &names))));
    items
}

/// The edit a pick in [`target_items`] makes: the patch into a stack (named
/// apart from its patches), or a new stack holding it.
#[must_use]
pub fn target_picked(loaded: &Profile, from: &Stack, patch: &Patch, picked: &Picked) -> Option<ProfileEdit> {
    if picked.id == NEW_STACK {
        let names: Vec<&str> = loaded.stacks.iter().map(|s| s.name.as_str()).collect();
        return Some(ProfileEdit::NewStack {
            name: free_name(&from.name, &names),
            colour: from.colour.clone(),
            from: PatchFrom::Given(patch.clone()),
        });
    }
    let id = picked.id.strip_prefix(INTO)?;
    let stack = loaded.stacks.iter().find(|s| s.id.0 == id)?;
    let names: Vec<&str> = stack.patches.iter().map(|q| q.name.as_str()).collect();
    Some(ProfileEdit::NewPatch {
        stack: stack.id.clone(),
        name: free_name(&patch.name, &names),
        from: PatchFrom::Given(patch.clone()),
    })
}

#[cfg(test)]
mod tests {
    use signal_performance::{worship_bass, worship_guitar};

    use super::*;

    fn picked(id: &str) -> Picked {
        Picked {
            id: id.to_owned(),
            text: String::new(),
        }
    }

    fn done(p: &Profile, edit: Option<ProfileEdit>) -> Profile {
        let mut next = p.clone();
        next.edit(edit.expect("an edit")).expect("done");
        next.validate().expect("valid");
        next
    }

    #[test]
    fn a_patch_of_another_profile_goes_into_a_stack_or_a_new_one() {
        let (loaded, other) = (worship_guitar("/c"), worship_bass("/c"));
        let (from, patch) = source_picked(&other, &picked("0/0")).expect("its first patch");
        assert_eq!(
            (from.name.as_str(), patch.name.as_str()),
            (other.stacks[0].name.as_str(), other.stacks[0].patches[0].name.as_str())
        );
        assert!(
            source_items(&other)
                .iter()
                .any(|item| matches!(item, Item::Run { id, .. } if id == "0/0"))
        );
        let into = done(
            &loaded,
            target_picked(&loaded, from, patch, &picked(&format!("{INTO}{}", loaded.stacks[1].id.0))),
        );
        assert_eq!(
            into.stacks[1].patches.last().map(|q| &q.chain),
            Some(&patch.chain),
            "the same sound"
        );
        let new = done(&loaded, target_picked(&loaded, from, patch, &picked(NEW_STACK)));
        let stack = new.stacks.last().expect("a new stack");
        assert_eq!((stack.colour.as_str(), stack.patches.len()), (from.colour.as_str(), 1));
        assert_eq!(
            target_items(&loaded, from, patch).len(),
            loaded.stacks.len() + 3,
            "head, every stack, a rule, new stack"
        );
        assert_eq!(source_picked(&other, &picked("9/9")), None);
        assert_eq!(target_picked(&loaded, from, patch, &picked("into:nowhere")), None);
    }

    #[test]
    fn a_name_its_stack_has_already_is_counted_up() {
        let loaded = worship_guitar("/c");
        let from = &loaded.stacks[0];
        let patch = &from.patches[0];
        let edit = target_picked(&loaded, from, patch, &picked(&format!("{INTO}{}", from.id.0)));
        assert!(matches!(edit, Some(ProfileEdit::NewPatch { ref name, .. }) if *name == format!("{} 2", patch.name)));
        assert!(
            matches!(target_picked(&loaded, from, patch, &picked(NEW_STACK)), Some(ProfileEdit::NewStack { ref name, .. }) if *name == format!("{} 2", from.name))
        );
    }
}
