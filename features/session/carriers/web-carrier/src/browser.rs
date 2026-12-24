//! A page's side in a browser: the WebSocket, kept by the page (a browser
//! has one thread; the socket isn't `Send`), feeding its [`WebCarrier`] as
//! frames arrive. The page calls [`Socket::flush`] after it sends
//! (`RigDial::poll`), which writes what is queued.

use carrier::PeerId;
use js_sys::{ArrayBuffer, Date, Promise, Uint8Array};
use wasm_bindgen::{JsCast, prelude::*};
use web_sys::{BinaryType, CloseEvent, MessageEvent, WebSocket};

use crate::WebCarrier;
use crate::wire::{Down, Hello};

/// How long the gateway has to open and let the page in.
const ANSWER_MS: f64 = 6000.0;

/// The page's socket into a gateway. Dropping it closes the connection.
pub struct Socket {
    socket: WebSocket,
    carrier: WebCarrier,
    _message: Closure<dyn FnMut(MessageEvent)>,
    _close: Closure<dyn FnMut(CloseEvent)>,
}

impl Drop for Socket {
    fn drop(&mut self) {
        self.socket.set_onmessage(None);
        self.socket.set_onclose(None);
        // Already closing or closed is the same to a page leaving.
        let _ = self.socket.close();
    }
}

impl Socket {
    /// Send what the carrier has queued. False once the connection has ended.
    pub fn flush(&self) -> bool {
        if self.socket.ready_state() != WebSocket::OPEN {
            return false;
        }
        for frame in self.carrier.take_outgoing() {
            if self.socket.send_with_u8_array(&frame).is_err() {
                return false;
            }
        }
        true
    }

    /// Ask the gateway for a pong now (the control link's round trip).
    pub fn ping(&self) {
        self.carrier.ping(Date::now());
        self.flush();
    }
}

fn frame_of(event: &MessageEvent) -> Option<Vec<u8>> {
    let buffer: ArrayBuffer = event.data().dyn_into().ok()?;
    Some(Uint8Array::new(&buffer).to_vec())
}

async fn sleep(ms: i32) {
    let promise = Promise::new(&mut |done, _| {
        if let Some(window) = web_sys::window() {
            // A page with no window can't wait: it goes on at once.
            let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(&done, ms);
        }
    });
    // A timer's promise doesn't fail.
    let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
}

/// Into the relay behind the gateway at `url` (`wss://…`), as `me`, with
/// `pass`: the carrier, and the socket the page keeps.
///
/// # Errors
///
/// The socket couldn't open, or the gateway turned the page away (its words).
pub async fn open(url: &str, me: PeerId, pass: &str) -> Result<(WebCarrier, Socket), String> {
    let socket = WebSocket::new(url).map_err(|why| format!("{url}: {why:?}"))?;
    socket.set_binary_type(BinaryType::Arraybuffer);
    // Until the welcome, frames wait here; the carrier exists only once the gateway says who it is.
    let first: std::rc::Rc<std::cell::RefCell<Option<Result<WebCarrier, String>>>> = std::rc::Rc::default();
    let carrier_slot: std::rc::Rc<std::cell::RefCell<Option<WebCarrier>>> = std::rc::Rc::default();
    let message = {
        let (first, carrier_slot) = (first.clone(), carrier_slot.clone());
        Closure::<dyn FnMut(MessageEvent)>::new(move |event: MessageEvent| {
            let Some(frame) = frame_of(&event) else { return };
            if let Some(carrier) = carrier_slot.borrow().as_ref() {
                carrier.heard(&frame, Date::now());
                return;
            }
            let said = match Down::decode(&frame) {
                Some(Down::Welcome { me, max }) => Ok(WebCarrier::welcomed(me, max)),
                Some(Down::Refused(why)) => Err(why),
                _ => return,
            };
            if let Ok(carrier) = &said {
                *carrier_slot.borrow_mut() = Some(carrier.clone());
            }
            *first.borrow_mut() = Some(said);
        })
    };
    let close = {
        let (first, carrier_slot) = (first.clone(), carrier_slot.clone());
        Closure::<dyn FnMut(CloseEvent)>::new(move |event: CloseEvent| {
            let why = if event.reason().is_empty() {
                "the connection closed".to_owned()
            } else {
                event.reason()
            };
            match carrier_slot.borrow().as_ref() {
                Some(carrier) => carrier.closed(&why),
                None => {
                    first
                        .borrow_mut()
                        .get_or_insert(Err(format!("{why} (is Signal serving its rig there?)")));
                }
            }
        })
    };
    socket.set_onmessage(Some(message.as_ref().unchecked_ref()));
    socket.set_onclose(Some(close.as_ref().unchecked_ref()));
    let hello = serde_json::to_string(&Hello {
        peer: me.0,
        pass: pass.to_owned(),
    })
    .map_err(|why| why.to_string())?;
    let started = Date::now();
    let mut said_hello = false;
    loop {
        if let Some(said) = first.borrow_mut().take() {
            let carrier = said?;
            return Ok((
                carrier.clone(),
                Socket {
                    socket,
                    carrier,
                    _message: message,
                    _close: close,
                },
            ));
        }
        if !said_hello && socket.ready_state() == WebSocket::OPEN {
            socket.send_with_str(&hello).map_err(|why| format!("{why:?}"))?;
            said_hello = true;
        }
        if Date::now() - started > ANSWER_MS {
            return Err(format!("{url} didn't answer"));
        }
        sleep(10).await;
    }
}
