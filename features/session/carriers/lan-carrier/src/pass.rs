//! The pass: twelve characters a person reads off one screen and types on
//! another (`K7QM-2XRD-9HTA`), 60 random bits in Crockford's base 32 (no
//! I, L, O or U; a typed O is a 0, an I or L a 1). It never crosses the
//! wire: both ends prove they hold it ([`crate::wire`]), and its `Debug`
//! hides it. Kept for good in an owner-only file ([`Pass::load_or_mint`])
//! until a new one is minted (which turns away every device that had it).

use std::{fs, io, path::Path};

/// Crockford's base 32.
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
/// Characters in a pass.
pub const LENGTH: usize = 12;

/// A pass. `Debug` hides it; [`Pass::reveal`] is what a screen shows.
#[derive(Clone, PartialEq, Eq)]
pub struct Pass {
    code: [u8; LENGTH],
}

/// Why a typed pass isn't one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PassError {
    /// Not twelve characters (dashes and spaces aside).
    Length { found: usize },
    /// A character that's no part of one.
    Character { found: char },
}

impl std::fmt::Display for PassError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PassError::Length { found } => write!(f, "a pass is {LENGTH} characters, not {found}"),
            PassError::Character { found } => write!(f, "'{found}' isn't in a pass"),
        }
    }
}

impl std::error::Error for PassError {}

impl Pass {
    /// A new pass, from the system's randomness.
    ///
    /// # Errors
    /// The system has no randomness to give.
    pub fn mint() -> io::Result<Pass> {
        let mut random = [0_u8; LENGTH];
        getrandom::fill(&mut random).map_err(|why| io::Error::other(why.to_string()))?;
        Ok(Pass {
            code: random.map(|byte| ALPHABET[usize::from(byte & 31)]),
        })
    }

    /// The pass a person typed: any case, dashes and spaces anywhere, O
    /// read as 0 and I or L as 1.
    ///
    /// # Errors
    /// Not twelve characters of a pass.
    pub fn parse(typed: &str) -> Result<Pass, PassError> {
        let mut code = Vec::with_capacity(LENGTH);
        for found in typed.chars().filter(|c| !matches!(c, '-' | ' ' | '\t')) {
            let upper = match found.to_ascii_uppercase() {
                'O' => '0',
                'I' | 'L' => '1',
                other => other,
            };
            let byte = u8::try_from(upper)
                .ok()
                .filter(|b| ALPHABET.contains(b))
                .ok_or(PassError::Character { found })?;
            code.push(byte);
        }
        let code: [u8; LENGTH] = code.as_slice().try_into().map_err(|_| PassError::Length { found: code.len() })?;
        Ok(Pass { code })
    }

    /// As a screen shows it: three groups of four.
    #[must_use]
    pub fn reveal(&self) -> String {
        let text: String = self.code.iter().map(|b| char::from(*b)).collect();
        format!("{}-{}-{}", &text[0..4], &text[4..8], &text[8..12])
    }

    /// The key both ends prove themselves with.
    pub(crate) fn key(&self) -> [u8; 32] {
        blake3::derive_key("fts lan-carrier pass v1", &self.code)
    }

    /// The pass kept at `path`, else a new one kept there (`0600`).
    ///
    /// # Errors
    /// The file can't be read or written.
    pub fn load_or_mint(path: &Path) -> io::Result<Pass> {
        if let Ok(text) = fs::read_to_string(path)
            && let Ok(pass) = Pass::parse(text.trim())
        {
            return Ok(pass);
        }
        let pass = Pass::mint()?;
        pass.keep(path)?;
        Ok(pass)
    }

    /// Kept at `path`, readable by its owner alone.
    ///
    /// # Errors
    /// The file can't be written.
    pub fn keep(&self, path: &Path) -> io::Result<()> {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        let mut options = fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        io::Write::write_all(&mut options.open(path)?, self.reveal().as_bytes())?;
        #[cfg(unix)]
        fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
        Ok(())
    }
}

impl std::fmt::Debug for Pass {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Pass(…)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pass_reads_back_as_typed_any_way() {
        let pass = Pass::mint().expect("randomness");
        let shown = pass.reveal();
        assert_eq!(shown.len(), 14);
        assert_eq!(Pass::parse(&shown), Ok(pass.clone()));
        assert_eq!(Pass::parse(&shown.to_lowercase().replace('-', " ")), Ok(pass));
        assert_eq!(Pass::parse("oooo-iiii-llll").map(|p| p.reveal()), Ok("0000-1111-1111".to_owned()));
        assert_eq!(Pass::parse("ABC"), Err(PassError::Length { found: 3 }));
        assert_eq!(Pass::parse("ABCD-EFGH-JKMU"), Err(PassError::Character { found: 'U' }));
    }

    #[test]
    fn a_pass_is_never_shown_by_debug() {
        let pass = Pass::parse("K7QM-2XRD-9HTA").expect("a pass");
        assert_eq!(format!("{pass:?}"), "Pass(…)");
    }

    #[test]
    fn a_kept_pass_is_the_owners_alone_and_comes_back() {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("link").join("pass");
        let pass = Pass::load_or_mint(&path).expect("minted");
        assert_eq!(Pass::load_or_mint(&path).expect("read"), pass);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&path).expect("there").permissions().mode() & 0o777, 0o600);
        }
    }
}
