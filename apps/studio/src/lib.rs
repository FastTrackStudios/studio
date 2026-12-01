//! Studio, the app: one window holding the transport, the arrangement and
//! the mixer, editing one project with everyone else in the session.
//!
//! - [`studio::Studio`]: one person's state, outside reactive state: their
//!   copy of the project, their presence and view, everyone else's
//!   presence, and the one [`studio::Studio::execute`] every edit goes to.
//! - [`hub::Hub`]: the engine in the session, following the project.
//! - [`frame`] and [`link`]: what copies send each other, and the version
//!   exchange that repairs whatever was lost.
//! - [`screen`]: the window, drawn from signals that each change only when
//!   their value does, and [`meter`]: how it's performing.

pub mod frame;
pub mod hub;
pub mod keys;
pub mod link;
pub mod meter;
pub mod screen;
pub mod studio;
