//! The plug-in editors' shared side (old Studio's `plugin-ui` `stack::host`
//! and `editor_form`, moved as is): the FX stack's editor (the focused stage,
//! adding and removing stages, the chip strip) and the editor form a session
//! persists. The stack's params and `StackHost` are `plugin_core::fx::stack_host`.

//! All of it is behind `editor` (nice-plug-dioxus, whose dioxus-native
//! builds Blitz's network stack and so needs OpenSSL, which this workspace's
//! dev shell does not carry yet).

#[cfg(feature = "editor")]
pub mod editor_form;
#[cfg(feature = "editor")]
pub mod stack_host;
