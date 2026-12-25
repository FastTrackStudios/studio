//! One setlist, the same in every app: each app's own test makes it with
//! its pages and leaves the file [`TEXT`], and opens [`TEXT`] and a song
//! of it. So a setlist made in any of them opens in the others.
//!
//! The songs are the made-up library's (`library-bundle`).

/// The setlist's name, its day, and the file it's kept in.
pub const NAME: &str = "Evening";
pub const DAY: &str = "2026-12-27";
pub const FILE: &str = "Evening.setlist";
pub const ID: &str = "evening_2026-12-27";

/// Its songs, by id and title, in order; the second is played in D.
pub const SONGS: [(&str, &str); 2] = [("paper-boats", "Paper Boats"), ("harbor-lights", "Harbor Lights")];

/// The file, as every app writes it.
pub const TEXT: &str = include_str!("evening.setlist");

/// Someone at an app's window. What's pressed is waited for.
pub trait Person {
    fn press(&mut self, selector: &str);
    /// The row of a song, by its title, on its words.
    fn press_song(&mut self, title: &str);
    /// A key by its name ("End"), or a letter.
    fn key(&mut self, name: &str);
    fn has(&self, selector: &str) -> bool;
}

/// The New set sheet, up already, filled in and pressed.
pub fn name_it(person: &mut impl Person) {
    person.press("[data-set-field=Title]");
    typed(person, NAME);
    person.press("[data-set-field=Date]");
    person.key("End");
    for _ in 0..DAY.len() {
        person.key("Backspace");
    }
    typed(person, DAY);
    person.press("[data-set-press=make]");
}

/// Its songs, put in on its page, and the second one's key.
pub fn fill_it(person: &mut impl Person) {
    person.press("[data-set-press=add-songs]");
    for (id, _) in SONGS {
        person.press(&format!("[data-set-add={id}]"));
    }
    person.press("[data-set-press=done]");
    // In the song's own sheet: a narrow row has no key to press.
    person.press("[data-set-edit=\"2\"]");
    person.press("[data-set-key=D]");
}

fn typed(person: &mut impl Person, words: &str) {
    for letter in words.chars() {
        person.key(&letter.to_string());
    }
}

/// `text`, a file an app wrote, is [`TEXT`].
pub fn is_it(text: &str) {
    assert_eq!(text, TEXT, "every app writes the same file");
}
