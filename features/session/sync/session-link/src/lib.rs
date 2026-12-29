//! One copy of the project on a carrier: the frames the copies of a
//! session send each other ([`frame`]), what whoever
//! shares it lets in ([`door`]), and what every participant does
//! with them ([`link`]): send what a step changed, say what it has, answer
//! with what another lacks. A window, the engine in the session and a view
//! bench that joins one all use it. Moved from `apps/studio` (its `frame`
//! and `link` modules), unchanged, so the bench joins without the app.

pub mod door;
pub mod frame;
pub mod link;

#[cfg(test)]
mod tests;
