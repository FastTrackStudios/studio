//! The general-purpose components the screens use: button, card, menu,
//! segmented control, select, switch and tabs.
//!
//! Copied as they were from architect-ui (FastTrackStudios/architect 7e36656,
//! `features/ui/architect-ui/src/components/`), which the rewrite does not
//! depend on, without their story functions. They draw with the kit theme's
//! tokens and its `cn`.

mod button;
mod card;
mod menu;
mod menu_find;
mod on_top;
mod segmented_control;
mod select;
mod switch;
mod tabs;
mod told;
mod window_menu;

pub use button::*;
pub use card::*;
pub use menu::*;
pub use on_top::*;
pub use segmented_control::*;
pub use select::*;
pub use switch::*;
pub use tabs::*;
pub use told::*;
pub use window_menu::*;
