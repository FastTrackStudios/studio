//! Studio and its 3D viewer, two processes (`features/lighting/WIRING.md`,
//! "The 3D stage in Studio's window").
//!
//! Studio starts `stage-viz --embed <socket>` and listens on that Unix
//! socket; the viewer connects, and from then on they talk in [`wire`]'s
//! messages, a JSON object a line. The viewer draws into shared memory
//! ([`ring`]: a few slots of RGBA pixels), says which slot holds a new
//! frame, and Studio uploads that slot to its own GPU and hands it back.
//! The lights reach the viewer as they reach any receiver, sACN from the
//! engine's DMX output, on a loopback port the viewer bound; [`route`] adds
//! that destination to each universe's output and takes it out again.
//!
//! [`viewer`] is Studio's side of it all: one viewer process at a time,
//! started, routed, restarted and stopped on a thread of its own.
//!
//! Either side ending ends the link: the viewer exits when the socket
//! closes (Studio gone, or done with it), and Studio sees a viewer that
//! died as the socket closing and the process exiting.

pub mod fake;
pub mod feed;
pub mod ring;
pub mod route;
pub mod viewer;
pub mod wire;
