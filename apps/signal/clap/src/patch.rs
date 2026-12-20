//! Which patch the plug-in plays: a small styx file, named by the
//! plug-in's saved state, or by `SIGNAL_CLAP_PATCH` when the state names
//! none.
//!
//! ```text
//! spec    "/…/Cinematic Studio Strings/_patches/1st Violins/library.styx"
//! config  "/…/specs/cinematic-strings.styx"   # merged under the spec (optional)
//! root    "/…/Cinematic Studio Strings"       # the samples (default: the spec's folder)
//! section "1st Violins"
//! mic     "Mix"
//! rig     "/…/strings-rig.json"               # Signal's patches after it (optional)
//! effect_tails on                             # delays and reverbs ring on at a start (default on)
//! ```
//!
//! A library spec (`.styx` with zones) may also be named directly: its
//! samples are then beside it.

use std::path::{Path, PathBuf};

use facet::Facet;
use sampler_bank::SamplerBank;
use sampler_dsp::PlayerPatch;

/// The environment variable naming a patch when the state names none.
pub const PATCH_ENV: &str = "SIGNAL_CLAP_PATCH";

/// The bank instrument the plug-in plays.
pub const INSTRUMENT: &str = "signal";

/// A patch file.
#[derive(Debug, Clone, Facet)]
pub struct PatchFile {
    /// The library spec: its zones (and articulations, legato, live).
    pub spec: String,
    /// An engine config merged under it (the Cinematic Studio layout).
    #[facet(default)]
    pub config: Option<String>,
    /// The samples' folder; default: the spec's.
    #[facet(default)]
    pub root: Option<String>,
    #[facet(default)]
    pub section: Option<String>,
    #[facet(default)]
    pub mic: Option<String>,
    /// Signal's rig after the sampler: a JSON file of `signal::Patches`
    /// (or one `signal::Chain`). A program change switches patch.
    #[facet(default)]
    pub rig: Option<String>,
    /// Whether the rig's delays and reverbs start ringing at a start inside
    /// their tails (`on`, the default) or start empty (`off`). The plug-in's
    /// saved setting overrides it.
    #[facet(default)]
    pub effect_tails: Option<String>,
}

impl PatchFile {
    /// The patch at `path`: a patch file, or a library spec itself.
    ///
    /// # Errors
    ///
    /// When the file can't be read or is neither.
    pub fn open(path: &Path) -> Result<PatchFile, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        if let Ok(file) = facet_styx::from_str::<PatchFile>(&text) {
            return Ok(file);
        }
        // A library spec: its samples beside it.
        Ok(PatchFile {
            spec: path.display().to_string(),
            config: None,
            root: None,
            section: None,
            mic: None,
            rig: None,
            effect_tails: None,
        })
    }

    fn root(&self) -> PathBuf {
        self.root.as_ref().map_or_else(
            || Path::new(&self.spec).parent().unwrap_or(Path::new(".")).to_path_buf(),
            PathBuf::from,
        )
    }

    /// The patch, loaded.
    ///
    /// # Errors
    ///
    /// When the spec or its config doesn't load.
    pub fn load(&self) -> Result<PlayerPatch, String> {
        let spec = Path::new(&self.spec);
        match &self.config {
            Some(config) => PlayerPatch::load_merged(Path::new(config), spec, &self.root()),
            None => PlayerPatch::load(spec, &self.root()),
        }
        .map_err(|e| format!("{}: {e}", self.spec))
    }

    /// A bank playing `patch` at `rate` (its samples from `patch`'s cache
    /// when it shares one), the patch's live version on for live input.
    #[must_use]
    pub fn bank(&self, patch: PlayerPatch, rate: u32) -> SamplerBank {
        let mut bank = SamplerBank::new(rate);
        let section = self.section.clone().unwrap_or_default();
        let mic = self.mic.clone().unwrap_or_default();
        bank.load_patch(INSTRUMENT, patch, "patch", section.as_str(), mic.as_str());
        if let Some(mic) = &self.mic {
            bank.set_solo_mic(INSTRUMENT, Some(mic.clone()));
        }
        bank.set_live_profile(INSTRUMENT, true);
        bank
    }
}
