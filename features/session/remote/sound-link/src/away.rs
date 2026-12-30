//! The listener's end.

use std::{collections::VecDeque, time::Duration};

use iroh::{
    Endpoint, EndpointAddr,
    endpoint::{Connection, ConnectionError, RecvStream, SendStream},
};
use sound_stream::{
    Depth, Packet, Sorter,
    message::{From, Home, Listener},
};

use crate::{
    Line, LinkError, SOUND,
    home::NOT_LET_IN,
    line,
    wire::{self, Messages},
};

/// What can be said to home while [`Ear::next`] waits for sound.
pub struct Mouth {
    connection: Connection,
    pub(crate) sending: SendStream,
    bytes: Vec<u8>,
}

/// What comes from home.
pub struct Ear {
    /// The line ends with the endpoint, so it's kept.
    _endpoint: Endpoint,
    connection: Connection,
    receiving: Messages<RecvStream>,
    rate: u32,
    /// What came by either way, once and in order.
    sorter: Sorter,
    ready: VecDeque<Packet>,
}

/// Something heard from home.
#[derive(Debug, Clone, PartialEq)]
pub enum Heard {
    Sound(Packet),
    /// To [`Mouth::ask`]: home's device clock as it answered.
    Clock {
        number: u32,
        clock: u64,
    },
}

/// Listen to the machine at `home`, sent as exactly as `depth`, from where
/// `from` says once it knows how long the line's round trip is.
///
/// # Errors
///
/// [`LinkError::Unreachable`] when it doesn't answer, [`LinkError::NotLetIn`]
/// when it won't have this device.
pub async fn listen(
    endpoint: &Endpoint,
    home: impl Into<EndpointAddr>,
    depth: Depth,
    from: impl FnOnce(Duration) -> From,
) -> Result<(Ear, Mouth), LinkError> {
    let unreachable = |why: String| LinkError::Unreachable { why };
    let connection = endpoint.connect(home, SOUND).await.map_err(|why| unreachable(why.to_string()))?;
    let (sending, receiving) = connection.open_bi().await.map_err(|why| ended(&connection, wire::dropped(why)))?;
    let mut mouth = Mouth {
        connection: connection.clone(),
        sending,
        bytes: Vec::new(),
    };
    let from = from(line(&connection).map_or(Duration::ZERO, |line| line.round_trip));
    mouth.say(Listener::Send { depth, from }).await?;
    let mut ear = Ear {
        _endpoint: endpoint.clone(),
        connection,
        receiving: Messages::new(receiving),
        rate: 0,
        sorter: Sorter::default(),
        ready: VecDeque::new(),
    };
    match ear.message().await? {
        Some(Home::Opened { rate }) if rate > 0 => ear.rate = rate,
        _ => return Err(sound_stream::StreamError::Garbled.into()),
    }
    Ok((ear, mouth))
}

impl Ear {
    /// Frames a second.
    #[must_use]
    pub fn rate(&self) -> u32 {
        self.rate
    }

    #[must_use]
    pub fn line(&self) -> Option<Line> {
        line(&self.connection)
    }

    /// What comes next, in the order it was sent; none when home is done.
    /// Whoever waits for it may stop waiting at any time and lose nothing.
    ///
    /// # Errors
    ///
    /// Why the line ended, if home didn't end it.
    pub async fn next(&mut self) -> Result<Option<Heard>, LinkError> {
        loop {
            if let Some(packet) = self.ready.pop_front() {
                return Ok(Some(Heard::Sound(packet)));
            }
            let connection = self.connection.clone();
            let next = tokio::select! {
                biased;
                // The line's end is the stream's to tell.
                Ok(bytes) = connection.read_datagram() => {
                    let Home::Sound(packet) = Home::read(&bytes)? else {
                        return Err(sound_stream::StreamError::Garbled.into());
                    };
                    self.sorter.alone(packet, &mut self.ready);
                    continue;
                }
                next = self.message() => next?,
            };
            match next {
                None => return Ok(None),
                Some(Home::Sound(packet)) => self.sorter.in_order(packet, &mut self.ready),
                Some(Home::Clock { number, clock }) => return Ok(Some(Heard::Clock { number, clock })),
                Some(Home::Opened { .. }) => return Err(sound_stream::StreamError::Garbled.into()),
            }
        }
    }

    async fn message(&mut self) -> Result<Option<Home>, LinkError> {
        let next = self.receiving.next(Packet::MOST_BYTES).await;
        let Some(bytes) = next.map_err(|why| ended(&self.connection, why))? else {
            return Ok(None);
        };
        Ok(Some(Home::read(bytes)?))
    }
}

impl Mouth {
    /// Ask to be sent it as exactly as `depth` from now on.
    ///
    /// # Errors
    ///
    /// When the line has ended.
    pub async fn choose(&mut self, depth: Depth) -> Result<(), LinkError> {
        self.say(Listener::Send {
            depth,
            from: From::default(),
        })
        .await
    }

    /// Ask what time it is on home's device clock.
    ///
    /// # Errors
    ///
    /// When the line has ended.
    pub async fn ask(&mut self, number: u32) -> Result<(), LinkError> {
        self.say(Listener::Asked { number }).await
    }

    /// Tell home which of its frames is leaving the speakers now: it's how
    /// both ends know the delay.
    ///
    /// # Errors
    ///
    /// When the line has ended.
    pub async fn heard(&mut self, clock: u64) -> Result<(), LinkError> {
        self.say(Listener::Heard { clock }).await
    }

    pub(crate) async fn say(&mut self, message: Listener) -> Result<(), LinkError> {
        self.bytes.clear();
        message.write(&mut self.bytes);
        let said = self.sending.write_all(&self.bytes).await;
        said.map_err(|why| ended(&self.connection, wire::dropped(why)))
    }
}

/// Why it ended: `why`, unless home said it won't have this device.
fn ended(connection: &Connection, why: LinkError) -> LinkError {
    match connection.close_reason() {
        Some(ConnectionError::ApplicationClosed(close)) if close.error_code == NOT_LET_IN.into() => LinkError::NotLetIn,
        _ => why,
    }
}
