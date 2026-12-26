//! Keyflow's screens (docs/apps.md, "Keyflow"): Home and the chart, in the
//! family's window (`app-frame`), configured as Keyflow's:
//!
//! - the toolbar row: the input mode (Text, Note, Duration), the note
//!   values, dot, tie, rest, triplet, the accidentals;
//! - the left panel: the palette ([`palette`], MuseScore's: palettes that
//!   open and shut, searched), inserting at the selection;
//! - the centre: the engraved chart (`notation_view::EngravedPage`), edited
//!   on the page;
//! - the right panel: the chart's Text (typed, engraved as it's typed,
//!   what doesn't read said by line) or the Inspector of what's selected;
//! - the status line: the mode, where the editing is, the errors.
//!
//! On a phone (the shell's phone form, [`arrangement`]) the same window is
//! the shell's: its compact top bar, its foot of five tabs and a round
//! button ([`navigation`]), Home a list of the charts ([`home`]), and the
//! palette, Text and Info as a sheet over the chart ([`phone`]).
//!
//! Every button and key is an [`actions::Action`], one list.

pub mod actions;
pub mod annotate;
pub mod arrangement;
pub mod chart;
pub mod chord_pad;
mod clipboard;
pub mod degree_tints;
pub mod goto;
pub mod handout;
pub mod home;
pub mod import;
pub mod keyboard_in;
pub mod length_pad;
pub mod link;
pub mod live;
pub mod look;
pub mod made_here;
mod mark_pad;
pub mod menu;
pub mod naming;
pub mod navigation;
pub mod notes;
mod now;
pub mod palette;
pub mod parts;
pub mod paste;
pub mod phone;
pub mod piano;
pub mod playback;
pub mod practise;
pub mod remote;
pub mod retime;
pub mod setlists;
pub mod shapes;
pub mod sharing;
pub mod shown;
pub mod state;
pub mod strike;
pub mod supply;
pub mod tabs;
pub mod text_mode;
pub mod theory;
pub mod touch_bar;
pub mod touch_edit;
pub mod transposing;
pub mod turning;
mod typing_line;
pub mod unread;
pub mod window;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_account;
#[cfg(test)]
mod tests_every_edit;
#[cfg(test)]
mod tests_setlists;
