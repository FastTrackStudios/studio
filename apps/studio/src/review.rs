//! Who writes a comment in this window.

use comment::Writer;
use dioxus::prelude::*;

use crate::screen::Screen;

/// Whom a comment written here is by: the person whose account this window,
/// or else this device, is on; signed out, whoever is at this computer.
pub(crate) fn use_writer(screen: &Screen) -> Memo<Writer> {
    let (signed_in, signed_out) = use_hook(|| {
        let studio = screen.platform.studio.borrow();
        (studio.signed_in.clone(), studio.signed_out())
    });
    let known = crate::machines::use_known();
    use_memo(move || {
        let by_account = signed_in.clone().or_else(|| known.read().me.clone());
        by_account.unwrap_or_else(|| signed_out.clone())
    })
}
