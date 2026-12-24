//! Sending a set to the musicians (docs/apps.md, "FastTrackStudio"): a link
//! for each person on its lineup ([`model`]: who, and what a link opens),
//! the Send page ([`view`]), and the page a musician opens from a link
//! ([`mine`]: their part's charts in their key, each song to play along with).

pub mod mine;
pub mod mine_view;
pub mod model;
pub mod view;

#[cfg(test)]
mod tests;
