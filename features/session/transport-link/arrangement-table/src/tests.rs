use std::io::Write as _;

use setlist::{Entry, Part, Piece, Setlist, SetlistId, Transition};
use song::SongId;
use transport_link::{NotKnown, Place};

use super::*;

/// A show as one arrangement, written here (never the owner's): 120 bpm,
/// stepping to 60 at beat 100. Two songs by locator ("Intro Song" 0 to 64,
/// "Second" 120 to 160, its end marked), a section locator that isn't a
/// song, and a song-note track: a long note 40 through the first song, 41
/// through the second.
const SHOW: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Ableton MajorVersion="5" MinorVersion="12.0_12049" Creator="Ableton Live 12.2.5">
  <LiveSet>
    <Tracks>
      <MidiTrack Id="1"><Name><EffectiveName Value="SONG NOTES" /><UserName Value="SONG NOTES" /></Name>
        <DeviceChain><MainSequencer><ClipTimeable><ArrangerAutomation><Events>
          <MidiClip Id="1" Time="0"><CurrentStart Value="0" /><CurrentEnd Value="64" /><Name Value="Intro Song" />
            <Notes><KeyTracks><KeyTrack Id="0"><Notes><MidiNoteEvent Time="0" Duration="64" Velocity="100" IsEnabled="true" /></Notes><MidiKey Value="40" /></KeyTrack></KeyTracks></Notes>
          </MidiClip>
          <MidiClip Id="2" Time="120"><CurrentStart Value="120" /><CurrentEnd Value="160" /><Name Value="Second" />
            <Notes><KeyTracks><KeyTrack Id="0"><Notes><MidiNoteEvent Time="0" Duration="40" Velocity="100" IsEnabled="true" /></Notes><MidiKey Value="41" /></KeyTrack></KeyTracks></Notes>
          </MidiClip>
        </Events></ArrangerAutomation></ClipTimeable></MainSequencer></DeviceChain>
      </MidiTrack>
    </Tracks>
    <MainTrack>
      <DeviceChain><Mixer><Tempo><Manual Value="120" /><AutomationTarget Id="8" /></Tempo></Mixer></DeviceChain>
      <AutomationEnvelopes><Envelopes>
        <AutomationEnvelope Id="0"><EnvelopeTarget><PointeeId Value="8" /></EnvelopeTarget>
          <Automation><Events>
            <FloatEvent Id="1" Time="-63072000" Value="120" />
            <FloatEvent Id="2" Time="100" Value="120" />
            <FloatEvent Id="3" Time="100" Value="60" />
          </Events></Automation>
        </AutomationEnvelope>
      </Envelopes></AutomationEnvelopes>
    </MainTrack>
    <Locators><Locators>
      <Locator Id="0"><Time Value="0" /><Name Value="Intro Song" /></Locator>
      <Locator Id="1"><Time Value="16" /><Name Value="&gt;Chorus" /></Locator>
      <Locator Id="2"><Time Value="64" /><Name Value="SONG END" /></Locator>
      <Locator Id="3"><Time Value="120" /><Name Value="Second" /></Locator>
      <Locator Id="4"><Time Value="160" /><Name Value="SONG END" /></Locator>
    </Locators></Locators>
  </LiveSet>
</Ableton>"#;

/// The set as Live saves it: gzipped.
fn show_file() -> ableton::AbletonLiveSet {
    gzipped(SHOW)
}

fn gzipped(xml: &str) -> ableton::AbletonLiveSet {
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(xml.as_bytes()).unwrap();
    ableton::parse_live_set_bytes(&gz.finish().unwrap()).expect("the set reads")
}

fn entry(id: u64, piece: Piece) -> Entry {
    Entry {
        id: EntryId(id),
        piece,
        notes: String::new(),
        colour: None,
        transition: Transition::Stop,
    }
}

fn song(id: u64, title: &str, part: Option<(f64, f64)>) -> Entry {
    let mut piece = Piece::song(SongId("show".into()), title);
    if let Piece::Song { part: slot, .. } = &mut piece {
        *slot = part.map(|(start, end)| Part { start, end });
    }
    entry(id, piece)
}

/// The setlist: a section, the second song first (a part of the show's
/// session, matched by its place: beat 120 is 70 s, 100 beats at 120
/// bpm and 20 at 60), the first
/// by its title though the set names it otherwise ("Intro Song (Live)"), and
/// a song the set doesn't have.
fn setlist() -> Setlist {
    Setlist {
        id: SetlistId("show".into()),
        name: "Show".into(),
        details: Default::default(),
        entries: vec![
            entry(1, Piece::Section { name: "Act I".into() }),
            song(2, "Two, renamed", Some((70.0, 110.0))),
            song(3, "Intro Song (Live)", None),
            song(4, "Encore", None),
        ],
    }
}

#[test]
fn the_table_is_read_from_the_set_its_songs_matched_to_the_setlist() {
    let derived = derive(&show_file(), &setlist(), Some("SONG NOTES")).expect("followable");
    let songs: Vec<_> = derived
        .arrangement
        .songs
        .iter()
        .map(|s| (s.entry, s.start_beats, s.end_beats, s.session_start, s.note))
        .collect();
    assert_eq!(
        songs,
        [(3, 0.0, 64.0, 0.0, Some(40)), (2, 120.0, 160.0, 70.0, Some(41))],
        "{derived:?}"
    );
    assert_eq!(derived.entries_unmatched, [(EntryId(4), "Encore".to_string())]);
    assert!(derived.songs_unmatched.is_empty());
    // The tempo map: 100 beats at 120 (50 s), then 60.
    let table = &derived.arrangement;
    assert_eq!(table.seconds_at(100.0), 50.0);
    assert_eq!(table.seconds_at(120.0), 70.0);
    // Beat 130: song 2 (entry 2), 10 beats at 60 into it, from its part's start.
    assert_eq!(table.place_beats(130.0, Some(41), true), Place::Song { entry: 2, seconds: 80.0 });
    assert_eq!(table.place_beats(90.0, None, false), Place::Between, "between the songs, no note");
    assert_eq!(
        table.place_beats(10.0, Some(41), true),
        Place::Unknown {
            why: NotKnown::NoteAndPositionDisagree { note: 41 }
        }
    );
    // As JSON, as `transport_link.set_arrangement` takes it.
    let json = serde_json::to_string(&derived.arrangement).unwrap();
    assert_eq!(
        serde_json::from_str::<transport_link::Arrangement>(&json).unwrap(),
        derived.arrangement
    );
}

#[test]
fn without_a_note_track_there_are_no_notes() {
    let derived = derive(&show_file(), &setlist(), None).unwrap();
    assert!(derived.arrangement.songs.iter().all(|s| s.note.is_none()));
    let other = derive(&show_file(), &setlist(), Some("NOT THERE")).unwrap();
    assert!(!other.arrangement.has_notes());
}

/// A setlist of a session a song (no parts, each song's session from its
/// start): every song matched by its title, its session from 0; a number
/// in a title is its word ("7 Nation Army" is "Seven Nation Army").
#[test]
fn a_session_a_song_is_matched_by_title_each_from_its_start() {
    let setlist = Setlist {
        entries: vec![song(2, "Second", None), song(3, "Intro Song", None)],
        ..setlist()
    };
    let derived = derive(&show_file(), &setlist, Some("SONG NOTES")).unwrap();
    let songs: Vec<_> = derived.arrangement.songs.iter().map(|s| (s.entry, s.session_start)).collect();
    assert_eq!(songs, [(3, 0.0), (2, 0.0)]);
    // Beat 130: ten beats at 60 into song 2's own session.
    assert_eq!(
        derived.arrangement.place_beats(130.0, Some(41), true),
        Place::Song { entry: 2, seconds: 10.0 }
    );
    assert!(same_title("7 Nation Army", "Seven Nation Army"));
    assert!(same_title("Track 12", "track twelve"));
    assert!(!same_title("7 Rings", "Eight Rings"));
}

#[test]
fn titles_are_matched_by_their_letters() {
    assert!(same_title("Know Me", "Know Me (Extended)"));
    assert!(same_title("Heart isn't Ready", "Heart Isn't Ready"));
    assert!(!same_title("Fire", "Sad But True"));
    assert!(!same_title("", "Fire"));
}

/// Two songs with their own sessions, at 120 bpm (a bar is 2 s), their
/// stems both clips of the set and items of the sessions. "Count First":
/// Live's locator on its first bar (beat 8, 4 s), its session counting in
/// over bars 1–2 so bar 1 of the song is at 4 s. "Bar One": Live's locator
/// on its count-in (beat 80, 40 s), the song's first bar at beat 88; its
/// session starts the song at 0 s, the count-in at bars −1 and 0 before it.
const OWN_SESSIONS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Ableton MajorVersion="5" MinorVersion="12.0_12049" Creator="Ableton Live 12.2.5">
  <LiveSet>
    <Tracks>
      <AudioTrack Id="1"><Name><EffectiveName Value="STEMS" /><UserName Value="STEMS" /></Name>
        <DeviceChain><MainSequencer><Sample><ArrangerAutomation><Events>
          <AudioClip Id="1" Time="8"><CurrentStart Value="8" /><CurrentEnd Value="64" /><Name Value="a" /><IsWarped Value="false" />
            <Loop><LoopStart Value="0" /><LoopEnd Value="28" /><LoopOn Value="false" /><StartRelative Value="0" /></Loop>
            <SampleRef><FileRef><Path Value="/stems/Count First/drums.wav" /></FileRef></SampleRef>
          </AudioClip>
          <AudioClip Id="2" Time="16"><CurrentStart Value="20" /><CurrentEnd Value="64" /><Name Value="b" /><IsWarped Value="false" />
            <Loop><LoopStart Value="0" /><LoopEnd Value="28" /><LoopOn Value="false" /><StartRelative Value="0" /></Loop>
            <SampleRef><FileRef><Path Value="/stems/Count First/bass.wav" /></FileRef></SampleRef>
          </AudioClip>
          <AudioClip Id="3" Time="88"><CurrentStart Value="88" /><CurrentEnd Value="160" /><Name Value="c" /><IsWarped Value="false" />
            <Loop><LoopStart Value="0" /><LoopEnd Value="36" /><LoopOn Value="false" /><StartRelative Value="0" /></Loop>
            <SampleRef><FileRef><Path Value="/stems/Bar One/drums.wav" /></FileRef></SampleRef>
          </AudioClip>
          <AudioClip Id="4" Time="88"><CurrentStart Value="88" /><CurrentEnd Value="160" /><Name Value="d" /><IsWarped Value="false" />
            <Loop><LoopStart Value="0" /><LoopEnd Value="36" /><LoopOn Value="false" /><StartRelative Value="0" /></Loop>
            <SampleRef><FileRef><Path Value="/stems/Bar One/keys.wav" /></FileRef></SampleRef>
          </AudioClip>
        </Events></ArrangerAutomation></Sample></MainSequencer></DeviceChain>
      </AudioTrack>
    </Tracks>
    <MainTrack>
      <DeviceChain><Mixer><Tempo><Manual Value="120" /><AutomationTarget Id="8" /></Tempo></Mixer></DeviceChain>
    </MainTrack>
    <Locators><Locators>
      <Locator Id="0"><Time Value="8" /><Name Value="Count First" /></Locator>
      <Locator Id="1"><Time Value="64" /><Name Value="SONG END" /></Locator>
      <Locator Id="2"><Time Value="80" /><Name Value="Bar One" /></Locator>
      <Locator Id="3"><Time Value="160" /><Name Value="SONG END" /></Locator>
    </Locators></Locators>
  </LiveSet>
</Ableton>"#;

fn own_sessions_set() -> ableton::AbletonLiveSet {
    gzipped(OWN_SESSIONS)
}

fn audio(file: &str, position: f64, offset: f64) -> SessionAudio {
    SessionAudio {
        file: file.into(),
        position,
        offset,
        rate: 1.0,
    }
}

fn own_setlist() -> Setlist {
    Setlist {
        entries: vec![song(1, "Count First", None), song(2, "Bar One", None)],
        ..setlist()
    }
}

/// Each song's start in its own session, from the audio: "Count First"'s
/// locator is its session's 4 s, "Bar One"'s (on its count-in) its -4 s,
/// both ways round; a stem moved in its session is reported.
#[test]
fn a_songs_start_in_its_own_session_is_found_from_the_audio_both_share() {
    let sessions = |entry: EntryId| match entry.0 {
        // drums from the first bar; bass slipped 2 s in (its clip's region
        // starts 4 beats into the clip), the second half of it a split item.
        1 => Some(SessionView {
            items: vec![
                audio("drums.wav", 4.0, 0.0),
                audio("bass.wav", 10.0, 2.0),
                audio("bass.wav", 20.0, 12.0),
            ],
            song_start: Some(4.0),
        }),
        // drums at 0; keys moved 5 ms late in the session.
        2 => Some(SessionView {
            items: vec![
                audio("drums.wav", 0.0, 0.0),
                audio("keys.wav", 0.005, 0.0),
                audio("drums.wav", 0.0, 0.0),
            ],
            song_start: Some(0.0),
        }),
        _ => None,
    };
    let derived = derive_with(&own_sessions_set(), &own_setlist(), None, &sessions).expect("followable");
    let table = &derived.arrangement;
    let starts: Vec<_> = table
        .songs
        .iter()
        .map(|s| (s.entry, s.start_beats, (s.session_start * 1e6).round() / 1e6))
        .collect();
    assert_eq!(
        starts,
        [(1, 8.0, 4.0), (2, 80.0, -3.9975)],
        "-4 s, the median of 0 and 5 ms late: {derived:?}"
    );
    assert_eq!(
        derived.starts[0],
        (
            EntryId(1),
            StartFrom::Audio {
                files: 2,
                disagree: vec![]
            }
        )
    );
    let StartFrom::Audio { files: 2, disagree } = &derived.starts[1].1 else {
        panic!("{:?}", derived.starts)
    };
    assert_eq!(disagree.len(), 2, "keys and drums each 2.5 ms off the median");

    // Live's song start, both ways.
    let exact = |entries: Vec<SessionAudio>, marker| SessionView {
        items: entries,
        song_start: marker,
    };
    let sessions = |entry: EntryId| match entry.0 {
        1 => Some(exact(vec![audio("drums.wav", 4.0, 0.0)], Some(4.0))),
        2 => Some(exact(vec![audio("drums.wav", 0.0, 0.0)], Some(0.0))),
        _ => None,
    };
    let table = derive_with(&own_sessions_set(), &own_setlist(), None, &sessions)
        .unwrap()
        .arrangement;
    assert_eq!(table.place_beats(8.0, None, false), Place::Song { entry: 1, seconds: 4.0 });
    assert_eq!(
        table.place_beats(80.0, None, false),
        Place::Song { entry: 2, seconds: -4.0 },
        "Live's locator: bar -1, before 0 s"
    );
    assert_eq!(
        table.place_beats(88.0, None, false),
        Place::Song { entry: 2, seconds: 0.0 },
        "the song's first bar: 0 s"
    );
    assert_eq!(table.beats_in(1, 4.0), Some(8.0));
    assert_eq!(table.beats_in(2, 0.0), Some(88.0));
    assert_eq!(table.beats_in(2, -4.0), Some(80.0));
}

/// No audio shared: the session's SONGSTART is Live's song locator; with
/// neither, 0.
#[test]
fn without_shared_audio_the_songstart_marker_places_the_song() {
    let sessions = |entry: EntryId| match entry.0 {
        1 => Some(SessionView {
            items: vec![audio("other.wav", 0.0, 0.0)],
            song_start: Some(4.0),
        }),
        _ => None,
    };
    let derived = derive_with(&own_sessions_set(), &own_setlist(), None, &sessions).unwrap();
    let starts: Vec<_> = derived.arrangement.songs.iter().map(|s| s.session_start).collect();
    assert_eq!(starts, [4.0, 0.0]);
    assert_eq!(
        derived.starts.iter().map(|(_, from)| from.clone()).collect::<Vec<_>>(),
        [StartFrom::SongStart, StartFrom::Unknown]
    );
}
