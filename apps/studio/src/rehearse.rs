//! A rehearsal of following without the outside player (#1158): what it
//! would send while playing its arrangement, generated from the follow
//! table (`midi_sync::rehearsal`), played in real time out of a virtual
//! MIDI port of this computer's, for a Studio to follow.
//!
//! ```text
//! studio rehearse <table.json> [--from <entry> | --from-beat <b>] [--until-beat <b>]
//!                 [--mtc [--rate ebu25] [--offset 3600]] [--port <name>]
//! ```
//!
//! MIDI clock with the song notes by default (what Live sends, its clock
//! type "Song", a song-note track, Chase MIDI Notes on); `--mtc` MIDI Time
//! Code instead (a timecode sender's, an hour on unless `--offset` says
//! otherwise; Studio's `set_clock_offset` is that, negated). From the
//! table's first song unless asked; to its last song's end. Unix only (a
//! virtual port).

use std::time::{Duration, Instant};

use transport_link::{Arrangement, FrameRate};

/// How `rehearse` was asked to run.
pub struct Options {
    pub table: std::path::PathBuf,
    pub from_entry: Option<u64>,
    pub from_beat: Option<f64>,
    pub until_beat: Option<f64>,
    pub mtc: bool,
    pub rate: FrameRate,
    pub offset: f64,
    pub port: String,
}

const USAGE: &str = "studio rehearse <table.json> [--from <entry> | --from-beat <b>] [--until-beat <b>] [--mtc [--rate ebu25] [--offset 3600]] [--port <name>]";

impl Options {
    pub fn parse(args: &[String]) -> Result<Options, String> {
        let mut words = args.iter();
        let mut options = Options {
            table: std::path::PathBuf::new(),
            from_entry: None,
            from_beat: None,
            until_beat: None,
            mtc: false,
            rate: FrameRate::Ebu25,
            offset: 3_600.0,
            port: "Studio rehearsal".into(),
        };
        let number = |word: Option<&String>| word.and_then(|word| word.parse::<f64>().ok()).ok_or(USAGE);
        while let Some(word) = words.next() {
            match word.as_str() {
                "--from" => options.from_entry = Some(words.next().and_then(|word| word.parse().ok()).ok_or(USAGE)?),
                "--from-beat" => options.from_beat = Some(number(words.next())?),
                "--until-beat" => options.until_beat = Some(number(words.next())?),
                "--mtc" => options.mtc = true,
                "--offset" => options.offset = number(words.next())?,
                "--rate" => {
                    let rate = words.next().ok_or(USAGE)?;
                    options.rate = serde_json::from_value(serde_json::json!(rate))
                        .map_err(|_| format!("--rate: film24, ebu25, drop_frame2997 or smpte30, not {rate}"))?;
                }
                "--port" => options.port = words.next().ok_or(USAGE)?.clone(),
                path if options.table.as_os_str().is_empty() => options.table = path.into(),
                _ => return Err(USAGE.into()),
            }
        }
        if options.table.as_os_str().is_empty() {
            return Err(USAGE.into());
        }
        Ok(options)
    }
}

/// Where to play from and to, in the arrangement's beats.
fn span(table: &Arrangement, options: &Options) -> Result<(f64, f64), String> {
    let from = match (options.from_entry, options.from_beat) {
        (Some(entry), _) => table
            .songs
            .iter()
            .find(|song| song.entry == entry)
            .map(|song| song.start_beats)
            .ok_or(format!("no song of entry {entry} in the table"))?,
        (None, Some(beats)) => beats,
        (None, None) => table.songs.first().map_or(0.0, |song| song.start_beats),
    };
    let until = options
        .until_beat
        .unwrap_or_else(|| table.songs.last().map_or(from + 64.0, |song| song.end_beats));
    if until <= from {
        return Err(format!("nothing to play: from beat {from} until beat {until}"));
    }
    Ok((from, until))
}

/// Play the rehearsal; what was sent, in words.
#[cfg(unix)]
pub fn run(options: &Options) -> Result<String, String> {
    use midir::os::unix::VirtualOutput as _;
    let text = std::fs::read_to_string(&options.table).map_err(|why| format!("{}: {why}", options.table.display()))?;
    let table: Arrangement = serde_json::from_str(&text).map_err(|why| format!("{}: {why}", options.table.display()))?;
    table.check().map_err(|why| format!("the table can't be followed: {why}"))?;
    let (from, until) = span(&table, options)?;
    let stream = if options.mtc {
        midi_sync::rehearsal::timecode(table.seconds_at(from), table.seconds_at(until), options.rate, options.offset)
    } else {
        midi_sync::rehearsal::clock(&table, from, until)
    };
    let mut port = midir::MidiOutput::new(&options.port)
        .map_err(|why| why.to_string())?
        .create_virtual(&options.port)
        .map_err(|why| why.to_string())?;
    let source = if options.mtc { "mtc" } else { "midi_clock" };
    eprintln!("studio rehearse: port \"{}\" open. In the Studio that follows:", options.port);
    eprintln!(
        "  studio do transport_link.follow_clock 'source={{\"kind\":\"{source}\",\"port\":\"in:{0}:{0}\"}}'",
        options.port
    );
    if options.mtc {
        eprintln!("  studio do transport_link.set_clock_offset seconds={}", -options.offset);
    }
    eprintln!(
        "studio rehearse: beat {from} ({:.3} s) to beat {until} ({:.3} s), {} messages, starting in 5 s",
        table.seconds_at(from),
        table.seconds_at(until),
        stream.len()
    );
    // Time for the follower to be pointed at the port.
    std::thread::sleep(Duration::from_secs(5));
    let began = Instant::now();
    for (at, bytes) in &stream {
        let due = Duration::from_micros(*at);
        if let Some(wait) = due
            .checked_sub(began.elapsed())
            .and_then(|wait| wait.checked_sub(Duration::from_millis(2)))
        {
            std::thread::sleep(wait);
        }
        while began.elapsed() < due {
            std::hint::spin_loop();
        }
        port.send(bytes).map_err(|why| why.to_string())?;
    }
    Ok(format!(
        "sent {} messages over {:.1} s\n",
        stream.len(),
        began.elapsed().as_secs_f64()
    ))
}

#[cfg(not(unix))]
pub fn run(_options: &Options) -> Result<String, String> {
    Err("a rehearsal sends from a virtual MIDI port: on macOS and Linux".into())
}
