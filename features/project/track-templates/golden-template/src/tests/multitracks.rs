//! Old Studio's multitrack examples (`dynamic-template/tests/multitrack_examples`
//! at `6985ad98f`): the file names four recordings came with, and the
//! folder each was filed in. The songs' and people's names are made up;
//! every word the matcher reads is as it was. Where today's template files
//! one elsewhere, the third column says where the old one did.

use track::TrackId;
use track_template::{Landing, land};

/// Each file, where it goes now, and where it went when that was elsewhere.
type Filed = (&'static str, &'static str, Option<&'static str>);

fn filed(names: &[&str]) -> Vec<String> {
    let template = crate::golden().template().expect("the golden template");
    let tracks = names.iter().enumerate().map(|(n, name)| (TrackId(n as u64), *name));
    land(&template, tracks)
        .into_iter()
        .map(|(_, landing)| {
            let (Landing::Fill(key) | Landing::Inside(key)) = landing else {
                return "Unsorted".into();
            };
            let mut path = vec![template.tracks[key.0 as usize].name.as_str()];
            let mut at = template.folder_of(key);
            while let Some(folder) = at {
                path.insert(0, template.tracks[folder.0 as usize].name.as_str());
                at = template.folder_of(folder);
            }
            path.join("/")
        })
        .collect()
}

fn check(files: &[Filed]) {
    let names: Vec<&str> = files.iter().map(|(name, ..)| *name).collect();
    let wrong: Vec<String> = files
        .iter()
        .zip(filed(&names))
        .filter(|((_, wanted, _), got)| wanted != got)
        .map(|((name, wanted, _), got)| format!("{name}: {got}, not {wanted}"))
        .collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A band on a few tracks, most of it voices.
#[test]
fn a_sixties_band() {
    check(&[
        ("kick_01.wav", "Drums/Drum Kit/Kick", Some("Drums/Kick")),
        ("snare_01.wav", "Drums/Drum Kit/Snare", Some("Drums/Snare")),
        ("oh_01.wav", "Drums/Drum Kit/Cymbals/OH", Some("Drums/Cymbals/OH")),
        ("tambourine_01.wav", "Percussion/Tambourine", Some("Percussion")),
        ("bass hollow_01.wav", "Bass", None),
        ("bass hollow.Duplicate _01.wav", "Bass", None),
        ("Ana Lead VOX Take 1.06_01.wav", "Vocals/Lead", None),
        ("Ana Lead VOX Take 2.06_01.wav", "Vocals/Lead", None),
        ("Ana BGV1_SUM.06_01.wav", "Vocals/BGVs", None),
        ("Ana BGV1A.06_01.wav", "Vocals/BGVs", None),
        ("click.Edit_01.wav", "Guide/Click", Some("Guide")),
        ("ben strat_02.wav", "Guitars/Electric", Some("Unsorted")),
    ]);
}

/// Printed stereo pairs, acoustic instruments.
#[test]
fn an_acoustic_band() {
    check(&[
        ("Drums.PNT.L.wav", "Drums/Drum Kit", Some("Drums")),
        ("Drums.PNT.R.wav", "Drums/Drum Kit", Some("Drums")),
        ("095 Pop Tamb.L.wav", "Percussion/Tambourine", Some("Percussion")),
        ("095 Pop Tamb.R.wav", "Percussion/Tambourine", Some("Percussion")),
        ("Bass.wav", "Bass", None),
        ("Guitar Solo.wav", "Guitars/Electric", None),
        ("Guitar Slide.wav", "Guitars/Electric", None),
        ("Acoustic.Right.wav", "Guitars/Acoustic", None),
        ("Acoustic.wav", "Guitars/Acoustic", None),
        ("banjo.One.wav", "Guitars/Banjo", None),
        ("banjo.Solo.wav", "Guitars/Banjo", None),
        ("Mando.wav", "Guitars/Acoustic/Mando", None),
        ("Fiddle PNT.L.wav", "Fiddle", None),
        ("Fiddle PNT.R.wav", "Fiddle", None),
        ("Vocal.Tune.Lead.wav", "Vocals/Lead", None),
        ("Vocal.Harmony.One.wav", "Vocals/BGVs", None),
        ("Vocal.Harmony.Two.wav", "Vocals/BGVs", None),
        ("My Song.PRINT.L.wav", "Reference", None),
        ("My Song.PRINT.R.wav", "Reference", None),
    ]);
}

/// Numbered files, each with its compressor or its level in its name.
#[test]
fn a_numbered_session() {
    check(&[
        ("01.Kick OptoComp_01.wav", "Drums/Drum Kit/Kick", Some("Drums/Kick")),
        ("02.Snare No Compression_01.wav", "Drums/Drum Kit/Snare", Some("Drums/Snare")),
        ("03.OH L 260VU_01.wav", "Drums/Drum Kit/Cymbals/OH", Some("Drums/Cymbals/OH")),
        ("04.OH R 260VU_01.wav", "Drums/Drum Kit/Cymbals/OH", Some("Drums/Cymbals/OH")),
        ("05.Bass DI OptoComp_01.wav", "Bass", None),
        ("06.Bass Amp 44A. 260VU_01.wav", "Bass", None),
        ("07.Bass Amp 421 260VU_01.wav", "Bass", None),
        ("08.Acoustic OptoComp_01.wav", "Guitars/Acoustic", None),
        ("09.Acoustic Dbl OptoComp_01.wav", "Guitars/Acoustic", None),
        ("12.Mando OptoComp_01.wav", "Guitars/Acoustic/Mando", None),
        ("13.Steel Guitar OptoComp_01.wav", "Guitars/Steel", None),
        ("14.Piano 260VU_01.wav", "Keys/Piano", Some("Keys")),
        ("15.Piano Lead 260VU_01.wav", "Keys/Piano", Some("Keys")),
        ("16.Vocal OptoComp_01.wav", "Vocals/Lead", None),
        ("17.Vocal.DBL OptoComp_01.wav", "Vocals/Lead", None),
        ("18.Vocal.Triple OptoComp_01.wav", "Vocals/Lead", None),
        ("19.Vocal.HARMONY OptoComp_01.wav", "Vocals/BGVs", None),
        ("20.Vocal.HARMONY Dbl OptoComp_01.wav", "Vocals/BGVs", None),
        ("21.My Song Mix_01.wav", "Reference", None),
    ]);
}

/// Horns, and guitars each with a DI and an amp.
#[test]
fn a_band_with_horns() {
    check(&[
        ("001 Soprano sax_01.wav", "Horns/Saxophone", Some("Horns")),
        ("002 Alto sax_01.wav", "Horns/Saxophone", Some("Horns")),
        ("003 Alto (uni tenor)_01.wav", "Choir", None),
        ("006 Kick_01.wav", "Drums/Drum Kit/Kick", Some("Drums/Kick")),
        ("007 Snare_01.wav", "Drums/Drum Kit/Snare", Some("Drums/Snare")),
        ("008 Overhead Hats_01.wav", "Drums/Drum Kit/Cymbals/OH", Some("Drums/Cymbals/OH")),
        (
            "009 Overhead Ride_01.wav",
            "Drums/Drum Kit/Cymbals/OH",
            Some("Drums/Cymbals/OH/Ride"),
        ),
        ("010 Lead Vocal_01.wav", "Vocals/Lead", Some("Vocals")),
        ("011 Horn Vocal 1_01.wav", "Vocals/Lead", Some("Vocals")),
        ("015 Bass DI_01.wav", "Bass", None),
        ("016 Bass Amp Sim_01.wav", "Bass", None),
        ("017 Elec Gui 1 DI_01.wav", "Guitars/Electric", Some("Guitars")),
        ("018 Elec Gui 1 Amp Sim_01.wav", "Guitars/Electric", Some("Guitars")),
        ("021 Elec Gui 3 DI_01.wav", "Guitars/Electric", Some("Guitars")),
        ("024 Elec Gui 3 Amp Sim B_01.wav", "Guitars/Electric", Some("Guitars")),
        ("My Song Mix 1_01.wav", "Reference", None),
    ]);
}
