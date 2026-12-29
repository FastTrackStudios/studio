//! This device's end of everything: one endpoint and one key.

use std::{sync::Arc, time::Duration};

use iroh::{
    Endpoint, RelayConfig, RelayMap, RelayMode, RelayUrl, SecretKey, endpoint::QuicTransportConfig, endpoint::QuicTransportConfigBuilder,
    endpoint::presets,
};

use crate::{LinkError, steady::Steady};

/// Our own relay (FastTrackStudios/infra, `modules/services/relay.nix`).
pub const OUR_RELAY: &str = "https://relay.fasttrackstudio.app";

/// How the endpoint reaches others.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reach {
    /// Anywhere: directly, or through one of these relays. With `public`,
    /// n0's relays too, after them, and its directory: told where this device
    /// is, and asked where another is. Without it nobody else is told or asked
    /// anything.
    Anywhere { relays: Vec<String>, public: bool },
    /// Only through one of these relays, never directly: slower, but the
    /// other end isn't told this machine's address. A page is always this.
    Relayed { relays: Vec<String> },
    /// Only at addresses it's told, with no relay and no lookup.
    Local,
    /// The same, and only through this address of this machine's.
    From(std::net::SocketAddr),
}

impl Default for Reach {
    /// Our relay first, n0's public ones after it.
    fn default() -> Self {
        Reach::Anywhere {
            relays: vec![OUR_RELAY.into()],
            public: true,
        }
    }
}

/// An endpoint for the device whose key is `key`, answering to `protocols`
/// (none: it only calls).
///
/// # Errors
///
/// [`LinkError::NoEndpoint`].
pub async fn open(key: SecretKey, reach: &Reach, protocols: Vec<Vec<u8>>) -> Result<Endpoint, LinkError> {
    let builder = builder(reach)?;
    builder
        .secret_key(key)
        .transport_config(transport().build())
        .alpns(protocols)
        .bind()
        .await
        .map_err(no_endpoint)
}

/// An endpoint for whoever has a link: strangers. It answers only them, and
/// holds next to nothing of what they send.
///
/// # Errors
///
/// [`LinkError::NoEndpoint`].
pub async fn open_to_guests(key: SecretKey, reach: &Reach) -> Result<Endpoint, LinkError> {
    // The proof on one stream, what a listener says on the other.
    let one = 1_u8.into();
    let transport = transport()
        .max_concurrent_uni_streams(one)
        .max_concurrent_bidi_streams(one)
        .stream_receive_window((16_u32 << 10).into())
        .receive_window((32_u32 << 10).into())
        .datagram_receive_buffer_size(Some(1 << 10));
    let builder = builder(reach)?.secret_key(key).transport_config(transport.build());
    builder.alpns(vec![crate::LISTEN.to_vec()]).bind().await.map_err(no_endpoint)
}

/// An endpoint's start, for `reach`.
fn builder(reach: &Reach) -> Result<iroh::endpoint::Builder, LinkError> {
    Ok(match reach {
        Reach::Local => Endpoint::builder(presets::Minimal).relay_mode(RelayMode::Disabled),
        #[cfg(not(target_family = "wasm"))]
        Reach::From(address) => {
            let builder = Endpoint::builder(presets::Minimal).relay_mode(RelayMode::Disabled);
            builder.clear_ip_transports().bind_addr(*address).map_err(no_endpoint)?
        }
        #[cfg(target_family = "wasm")]
        Reach::From(_) => return Err(no_endpoint("a page has no addresses")),
        Reach::Relayed { relays } => {
            let builder = Endpoint::builder(presets::Minimal).relay_mode(RelayMode::Custom(relay_map(relays)?));
            #[cfg(not(target_family = "wasm"))]
            let builder = builder.clear_ip_transports();
            builder
        }
        Reach::Anywhere { relays, public } => {
            let map = relay_map(relays)?;
            let builder = if *public {
                map.extend(&iroh::defaults::prod::default_relay_map());
                Endpoint::builder(presets::N0)
            } else {
                Endpoint::builder(presets::Minimal)
            };
            builder.relay_mode(RelayMode::Custom(map))
        }
    })
}

fn relay_map(relays: &[String]) -> Result<RelayMap, LinkError> {
    let map = RelayMap::empty();
    for relay in relays {
        let url: RelayUrl = relay.parse().map_err(no_endpoint)?;
        // Ours has no port open for finding out one's own address.
        map.insert(url.clone(), Arc::new(RelayConfig::new(url, None)));
    }
    Ok(map)
}

/// What a connection is allowed. A listener that stops reading holds up a
/// second or two of sound here at most; the rest is lost to it alone. One
/// that's gone without a word is missed after ten seconds. Each second there's
/// a word from the other end, so whoever can't wait that long knows sooner.
fn transport() -> QuicTransportConfigBuilder {
    let gone = Duration::from_secs(10).try_into().expect("ten seconds is a time QUIC can write");
    QuicTransportConfig::builder()
        .send_window(1 << 20)
        .max_idle_timeout(Some(gone))
        .keep_alive_interval(Duration::from_secs(1))
        .congestion_controller_factory(Arc::new(Steady::default()))
}

fn no_endpoint(why: impl std::fmt::Display) -> LinkError {
    LinkError::NoEndpoint { why: why.to_string() }
}

/// This device's key, kept at `file` for its user alone. Made the first
/// time; a file that's there but isn't a key is an error, never replaced:
/// other devices know this one by it.
///
/// # Errors
///
/// [`LinkError::NoKey`].
#[cfg(not(target_family = "wasm"))]
pub fn key(file: &std::path::Path) -> Result<SecretKey, LinkError> {
    use std::io::{ErrorKind, Write};

    let no_key = |why: String| LinkError::NoKey { why };
    let failed = |error: std::io::Error| no_key(error.to_string());
    match std::fs::read(file) {
        Ok(bytes) => {
            let bytes = <[u8; 32]>::try_from(bytes.as_slice()).map_err(|_| no_key("the file isn't a key".into()))?;
            return Ok(SecretKey::from_bytes(&bytes));
        }
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => return Err(failed(error)),
    }
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder).map_err(failed)?;
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let key = SecretKey::generate();
    let mut made = options.open(file).map_err(failed)?;
    made.write_all(&key.to_bytes()).and_then(|()| made.sync_all()).map_err(failed)?;
    Ok(key)
}
