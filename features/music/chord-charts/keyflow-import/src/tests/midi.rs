//! MIDI files, made here a byte at a time.

use super::*;

/// A track's events: when, and their bytes.
type Events = Vec<(u32, Vec<u8>)>;

const QUARTER: u32 = 480;
const BAR: u32 = QUARTER * 4;

fn meta(kind: u8, data: &[u8]) -> Vec<u8> {
    let mut out = vec![0xFF, kind, data.len() as u8];
    out.extend(data);
    out
}

fn name(text: &str) -> (u32, Vec<u8>) {
    (0, meta(3, text.as_bytes()))
}

fn marker(at: u32, text: &str) -> (u32, Vec<u8>) {
    (at, meta(6, text.as_bytes()))
}

fn tempo(at: u32, micros: u32) -> (u32, Vec<u8>) {
    (at, meta(0x51, &micros.to_be_bytes()[1..]))
}

fn meter(at: u32, over: u8, under_power: u8) -> (u32, Vec<u8>) {
    (at, meta(0x58, &[over, under_power, 24, 8]))
}

/// `pitches` together for `length` on `channel`.
fn play(events: &mut Events, channel: u8, at: u32, length: u32, pitches: &[u8]) {
    for pitch in pitches {
        events.push((at, vec![0x90 | channel, *pitch, 90]));
        events.push((at + length, vec![0x80 | channel, *pitch, 0]));
    }
}

fn file(tracks: Vec<Events>) -> Vec<u8> {
    let mut out = b"MThd\0\0\0\x06\0\x01".to_vec();
    out.extend((tracks.len() as u16).to_be_bytes());
    out.extend((QUARTER as u16).to_be_bytes());
    for mut events in tracks {
        // A note let go comes before one struck at the same moment.
        events.sort_by_key(|(at, bytes)| (*at, bytes[0] & 0xF0 == 0x90));
        let mut body = Vec::new();
        let mut now = 0;
        for (at, bytes) in events {
            let delta = at - now;
            now = at;
            let mut started = false;
            for shift in [21, 14, 7, 0] {
                let bits = (delta >> shift & 0x7F) as u8;
                started |= bits != 0 || shift == 0;
                if started {
                    body.push(bits | if shift > 0 { 0x80 } else { 0 });
                }
            }
            body.extend(bytes);
        }
        body.extend([0, 0xFF, 0x2F, 0]);
        out.extend(b"MTrk");
        out.extend((body.len() as u32).to_be_bytes());
        out.extend(body);
    }
    out
}

/// Two bars of verse and four of chorus, the last two in 3/4: keys, a melody, bass
/// and drums.
pub(super) fn harbor_steps() -> Vec<u8> {
    let waltz = BAR * 4;
    let conductor = vec![
        name("Harbor Steps"),
        tempo(0, 500_000),
        meter(0, 4, 2),
        (0, meta(0x59, &[1, 0])),
        marker(0, "Verse"),
        // Placed a little early by hand.
        marker(BAR * 2 - 20, "Chorus"),
        tempo(BAR * 2, 600_000),
        meter(waltz, 3, 2),
    ];
    let mut keys = vec![name("Keys")];
    play(&mut keys, 0, 0, BAR, &[55, 59, 62]);
    play(&mut keys, 0, BAR, QUARTER * 2, &[52, 55, 59]);
    play(&mut keys, 0, BAR + QUARTER * 2, QUARTER * 2, &[52, 55, 60]);
    // Played a little late and let go early.
    play(&mut keys, 0, BAR * 2 + 15, BAR - 60, &[48, 55, 60, 64]);
    play(&mut keys, 0, BAR * 3, BAR, &[50, 54, 57, 60]);
    for (nth, pitch) in [55, 59, 62].into_iter().enumerate() {
        play(&mut keys, 0, waltz + QUARTER * nth as u32, QUARTER, &[pitch]);
    }
    play(&mut keys, 0, waltz + QUARTER * 3, QUARTER * 3, &[55, 59, 62]);
    let mut melody = vec![name("Melody")];
    play(&mut melody, 1, 0, QUARTER, &[67]);
    play(&mut melody, 1, QUARTER, QUARTER / 2, &[66]);
    play(&mut melody, 1, QUARTER * 3, QUARTER * 2, &[71]);
    let mut bass = vec![name("Bass")];
    play(&mut bass, 2, 0, BAR * 4, &[37]);
    let mut drums = vec![name("Kit")];
    for beat in 0..16 {
        play(&mut drums, 9, beat * QUARTER, QUARTER / 4, &[36, 42, 49]);
    }
    file(vec![conductor, keys, melody, bass, drums])
}

#[test]
fn a_midi_file_becomes_its_chords_under_its_markers() {
    let done = imported("steps.mid", &harbor_steps());
    assert_eq!((done.format, done.title.as_str()), (Format::Midi, "Harbor Steps"));
    assert_eq!(
        done.text,
        "Harbor Steps\n#G 120bpm 4/4\n\
         \nVS 2\n\
         << G ; m{ G:44 F#:48 r4. B:44~ } >>\n\
         << Em // C/E // ; m{ ~B:44 r2. } >>\n\
         \nCH 4\n->100bpm\nC  D7\nT3/4\nG  G\n"
    );
    assert_eq!(bars_of(&done.text), [2, 4]);
}

#[test]
fn what_a_midi_file_loses_and_guesses_is_said() {
    let done = imported("steps.mid", &harbor_steps());
    assert_eq!(done.losses.len(), 1, "{:?}", done.losses);
    assert!(done.losses[0].contains("3 tracks and the drums"), "{:?}", done.losses);
    let notes = done.notes.join("\n");
    assert!(
        notes.contains("“Melody” is the melody") && notes.contains("the track “Keys”") && notes.contains("by ear"),
        "{notes}"
    );
}

#[test]
fn with_no_track_for_chords_every_pitched_one_is_heard_and_the_drums_never() {
    let mut low = vec![name("Bass")];
    play(&mut low, 0, 0, BAR, &[45]);
    let mut high = vec![name("Strings")];
    play(&mut high, 1, 0, BAR, &[60, 64]);
    let mut drums = Vec::new();
    play(&mut drums, 9, 0, BAR, &[37, 38, 39, 42]);
    let done = imported("My Tune.mid", &file(vec![low, high, drums]));
    assert_eq!(done.title, "My Tune", "a part's name isn't the song's");
    assert!(done.text.contains("VS 1\nAm\n"), "{}", done.text);
    assert!(done.notes.iter().any(|note| note.contains("2 tracks together")), "{:?}", done.notes);
}

#[test]
fn six_eight_goes_by_dotted_quarters_and_says_its_tempo_in_quarters() {
    let mut keys = vec![name("Six"), meter(0, 6, 3), tempo(0, 500_000)];
    let dotted = QUARTER * 3 / 2;
    play(&mut keys, 0, 0, dotted, &[48, 52, 55]);
    play(&mut keys, 0, dotted, dotted, &[53, 57, 60]);
    let done = imported("six.mid", &file(vec![keys]));
    assert!(
        done.text.contains("120bpm 6/8") && done.text.contains("C /// F ///"),
        "{}",
        done.text
    );
}

#[test]
fn a_melody_of_chords_or_off_the_grid_is_left_out_and_said() {
    let mut keys = vec![name("Chords")];
    play(&mut keys, 0, 0, BAR, &[48, 52, 55]);
    let mut both = vec![name("Lead")];
    play(&mut both, 1, 0, BAR, &[72, 76]);
    let mut free = vec![name("Lead")];
    for nth in 0..6 {
        play(&mut free, 1, nth * QUARTER / 3 * 2, QUARTER / 3, &[72]);
    }
    for (lead, why) in [(both, "more than one note"), (free, "sixteenths")] {
        let done = imported("x.mid", &file(vec![keys.clone(), lead]));
        assert!(!done.text.contains("m{"), "{}", done.text);
        assert!(done.losses.iter().any(|said| said.contains(why)), "{:?}", done.losses);
    }
}

#[test]
fn a_file_cut_short_or_of_another_kind_is_refused() {
    let whole = harbor_steps();
    for cut in [5, 13, 20, 200, whole.len() - 1] {
        assert!(
            matches!(refused("a.mid", &whole[..cut]), Refused::DoesNotRead { format: Format::Midi, .. }),
            "{cut}"
        );
    }
    let mut film = whole.clone();
    film[12..14].copy_from_slice(&[0xE7, 0x28]);
    let silent = file(vec![vec![name("Nothing")]]);
    for (bytes, why) in [
        (b"RIFF1234".to_vec(), "isn't a MIDI file"),
        (whole[..whole.len() - 1].to_vec(), "cut short"),
        (film, "seconds"),
        (silent, "no notes"),
    ] {
        let said = refused("a.mid", &bytes).to_string();
        assert!(said.contains(why), "{said}");
    }
}

#[test]
fn a_song_of_hours_is_refused_not_written() {
    let mut keys = Vec::new();
    play(&mut keys, 0, 0, 200_000_000, &[48, 52, 55]);
    assert!(refused("long.mid", &file(vec![keys])).to_string().contains("bars"));
}

#[test]
fn a_song_on_one_track_is_not_what_its_title_sounds_like() {
    for title in ["Little Drummer Boy", "Supercalifragilistic", "Lead Sheet", "Voices of Spring"] {
        let mut all = vec![name(title)];
        play(&mut all, 0, 0, BAR, &[48, 52, 55]);
        play(&mut all, 0, BAR, BAR, &[53, 57, 60]);
        let done = imported("one.mid", &file(vec![all]));
        assert_eq!(chords_of(&done.text), ["C", "F"], "{title}: {}", done.text);
    }
    for title in ["Drum Kit", "Latin Percussion"] {
        let mut drums = vec![name(title)];
        play(&mut drums, 0, 0, BAR, &[36, 38, 42]);
        assert!(refused("d.mid", &file(vec![drums])).to_string().contains("no notes"));
    }
    // Two of twenty-four together is still a tune.
    let mut lead = vec![name("Lead Vocal")];
    for nth in 0..24 {
        play(&mut lead, 0, nth * QUARTER, QUARTER, &[72]);
    }
    play(&mut lead, 0, 0, QUARTER, &[76]);
    assert!(imported("v.mid", &file(vec![lead])).text.contains("m{"));
}

#[test]
fn the_last_chord_is_kept_short_or_never_let_go() {
    for (length, let_go) in [(QUARTER / 4, true), (BAR, false)] {
        let mut keys = vec![name("Keys")];
        play(&mut keys, 0, 0, BAR, &[53, 57, 60]);
        for pitch in [48, 52, 55] {
            keys.push((BAR, vec![0x90, pitch, 90]));
            if let_go {
                keys.push((BAR + length, vec![0x80, pitch, 0]));
            }
        }
        // The file ends long after the music.
        keys.push((BAR * 40, meta(1, b"end")));
        let done = imported("last.mid", &file(vec![keys]));
        assert_eq!(chords_of(&done.text), ["F", "C"], "{}", done.text);
        assert_eq!(bars_of(&done.text), [2], "{}", done.text);
    }
}

#[test]
fn a_note_nobody_let_go_does_not_sound_on() {
    let mut keys = vec![name("Keys"), (0, vec![0x90, 49, 90])];
    play(&mut keys, 0, 0, BAR, &[53, 57, 60]);
    play(&mut keys, 0, BAR, BAR, &[48, 52, 55]);
    let effect = vec![name("FX"), (BAR / 2, vec![0x90, 49, 90]), (BAR * 2, meta(1, b"end"))];
    let done = imported("stuck.mid", &file(vec![keys, effect]));
    assert_eq!(chords_of(&done.text), ["F", "C"], "{}", done.text);
    assert!(done.losses.join(" ").contains("never lets go"), "{:?}", done.losses);
}

#[test]
fn a_chunk_longer_than_any_file_is_refused() {
    let mut bytes = b"MThd\0\0\0\x06\0\x01\0\x01\x01\xE0XXXX".to_vec();
    bytes.extend(0xFFFF_FFF8_u32.to_be_bytes());
    assert!(refused("a.mid", &bytes).to_string().contains("cut short"));
}
