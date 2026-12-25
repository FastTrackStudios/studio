//! Where the set is playing, for Chart, Lyrics and the progress bar: one
//! [`ShowPlayer`] decides it, and the page reads its position each frame.
//!
//! - [`ClockPlayer`]: no sound, the clock alone (a set read along with,
//!   the harness). What the web's audio engine replaces: it is a
//!   `ShowPlayer` too (`docs/web.md`).
//! - [`RemotePlayer`]: another device plays (holds Tracks); this browser
//!   is a controller. Its positions arrive over a WebSocket and the
//!   presses go back as [`ShowAction`]s.

use std::cell::RefCell;
use std::rc::Rc;

use show_position::{ShowAction, ShowError, ShowPlayer, ShowPosition};

/// Milliseconds on this page's clock (`performance.now()` in a browser).
pub fn now_ms() -> f64 {
    thread_local! {
        // layout:allow(static) the page's clock's zero, set once
        static ZERO: web_time::Instant = web_time::Instant::now();
    }
    ZERO.with(|zero| zero.elapsed().as_secs_f64() * 1_000.0)
}

/// The clock alone: actions applied here, positions moving with the clock.
#[derive(Default)]
pub struct ClockPlayer {
    at: RefCell<ShowPosition>,
}

impl ShowPlayer for ClockPlayer {
    fn act(&self, action: &ShowAction) -> Result<(), ShowError> {
        let next = self.at.borrow().apply(action, now_ms())?;
        *self.at.borrow_mut() = next;
        Ok(())
    }

    fn position(&self) -> ShowPosition {
        self.at.borrow().clone()
    }

    fn renumbered(&self, to: usize) {
        if let Some(song) = &mut self.at.borrow_mut().song {
            song.song = to;
        }
    }
}

/// Another device plays; this one follows it and sends it presses.
pub struct RemotePlayer {
    at: Rc<RefCell<ShowPosition>>,
    #[cfg(target_arch = "wasm32")]
    socket: web_sys::WebSocket,
    #[cfg(target_arch = "wasm32")]
    _heard: wasm_bindgen::closure::Closure<dyn FnMut(web_sys::MessageEvent)>,
}

impl RemotePlayer {
    /// Following the device at WebSocket `url`: each message a JSON
    /// [`ShowPosition`] in its clock, taken as of when it arrives (a
    /// LAN's or the internet's few ms; `transport-sync`'s clock estimate
    /// closes that later).
    #[cfg(target_arch = "wasm32")]
    pub fn connect(url: &str) -> Result<RemotePlayer, String> {
        use wasm_bindgen::JsCast as _;
        let socket = web_sys::WebSocket::new(url).map_err(|why| format!("{url}: {why:?}"))?;
        let at = Rc::new(RefCell::new(ShowPosition::default()));
        let hearing = at.clone();
        let heard = wasm_bindgen::closure::Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |event: web_sys::MessageEvent| {
            if let Some(text) = event.data().as_string()
                && let Ok(position) = serde_json::from_str::<ShowPosition>(&text)
            {
                *hearing.borrow_mut() = restamped(&position, now_ms());
            }
        });
        socket.set_onmessage(Some(heard.as_ref().unchecked_ref()));
        Ok(RemotePlayer { at, socket, _heard: heard })
    }
}

/// `position` as of `now` on this clock: where it is now, stamped now.
pub fn restamped(position: &ShowPosition, now: f64) -> ShowPosition {
    ShowPosition {
        seconds: position.seconds,
        stamp: now,
        ..position.clone()
    }
}

impl ShowPlayer for RemotePlayer {
    fn act(&self, action: &ShowAction) -> Result<(), ShowError> {
        // Checked here first, so a press that can't do anything says why.
        self.at.borrow().apply(action, now_ms())?;
        #[cfg(target_arch = "wasm32")]
        if let Ok(text) = serde_json::to_string(action) {
            let _ = self.socket.send_with_str(&text);
        }
        Ok(())
    }

    fn position(&self) -> ShowPosition {
        self.at.borrow().clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use show_position::SongOf;

    #[test]
    fn the_clock_player_applies_presses_and_plays_on() {
        let player = ClockPlayer::default();
        assert_eq!(player.act(&ShowAction::Play), Err(ShowError::NothingOpen));
        player
            .act(&ShowAction::PlayFrom {
                song: SongOf {
                    setlist: "s".into(),
                    song: 1,
                },
                seconds: 2.0,
            })
            .unwrap();
        let at = player.position();
        assert!(at.playing && at.at(at.stamp + 500.0) == 2.5);
    }

    #[test]
    fn a_heard_position_is_taken_as_of_now() {
        let heard = ShowPosition {
            seconds: 12.0,
            stamp: 99_999.0,
            playing: true,
            ..ShowPosition::default()
        };
        let here = restamped(&heard, 5.0);
        assert_eq!((here.at(1_005.0), here.playing), (13.0, true));
    }
}
