//! Where the songs and setlists are, and who one is: the one place the app
//! reads its configuration ([`studio_config::load`]). Given the
//! environment, the platform's folders and a way to read a file as values,
//! so it's tested with plain ones; `main` passes the real ones, once.

use std::path::Path;

use account::{AccountState, AccountsRef};
use session::PersonId;
use studio_config::{Config, ConfigError, Platform};
use studio_engine::Engine;

/// The configuration worked out and handed to the engine (its songs and
/// setlists, who one is: [`Engine::open_library`]). What it found, and the
/// accounts.
///
/// # Errors
///
/// [`ConfigError`]: a config file that's named and not there, or doesn't
/// read; no data folder and no folders given.
pub fn open(
    engine: &Engine,
    env: &dyn Fn(&str) -> Option<String>,
    platform: &Platform,
    read: &dyn Fn(&Path) -> std::io::Result<Option<String>>,
) -> Result<(Config, AccountsRef), ConfigError> {
    let config = studio_config::load(env, platform, read)?;
    let accounts = engine.open_library(&config);
    Ok((config, accounts))
}

/// Who window `n` is in the session, and its name. The first is me: the
/// account's person when signed in (the same on every device I'm on), my
/// name either way. Signed out, the local person's number (0) is every
/// signed-out studio's and the engine's own, so the window keeps this
/// process's (`seed`) and only takes the name. The others (`--people`) are
/// stand-ins, called `stand_in`.
pub fn window(me: &AccountState, n: usize, seed: u64, stand_in: &str) -> (PersonId, String) {
    let own = PersonId(seed.wrapping_add(n as u64 + 1));
    match n {
        0 if me.signed_in => (me.me.person, me.me.name.clone()),
        0 => (own, me.me.name.clone()),
        _ => (own, stand_in.to_owned()),
    }
}

/// This machine's folders for [`open`].
pub fn platform() -> Platform {
    Platform {
        config_dir: dirs::config_dir(),
        data_dir: dirs::data_dir(),
        home_dir: dirs::home_dir(),
    }
}

/// A file's text, `None` when it isn't there.
///
/// # Errors
///
/// Any other reading error.
pub fn read_file(path: &Path) -> std::io::Result<Option<String>> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(why) => Err(why),
    }
}
