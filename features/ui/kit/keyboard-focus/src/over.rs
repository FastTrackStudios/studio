//! What lies over a window, and so has its editing keys.
//!
//! A menu opened by a press doesn't always take the focus: it stays where
//! the press was, in the arrangement, and Backspace went on to the clips
//! picked there with the menu still open. So the window's one handler of
//! keys asks here first, whoever has the focus.

use std::{
    cell::{Cell, RefCell},
    fmt,
    rc::Rc,
};

/// What covers a window now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Covers {
    /// A menu or a dialog: every key is its own but those that play.
    Menu,
    /// A floating window, opened or pressed last: the keys that edit what's
    /// under it aren't meant for that.
    Window,
}

enum What {
    /// Shut by calling this.
    Menu(Rc<dyn Fn()>),
    /// Whether it's in front: nothing beside it was pressed since.
    Window { front: bool },
}

/// Where the press now going up through the window was first heard.
#[derive(Clone, Copy, Default)]
enum Pressed {
    #[default]
    Beside,
    In(u64),
    /// In what the keys edit, wherever that's drawn: in a floating window too.
    Under,
}

#[derive(Default)]
struct Stack {
    next: Cell<u64>,
    /// In the order they came to the front.
    open: RefCell<Vec<(u64, What)>>,
    pressed: Cell<Pressed>,
}

/// What lies over one window, handed down to everything drawn in it.
#[derive(Clone, Default)]
pub struct Over(Rc<Stack>);

impl PartialEq for Over {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl fmt::Debug for Over {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Over").field(&self.covers()).finish()
    }
}

impl Over {
    fn open(&self, what: What) -> Open {
        let id = self.0.next.get();
        self.0.next.set(id + 1);
        self.0.open.borrow_mut().push((id, what));
        Open { over: self.clone(), id }
    }

    /// A menu or a dialog is open until what's returned is dropped; `close`
    /// shuts it.
    pub fn menu(&self, close: impl Fn() + 'static) -> Open {
        self.open(What::Menu(Rc::new(close)))
    }

    /// A floating window is open, in front, until what's returned is dropped.
    pub fn window(&self) -> Open {
        self.open(What::Window { front: true })
    }

    /// What covers the window now: a menu before a floating window.
    #[must_use]
    pub fn covers(&self) -> Option<Covers> {
        let open = self.0.open.borrow();
        if open.iter().any(|(_, what)| matches!(what, What::Menu(_))) {
            Some(Covers::Menu)
        } else {
            let front = |(_, what): &(u64, What)| matches!(what, What::Window { front: true });
            open.iter().any(front).then_some(Covers::Window)
        }
    }

    /// Shuts the menu opened last. False with none open.
    pub fn close_menu(&self) -> bool {
        // Let go of before it's called: shutting it drops its `Open`.
        let close = self.0.open.borrow().iter().rev().find_map(|(_, what)| match what {
            What::Menu(close) => Some(close.clone()),
            What::Window { .. } => None,
        });
        close.map(|close| close()).is_some()
    }

    /// A press in what the keys edit (the arrangement), on its way up to
    /// [`Over::pressed`].
    pub fn press_under(&self) {
        self.0.pressed.set(Pressed::Under);
    }

    /// A press has come up to the window's root: a floating window it was in
    /// comes to the front, and one anywhere else leaves none there.
    pub fn pressed(&self) {
        let pressed = self.0.pressed.take();
        let mut open = self.0.open.borrow_mut();
        if let Pressed::In(id) = pressed {
            let Some(at) = open.iter().position(|(one, _)| *one == id) else {
                return;
            };
            open.remove(at);
            open.push((id, What::Window { front: true }));
            return;
        }
        for (_, what) in open.iter_mut() {
            if let What::Window { front } = what {
                *front = false;
            }
        }
    }
}

/// Something open over a window, until dropped.
#[derive(Debug)]
#[must_use = "it's no longer over the window once this is dropped"]
pub struct Open {
    over: Over,
    id: u64,
}

impl Open {
    /// A press in this floating window, on its way up to [`Over::pressed`].
    pub fn press(&self) {
        if matches!(self.over.0.pressed.get(), Pressed::Beside) {
            self.over.0.pressed.set(Pressed::In(self.id));
        }
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        self.over.0.open.borrow_mut().retain(|(id, _)| *id != self.id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_menu_covers_the_window_until_it_goes_and_the_last_one_shuts_first() {
        let over = Over::default();
        assert_eq!((over.covers(), over.close_menu()), (None, false));
        let shut = Rc::new(RefCell::new(Vec::new()));
        let opened = |name: &'static str| {
            let shut = shut.clone();
            over.menu(move || shut.borrow_mut().push(name))
        };
        let (first, second) = (opened("first"), opened("second"));
        assert!(over.close_menu());
        drop(second);
        assert_eq!(over.covers(), Some(Covers::Menu), "one is open still");
        assert!(over.close_menu());
        drop(first);
        assert_eq!(*shut.borrow(), ["second", "first"]);
        assert_eq!(over.covers(), None);
    }

    #[test]
    fn a_floating_window_is_in_front_till_something_beside_it_is_pressed() {
        let over = Over::default();
        let effect = over.window();
        assert_eq!(over.covers(), Some(Covers::Window), "as it opens");
        over.pressed();
        assert_eq!(over.covers(), None, "the arrangement was pressed");
        effect.press();
        over.pressed();
        assert_eq!(over.covers(), Some(Covers::Window), "pressed again");
        // An arrangement drawn in a floating window is still the arrangement.
        over.press_under();
        effect.press();
        over.pressed();
        assert_eq!(over.covers(), None);
        let menu = over.menu(|| ());
        effect.press();
        over.pressed();
        assert_eq!(over.covers(), Some(Covers::Menu), "a menu before a window");
        drop(menu);
        drop(effect);
        assert_eq!(over.covers(), None);
    }
}
