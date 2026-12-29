//! Plug-ins that save their settings packed. What they show while they run,
//! each parameter's text in the plug-in's own order, is read instead.
use signal::Block;

pub(super) mod mastering;

const LIMITER: &str = "565354444C4420646576696C6C6F6364";
const VOICE: &str = "56535453744C616C6974746C65616C74";

/// "Deluxe Parallel" among the saturator's profiles.
const PARALLEL_LIMITER: f64 = 16.;
/// The pitch shifter's "Granular" engine: it moves the voice's own colour
/// with its pitch.
const GRANULAR: f64 = 2.;
const SPECTRAL: f64 = 3.;
/// How much louder ours shifts a voice down an octave.
const VOICE_OVER_DB: f64 = 1.4;

pub(super) fn wanted(id: &str) -> bool {
    matches!(id, LIMITER | VOICE | mastering::CHAIN)
}

/// One of our effects, set.
pub(super) struct Ours {
    pub native: &'static str,
    params: Vec<(String, f64)>,
}

impl Ours {
    fn new<K: Into<String>>(native: &'static str, params: impl IntoIterator<Item = (K, f64)>) -> Ours {
        Ours {
            native,
            params: params.into_iter().map(|(key, value)| (key.into(), value)).collect(),
        }
    }
}

/// What's of ours in the place of one of them.
pub(super) struct Match {
    /// One effect, or a few in the order the sound passes them.
    pub ours: Vec<Ours>,
    /// Switched off in the plug-in itself.
    off: bool,
    /// What comparing the two on the same audio showed.
    pub finding: &'static str,
    pub details: String,
}

impl Match {
    /// Set `new`, the one in the place of `ours` number `at`.
    pub fn carry(&self, at: usize, new: &mut Block) {
        new.params.extend(self.ours[at].params.iter().cloned());
        new.bypass |= self.off;
    }
}

/// The number text `at` starts with, if it's within the two ends.
fn number(texts: &[String], at: usize, low: f64, high: f64) -> Option<f64> {
    let text = texts.get(at)?.split_whitespace().next()?;
    text.parse::<f64>().ok().filter(|v| (low..=high).contains(v))
}

fn switch(texts: &[String], at: usize) -> Option<bool> {
    match texts.get(at)?.as_str() {
        "On" => Some(true),
        "Off" => Some(false),
        _ => None,
    }
}

/// `None` where ours can't do what the plug-in is set to, or its texts
/// aren't the ones known.
pub(super) fn read(id: &str, texts: &[String]) -> Option<Match> {
    let number = |at, low, high| number(texts, at, low, high);
    let switch = |at| switch(texts, at);
    if id == mastering::CHAIN {
        return mastering::read(texts);
    }
    let off = switch(0)?;
    match id {
        LIMITER => {
            let (crush, crunch, mix) = (number(1, 0., 10.)?, number(2, 0., 10.)?, number(3, 0., 100.)?);
            let dark = number(4, 500., 20_000.)?;
            Some(Match {
                ours: vec![Ours::new(
                    "saturation",
                    [
                        ("profile", PARALLEL_LIMITER),
                        ("drive", crush / 10.),
                        ("chara", crunch / 10.),
                        // 20 kHz at 0 down to 500 Hz at 1, by octaves.
                        ("charb", (20_000. / dark).ln() / 40_f64.ln()),
                        ("mix", mix / 100.),
                        ("sag", f64::from(switch(5)?)),
                        ("output", 0.),
                    ],
                )],
                off,
                finding: "Close in two tests (0.6 dB) · the top octaves can be up to 3 dB darker",
                details: "All settings carried, read while it runs".into(),
            })
        }
        VOICE => {
            let (pitch, formant) = (number(1, -12., 12.)?, number(2, -12., 12.)?);
            let mix = number(4, 0., 100.)? / 100.;
            // Its other modes hold one note or snap to a scale.
            if texts.get(5)?.as_str() != "Transpose" {
                return None;
            }
            let mut left = Vec::new();
            if (formant - pitch).abs() > 0.05 {
                left.push("Formant");
            }
            if number(3, 0., 100.)? != 0. {
                left.push("Drive");
            }
            // Spectral follows a solo octave more closely. With the dry
            // voice mixed in, Granular stays closer to the original.
            let solo_octave = pitch == -12. && formant == pitch && mix == 1. && left.is_empty();
            let (algorithm, trim) = if solo_octave { (SPECTRAL, 2.25) } else { (GRANULAR, VOICE_OVER_DB) };
            // Only the shifted voice is louder, so the trim is its share of
            // the sound.
            let share = mix * mix / (mix * mix + (1. - mix) * (1. - mix));
            Some(Match {
                ours: vec![Ours::new(
                    "pitch",
                    [
                        ("semitones", pitch.round()),
                        ("cents", 100. * (pitch - pitch.round())),
                        ("algo", algorithm),
                        ("mix", mix),
                        ("output", -trim * share),
                    ],
                )],
                off,
                finding: "Differs, listen · the shifted voice can change colour and smoothness",
                details: if left.is_empty() {
                    "Pitch, formant and mix carried, read while it runs".into()
                } else {
                    format!("Pitch and mix carried, read while it runs · original only: {}", left.join(" and "))
                },
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(list: &[&str]) -> Vec<String> {
        list.iter().map(|t| (*t).to_owned()).collect()
    }

    fn block(id: &str, list: &[&str]) -> Block {
        let found = read(id, &texts(list)).unwrap();
        assert_eq!(found.ours.len(), 1);
        let mut block = Block::signal("1", found.ours[0].native);
        found.carry(0, &mut block);
        block
    }

    #[test]
    fn a_limiter_comes_over_whole() {
        let ours = block(LIMITER, &["Off", "2.7", "2.4", "30.0", "20000.0", "Off"]);
        let at = |key: &str| ours.params[key];
        assert!((at("drive") - 0.27).abs() < 1e-9 && (at("chara") - 0.24).abs() < 1e-9);
        assert_eq!((at("charb"), at("mix"), at("sag"), ours.bypass), (0., 0.3, 0., false));
        let darker = block(LIMITER, &["On", "0.0", "2.8", "21.5", "10881.5", "On"]);
        assert!((darker.params["charb"] - 0.165).abs() < 1e-3);
        assert_eq!((darker.params["sag"], darker.bypass), (1., true));
        let names = effect_schemas::saturation();
        assert!(
            names
                .algorithm
                .unwrap()
                .values
                .contains(&("deluxe_parallel".to_owned(), PARALLEL_LIMITER))
        );
    }

    #[test]
    fn a_voice_an_octave_down_comes_over_and_its_other_modes_dont() {
        let ours = block(VOICE, &["Off", "-12.0", "-12.0", "0.0", "100.0", "Transpose", "Off"]);
        assert_eq!((ours.params["semitones"], ours.params["cents"], ours.params["mix"]), (-12., 0., 1.));
        assert_eq!((ours.params["algo"], ours.params["output"]), (SPECTRAL, -2.25));
        let blended = block(VOICE, &["Off", "-12.0", "-12.0", "0.0", "24.5", "Transpose", "Off"]);
        assert_eq!(blended.params["algo"], GRANULAR);
        assert!((blended.params["output"] + 0.13).abs() < 0.01);
        let other = read(VOICE, &texts(&["Off", "5.3", "0.0", "3.0", "50.0", "Transpose", "Off"])).unwrap();
        assert!(other.details.ends_with("original only: Formant and Drive"), "{}", other.details);
        assert!(read(VOICE, &texts(&["Off", "0.0", "0.0", "0.0", "100.0", "Robot", "Off"])).is_none());
    }

    #[test]
    fn texts_that_arent_known_carry_nothing() {
        assert!(read(LIMITER, &[]).is_none());
        assert!(read(LIMITER, &texts(&["Off", "2.7", "2.4", "30.0", "open", "Off"])).is_none());
        assert!(read(LIMITER, &texts(&["Off", "27", "2.4", "30.0", "20000.0", "Off"])).is_none());
        assert!(read("unknown", &texts(&["Off", "1", "1", "1", "1", "Off"])).is_none());
    }
}
