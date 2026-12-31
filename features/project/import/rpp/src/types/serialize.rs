//! Serialization trait for RPP chunk types.
//!
//! Provides a consistent interface for serializing REAPER data structures
//! back to valid RPP chunk text.

use super::envelope::Envelope;
use super::fx_chain::FxChain;
use super::item::{ChannelMode, FadeCurveType, Item, PitchMode, SoloState, SourceBlock, SourceType, Take};
use super::marker_region::{MarkerRegion, MarkerRegionCollection};
use super::project::ReaperProject;
use super::time_tempo::{TempoTimeEnvelope, TempoTimePoint};
use super::track::{AutomationMode, FolderState, FreeMode, MonitorMode, RecordMode, Track, TrackSoloState};

/// Trait for types that can serialize themselves to valid REAPER RPP chunk text.
///
/// # Example
///
/// ```ignore
/// use rpp::RppSerialize;
///
/// let track = Track::default();
/// let rpp_text = track.to_rpp_string();
/// // => "<TRACK\n  NAME \"\"\n  ...\n>\n"
/// ```
pub trait RppSerialize {
    /// Serialize to RPP text with no leading indentation.
    fn to_rpp_string(&self) -> String {
        let mut out = String::new();
        self.write_rpp(&mut out, "");
        out
    }

    /// Write RPP text to a buffer at the given indentation prefix.
    ///
    /// Implementations should prepend `indent` to each top-level line they emit,
    /// and pass a deeper indent (e.g. `format!("{}  ", indent)`) to nested children.
    fn write_rpp(&self, out: &mut String, indent: &str);
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn b(v: bool) -> i32 {
    if v { 1 } else { 0 }
}

fn rpp_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// Format a string as an RPP token: bare when it's a "simple" identifier
/// (alphanumeric / underscore / dash / dot, no spaces or special chars),
/// otherwise wrap in double quotes with `rpp_escape`. The official PT
/// Reaper Converter uses the same rule (`NAME ClickPrint_03` vs
/// `NAME "10 REASON WHY demo"`).
pub(crate) fn rpp_token(s: &str) -> String {
    let needs_quotes = s.is_empty() || s.chars().any(|c| !(c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.'));
    if needs_quotes {
        format!("\"{}\"", rpp_escape(s))
    } else {
        s.to_string()
    }
}

fn fade_curve_to_i32(c: &FadeCurveType) -> i32 {
    match c {
        FadeCurveType::Linear => 0,
        FadeCurveType::Square => 1,
        FadeCurveType::SlowStartEnd => 2,
        FadeCurveType::FastStart => 3,
        FadeCurveType::FastEnd => 4,
        FadeCurveType::Bezier => 5,
        FadeCurveType::Unknown(v) => *v,
    }
}

/// A fade's shape as REAPER writes it: `1`, or `1.1` with its tenth.
fn fade_shape(c: &FadeCurveType, tenth: bool) -> String {
    let whole = fade_curve_to_i32(c);
    if tenth { format!("{whole}.1") } else { whole.to_string() }
}

fn solo_state_to_i32(s: &SoloState) -> i32 {
    match s {
        SoloState::NotSoloed => 0,
        SoloState::Soloed => -1,
        SoloState::SoloOverridden => 1,
        SoloState::Unknown(v) => *v,
    }
}

fn pitch_mode_to_i32(p: &PitchMode) -> i32 {
    match p {
        PitchMode::ProjectDefault => -1,
        PitchMode::SoundTouchPreset1 => 0,
        PitchMode::SoundTouchPreset2 => 1,
        PitchMode::SoundTouchPreset3 => 2,
        PitchMode::DiracLE(n) => 65536 + *n as i32,
        PitchMode::LowQualityWindowed(n) => 131072 + *n as i32,
        PitchMode::ElastiquePro(n) => 196608 + *n as i32,
        PitchMode::ElastiqueEfficient(n) => 262144 + *n as i32,
        PitchMode::ElastiqueSoloist(n) => 327680 + *n as i32,
        PitchMode::Elastique21Pro(n) => 393216 + *n as i32,
        PitchMode::Elastique21Efficient(n) => 458752 + *n as i32,
        PitchMode::Elastique21Soloist(n) => 524288 + *n as i32,
        PitchMode::Unknown(v) => *v,
    }
}

fn automation_mode_to_i32(m: &AutomationMode) -> i32 {
    match m {
        AutomationMode::TrimRead => 0,
        AutomationMode::Read => 1,
        AutomationMode::Touch => 2,
        AutomationMode::Write => 3,
        AutomationMode::Latch => 4,
        AutomationMode::Unknown(v) => *v,
    }
}

fn track_solo_to_i32(s: &TrackSoloState) -> i32 {
    match s {
        TrackSoloState::NoSolo => 0,
        TrackSoloState::Solo => 1,
        TrackSoloState::SoloInPlace => 2,
        TrackSoloState::Unknown(v) => *v,
    }
}

fn folder_state_to_i32(f: &FolderState) -> i32 {
    match f {
        FolderState::Regular => 0,
        FolderState::FolderParent => 1,
        FolderState::LastInFolder => 2,
        FolderState::Unknown(v) => *v,
    }
}

fn free_mode_to_i32(f: &FreeMode) -> i32 {
    match f {
        FreeMode::Disabled => 0,
        FreeMode::FreeItemPositioning => 1,
        FreeMode::FixedItemLanes => 2,
        FreeMode::Unknown(v) => *v,
    }
}

fn monitor_mode_to_i32(m: &MonitorMode) -> i32 {
    match m {
        MonitorMode::Off => 0,
        MonitorMode::On => 1,
        MonitorMode::Auto => 2,
        MonitorMode::Unknown(v) => *v,
    }
}

fn record_mode_to_i32(r: &RecordMode) -> i32 {
    match r {
        RecordMode::Input => 0,
        RecordMode::OutputStereo => 1,
        RecordMode::DisableMonitor => 2,
        RecordMode::OutputStereoLatencyComp => 3,
        RecordMode::OutputMidi => 4,
        RecordMode::OutputMono => 5,
        RecordMode::OutputMonoLatencyComp => 6,
        RecordMode::MidiOverdub => 7,
        RecordMode::MidiReplace => 8,
        RecordMode::MidiTouchReplace => 9,
        RecordMode::OutputMultichannel => 10,
        RecordMode::OutputMultichannelLatencyComp => 11,
        RecordMode::Unknown(v) => *v,
    }
}

fn envelope_shape_to_i32(s: &super::envelope::EnvelopePointShape) -> i32 {
    use super::envelope::EnvelopePointShape;
    match s {
        EnvelopePointShape::Linear => 0,
        EnvelopePointShape::Square => 1,
        EnvelopePointShape::SlowStartEnd => 2,
        EnvelopePointShape::FastStart => 3,
        EnvelopePointShape::FastEnd => 4,
        EnvelopePointShape::Bezier => 5,
        EnvelopePointShape::Default => -1,
    }
}

/// Inverse of `ChannelMode::from(i32)` — the `CHANMODE` field value.
fn channel_mode_to_i32(m: &ChannelMode) -> i32 {
    match m {
        ChannelMode::Normal => 0,
        ChannelMode::ReverseStereo => 1,
        ChannelMode::MonoDownmix => 2,
        ChannelMode::MonoLeft => 3,
        ChannelMode::MonoRight => 4,
        // Mono channels 3..=64 encode as ch+2, 65..=128 as ch+66.
        ChannelMode::MonoChannel(ch) => {
            let ch = i32::from(*ch);
            if ch <= 64 { ch + 2 } else { ch + 66 }
        }
        // Stereo pairs 1..=64 encode as ch+66, 67..=128 as ch+128.
        ChannelMode::StereChannel(ch) => {
            let ch = i32::from(*ch);
            if ch <= 64 { ch + 66 } else { ch + 128 }
        }
        ChannelMode::Unknown(v) => *v,
    }
}

fn item_timebase_to_i32(t: &super::item::ItemTimebase) -> i32 {
    match t {
        super::item::ItemTimebase::ProjectDefault => -1,
        super::item::ItemTimebase::Time => 0,
        super::item::ItemTimebase::Beats => 1,
        super::item::ItemTimebase::BeatsPositionOnly => 2,
        super::item::ItemTimebase::Unknown(v) => *v,
    }
}

/// Re-indent a raw content block so each line gets the given indent prefix.
/// Structural lines (`<TAG` and `>`) get the base indent; content lines get one deeper.
fn write_raw_block(out: &mut String, raw: &str, indent: &str) {
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with('<') || trimmed == ">" {
            out.push_str(indent);
            out.push_str(trimmed);
            out.push('\n');
        } else {
            out.push_str(indent);
            out.push_str("  ");
            out.push_str(trimmed);
            out.push('\n');
        }
    }
}

// ---------------------------------------------------------------------------
// SourceBlock
// ---------------------------------------------------------------------------

impl RppSerialize for SourceBlock {
    fn write_rpp(&self, out: &mut String, indent: &str) {
        // If we have raw content, use it for fidelity
        if !self.raw_content.is_empty() {
            write_raw_block(out, &self.raw_content, indent);
            return;
        }

        let tag = match &self.source_type {
            SourceType::Wave => "WAVE",
            SourceType::Mp3 => "MP3",
            SourceType::Midi => "MIDI",
            SourceType::Video => "VIDEO",
            SourceType::Section => "SECTION",
            SourceType::Empty => "EMPTY",
            SourceType::Flac => "FLAC",
            SourceType::Vorbis => "VORBIS",
            SourceType::OfflineWave => "_OFFLINE_WAVE",
            SourceType::Unknown(s) => s.as_str(),
        };

        let inner = format!("{}  ", indent);
        out.push_str(&format!("{}<SOURCE {}\n", indent, tag));

        if let Some(midi) = &self.midi_data {
            // Serialize MIDI source data
            out.push_str(&format!(
                "{}HASDATA {} {} {}\n",
                inner,
                if midi.has_data { 1 } else { 0 },
                midi.ticks_per_qn,
                midi.ticks_timebase.as_deref().unwrap_or("QN")
            ));
            if let Some(interp) = midi.cc_interp {
                out.push_str(&format!("{}CCINTERP {}\n", inner, interp));
            }
            if let Some(ref guid) = midi.pooled_evts_guid {
                out.push_str(&format!("{}POOLEDEVTS {}\n", inner, guid));
            }

            // Write events in stream order (preserves interleaving)
            if !midi.event_stream.is_empty() {
                for evt in &midi.event_stream {
                    match evt {
                        crate::types::item::MidiSourceEvent::Midi(e) => {
                            out.push_str(&format!("{}{} {}", inner, e.tag(), e.delta_ticks));
                            for byte in &e.bytes {
                                out.push_str(&format!(" {:02x}", byte));
                            }
                            out.push('\n');
                        }
                        crate::types::item::MidiSourceEvent::Extended(x) => {
                            let tag_char = if x.selected { "x" } else { "X" };
                            out.push_str(&format!("{}<{} {}\n", inner, tag_char, x.fields.join(" ")));
                            for line in &x.data_lines {
                                out.push_str(&format!("{}{}\n", inner, line));
                            }
                            out.push_str(&format!("{}>\n", inner));
                        }
                    }
                }
            } else {
                // Fallback: write from events vec directly
                for e in &midi.events {
                    out.push_str(&format!("{}{} {}", inner, e.tag(), e.delta_ticks));
                    for byte in &e.bytes {
                        out.push_str(&format!(" {:02x}", byte));
                    }
                    out.push('\n');
                }
            }

            if let Some(ref ignt) = midi.ignore_tempo {
                out.push_str(&format!(
                    "{}IGNTEMPO {} {} {} {}\n",
                    inner,
                    if ignt.enabled { 1 } else { 0 },
                    ignt.bpm,
                    ignt.numerator,
                    ignt.denominator
                ));
            }
            for vl in &midi.vel_lanes {
                out.push_str(&format!(
                    "{}VELLANE {} {} {}\n",
                    inner, vl.lane_type, vl.midi_editor_height, vl.inline_editor_height
                ));
            }
            if let Some(ref bpf) = midi.bank_program_file {
                out.push_str(&format!("{}BANKPROGRAMFILE \"{}\"\n", inner, bpf));
            }
            if let Some(ref cev) = midi.cfg_edit_view {
                out.push_str(&format!("{}CFGEDITVIEW {}\n", inner, cev.join(" ")));
            }
            if let Some(ref ce) = midi.cfg_edit {
                out.push_str(&format!("{}CFGEDIT {}\n", inner, ce.join(" ")));
            }
            if let Some(ref ef) = midi.evt_filter {
                out.push_str(&format!("{}EVTFILTER {}\n", inner, ef.join(" ")));
            }
            if let Some(ref guid) = midi.guid {
                out.push_str(&format!("{}GUID {}\n", inner, guid));
            }
            for line in &midi.unknown_lines {
                out.push_str(&format!("{}{}\n", inner, line));
            }
        } else if !self.file_path.is_empty() {
            out.push_str(&format!("{}FILE \"{}\"\n", inner, rpp_escape(&self.file_path)));
        }
        out.push_str(&format!("{}>\n", indent));
    }
}

// ---------------------------------------------------------------------------
// Take
// ---------------------------------------------------------------------------

impl Take {
    /// Serialize this take. The `emit_marker` flag controls whether a
    /// `TAKE` / `TAKE SEL` line is emitted before the properties — this
    /// must be `false` for the first take of an item (REAPER reads the
    /// first take's properties directly off the ITEM block; emitting a
    /// `TAKE` marker for it would create a phantom empty take #0).
    fn write_take(&self, out: &mut String, indent: &str, emit_marker: bool) {
        if emit_marker {
            if self.is_selected {
                out.push_str(&format!("{}TAKE SEL\n", indent));
            } else {
                out.push_str(&format!("{}TAKE\n", indent));
            }
        }
        if !self.name.is_empty() {
            out.push_str(&format!("{}NAME {}\n", indent, rpp_token(&self.name)));
        }
        if let Some(vp) = &self.volpan {
            out.push_str(&format!(
                "{}VOLPAN {} {} {} {}\n",
                indent, vp.item_trim, vp.take_pan, vp.take_volume, vp.take_pan_law
            ));
        }
        if self.slip_offset != 0.0 {
            out.push_str(&format!("{}SOFFS {}\n", indent, self.slip_offset));
        }
        if let Some(pr) = &self.playrate {
            out.push_str(&format!(
                "{}PLAYRATE {} {} {} {} {} {}\n",
                indent,
                pr.rate,
                b(pr.preserve_pitch),
                pr.pitch_adjust,
                pitch_mode_to_i32(&pr.pitch_mode),
                pr.unknown_field_5,
                pr.unknown_field_6
            ));
        }
        out.push_str(&format!("{}CHANMODE {}\n", indent, channel_mode_to_i32(&self.channel_mode)));
        if let Some(color) = self.take_color {
            out.push_str(&format!("{}TAKECOLOR {}\n", indent, color));
        }
        if let Some(guid) = &self.take_guid {
            out.push_str(&format!("{}GUID {}\n", indent, guid));
        }
        if let Some(rp) = self.rec_pass {
            out.push_str(&format!("{}RECPASS {}\n", indent, rp));
        }
        // REAPER writes a take's stretch markers between its scalar fields
        // and its `<SOURCE>` block.
        for sm in &self.stretch_markers {
            out.push_str(&format!("{}SM {} {}", indent, sm.position, sm.source_position));
            if let Some(rate) = sm.rate {
                out.push_str(&format!(" {}", rate));
            }
            out.push('\n');
        }
        for marker in &self.markers {
            out.push_str(&format!(
                "{}TKM {} {} {}",
                indent,
                marker.position,
                rpp_token(&marker.name),
                marker.color
            ));
            if let Some(length) = marker.length {
                out.push_str(&format!(" {}", length));
            }
            out.push('\n');
        }
        if let Some(source) = &self.source {
            source.write_rpp(out, indent);
        }
        // `<EXT>` and any other nested block read under this take.
        for block in &self.extra_blocks {
            write_raw_block(out, block, indent);
        }
    }
}

// ---------------------------------------------------------------------------
// Item
// ---------------------------------------------------------------------------

/// The item's first take, as ONE value ready to be written inline.
///
/// An RPP item stores take #0's fields at item level — that is the
/// format, not a quirk — so the parser fills both `Item::{name, volpan,
/// slip_offset, playrate, channel_mode, take_guid, rec_pass,
/// stretch_markers}` and `Item::takes[0]`. The serializer must therefore
/// pick ONE of the two to write. Item-level values win where present
/// (the builder sets `Item::name` while `takes[0].name` holds the source
/// path); the take supplies everything the item has no slot for
/// (`take_color`, `source`, `extra_blocks`).
fn first_take_of(item: &Item) -> Take {
    let base = item.takes.first().cloned().unwrap_or_default();
    Take {
        is_selected: base.is_selected,
        name: if item.name.is_empty() { base.name } else { item.name.clone() },
        volpan: item.volpan.clone().or(base.volpan),
        slip_offset: if item.slip_offset == 0.0 {
            base.slip_offset
        } else {
            item.slip_offset
        },
        playrate: item.playrate.clone().or(base.playrate),
        channel_mode: if matches!(item.channel_mode, ChannelMode::Normal) {
            base.channel_mode
        } else {
            item.channel_mode
        },
        take_color: base.take_color,
        take_guid: item.take_guid.clone().or(base.take_guid),
        rec_pass: item.rec_pass.or(base.rec_pass),
        source: base.source,
        stretch_markers: if item.stretch_markers.is_empty() {
            base.stretch_markers
        } else {
            item.stretch_markers.clone()
        },
        markers: base.markers,
        extra_blocks: base.extra_blocks,
    }
}

impl RppSerialize for Item {
    fn write_rpp(&self, out: &mut String, indent: &str) {
        // If raw_content is available, use it for round-trip fidelity
        if !self.raw_content.is_empty() {
            write_raw_block(out, &self.raw_content, indent);
            return;
        }

        let inner = format!("{}  ", indent);

        out.push_str(&format!("{}<ITEM\n", indent));
        out.push_str(&format!("{}POSITION {}\n", inner, self.position));
        out.push_str(&format!("{}SNAPOFFS {}\n", inner, self.snap_offset));
        out.push_str(&format!("{}LENGTH {}\n", inner, self.length));
        out.push_str(&format!("{}LOOP {}\n", inner, b(self.loop_source)));
        out.push_str(&format!("{}ALLTAKES {}\n", inner, b(self.play_all_takes)));
        if let Some(color) = self.color {
            out.push_str(&format!("{}COLOR {}\n", inner, color));
        }
        if let Some(beat) = &self.beat {
            out.push_str(&format!("{}BEAT {}\n", inner, item_timebase_to_i32(beat)));
        }
        out.push_str(&format!("{}SEL {}\n", inner, b(self.selected)));
        if let Some(group) = self.group {
            out.push_str(&format!("{}GROUP {}\n", inner, group));
        }

        if let Some(fi) = &self.fade_in {
            out.push_str(&format!(
                "{}FADEIN {} {} {} {} {} {} {}\n",
                inner,
                fade_shape(&fi.curve_type, fi.shape_tenth),
                fi.time,
                fi.auto_time,
                fi.unknown_field_4,
                fi.unknown_field_5,
                fi.curve,
                fi.unknown_field_7
            ));
        }
        if let Some(fo) = &self.fade_out {
            out.push_str(&format!(
                "{}FADEOUT {} {} {} {} {} {} {}\n",
                inner,
                fade_shape(&fo.curve_type, fo.shape_tenth),
                fo.time,
                fo.auto_time,
                fo.unknown_field_4,
                fo.unknown_field_5,
                fo.curve,
                fo.unknown_field_7
            ));
        }
        if let Some(m) = &self.mute {
            out.push_str(&format!("{}MUTE {} {}\n", inner, b(m.muted), solo_state_to_i32(&m.solo_state)));
        }
        // Vertical geometry. REAPER has NO `LANE` token in an ITEM at any
        // version — the per-item lane lives in `YPOS <y> <height> [mode]`,
        // which is also what `Item::lane` is derived from at parse time.
        // Emitting `LANE` made REAPER reject the whole project with
        // "Project tokens not recognized: LANE".
        if let Some(yp) = self.y_pos {
            out.push_str(&format!("{}YPOS {} {} {}\n", inner, yp.y, yp.height, yp.mode));
        }
        if let Some(iguid) = &self.item_guid {
            out.push_str(&format!("{}IGUID {}\n", inner, iguid));
        }
        if let Some(iid) = self.item_id {
            out.push_str(&format!("{}IID {}\n", inner, iid));
        }

        // Takes — REAPER reads the FIRST take's properties directly off the
        // ITEM block, with no `TAKE` marker; subsequent takes get one
        // (`TAKE SEL` for the active one). The item-level NAME / VOLPAN /
        // SOFFS / PLAYRATE / CHANMODE / GUID / RECPASS / SM fields ARE
        // take #0's — writing them here *and* letting the loop write
        // `takes[0]` is what emitted every take twice.
        // An item whose first take opened with its own `TAKE` line is
        // written that way (`first_take_marked`).
        first_take_of(self).write_take(out, &inner, self.first_take_marked);
        for take in self.takes.iter().skip(1) {
            take.write_take(out, &inner, true);
        }

        out.push_str(&format!("{}>\n", indent));
    }
}

// ---------------------------------------------------------------------------
// Envelope
// ---------------------------------------------------------------------------

impl RppSerialize for Envelope {
    fn write_rpp(&self, out: &mut String, indent: &str) {
        let inner = format!("{}  ", indent);

        out.push_str(&format!("{}<{}\n", indent, self.envelope_type));
        out.push_str(&format!("{}EGUID {}\n", inner, self.guid));
        out.push_str(&format!("{}ACT {} -1\n", inner, b(self.active)));
        out.push_str(&format!("{}VIS {} {} 1\n", inner, b(self.visible), b(self.show_in_lane)));
        out.push_str(&format!("{}LANEHEIGHT {} 0\n", inner, self.lane_height));
        out.push_str(&format!("{}ARM {}\n", inner, b(self.armed)));
        out.push_str(&format!("{}DEFSHAPE {} -1 -1\n", inner, self.default_shape));
        if self.fader_scaled {
            out.push_str(&format!("{}VOLTYPE 1\n", inner));
        }

        for pt in &self.points {
            out.push_str(&format!(
                "{}PT {:.6} {:.6} {}",
                inner,
                pt.position,
                pt.value,
                envelope_shape_to_i32(&pt.shape)
            ));
            if let Some(ts) = pt.time_sig {
                out.push_str(&format!(" {}", ts));
            }
            if let Some(sel) = pt.selected {
                out.push_str(&format!(" {}", b(sel)));
            }
            if let Some(unk) = pt.unknown_field_6 {
                out.push_str(&format!(" {}", unk));
            }
            if let Some(tension) = pt.bezier_tension {
                out.push_str(&format!(" {}", tension));
            }
            out.push('\n');
        }

        for ai in &self.automation_items {
            out.push_str(&format!(
                "{}POOLEDENVINST {} {} {} {} {} {} {} {} {} {} {} {} {} {} {} {}\n",
                inner,
                ai.pool_index,
                ai.position,
                ai.length,
                ai.start_offset,
                ai.play_rate,
                b(ai.selected),
                ai.baseline,
                ai.amplitude,
                b(ai.loop_enabled),
                ai.position_qn,
                ai.length_qn,
                ai.instance_index,
                b(ai.muted),
                ai.start_offset_qn,
                ai.transition_time,
                ai.volume_envelope_max
            ));
        }

        for ext in &self.extension_data {
            write_raw_block(out, &ext.raw_content, &inner);
        }

        out.push_str(&format!("{}>\n", indent));
    }
}

// ---------------------------------------------------------------------------
// Track
// ---------------------------------------------------------------------------

impl RppSerialize for Track {
    fn write_rpp(&self, out: &mut String, indent: &str) {
        // If raw_content is available and non-empty, prefer it for fidelity
        if !self.raw_content.is_empty() {
            write_raw_block(out, &self.raw_content, indent);
            return;
        }

        let inner = format!("{}  ", indent);

        // Inline GUID form on the `<TRACK` line itself is what the official
        // PT Reaper Converter emits (and what REAPER produces when saving).
        // The redundant `TRACKID` line that follows is also emitted by
        // REAPER and keeps backwards-compatibility with older tooling that
        // looks only at the line form.
        if let Some(id) = &self.track_id {
            out.push_str(&format!("{}<TRACK {}\n", indent, id));
        } else {
            out.push_str(&format!("{}<TRACK\n", indent));
        }
        out.push_str(&format!("{}NAME {}\n", inner, rpp_token(&self.name)));
        if let Some(id) = &self.track_id {
            out.push_str(&format!("{}TRACKID {}\n", inner, id));
        }
        if let Some(pc) = self.peak_color {
            out.push_str(&format!("{}PEAKCOL {}\n", inner, pc));
        }
        if let Some(beat) = self.beat {
            out.push_str(&format!("{}BEAT {}\n", inner, beat));
        }
        // Only emit SEL when it's non-default. REAPER treats absent SEL as 0
        // (track not in the editor selection); we don't need to bake the
        // default in to every track and the official PT Reaper Converter
        // also omits it for unselected tracks.
        if self.selected {
            out.push_str(&format!("{}SEL {}\n", inner, b(self.selected)));
        }
        if self.locked {
            out.push_str(&format!("{}LOCK {}\n", inner, b(self.locked)));
        }
        out.push_str(&format!("{}AUTOMODE {}\n", inner, automation_mode_to_i32(&self.automation_mode)));
        if let Some(mode) = self.pan_mode {
            out.push_str(&format!("{}PANMODE {}\n", inner, mode));
        }

        if let Some(width) = self.width {
            out.push_str(&format!("{}WIDTH {}\n", inner, width));
        }

        if let Some(vp) = &self.volpan {
            // REAPER's TRACK-level VOLPAN takes 5 fields:
            //   vol pan pan_law pan_mode_2 show_pan_widget
            // The trailing two are reserved/UI flags; the official
            // PT Reaper Converter (and our setlist/convert paths)
            // emit `-1 1` as the defaults. The dawfile-reaper parser
            // (io.rs:226) reads only the first three and ignores
            // extras, so round-trip is lossless.
            out.push_str(&format!(
                "{}VOLPAN {} {} {} {} {}\n",
                inner, vp.volume, vp.pan, vp.pan_law, vp.dual_left, vp.dual_right
            ));
        }
        // Always emit MUTESOLO, even at the default (`0 0 0`). REAPER tolerates
        // its absence, but matching the official PT Reaper Converter (which
        // always emits it) keeps line-by-line diffs stable.
        let (m, s, sd) = match &self.mutesolo {
            Some(ms) => (b(ms.mute), track_solo_to_i32(&ms.solo), b(ms.solo_defeat)),
            None => (0, 0, 0),
        };
        out.push_str(&format!("{}MUTESOLO {} {} {}\n", inner, m, s, sd));
        if self.invert_phase {
            out.push_str(&format!("{}IPHASE {}\n", inner, b(self.invert_phase)));
        }
        if let Some(f) = &self.folder {
            out.push_str(&format!(
                "{}ISBUS {} {}\n",
                inner,
                folder_state_to_i32(&f.folder_state),
                f.indentation
            ));
        }
        if let Some(bc) = &self.bus_compact {
            out.push_str(&format!(
                "{}BUSCOMP {} {} {} {} {}\n",
                inner, bc.arrange_collapse, bc.mixer_collapse, bc.wiring_collapse, bc.wiring_x, bc.wiring_y
            ));
        }
        if let Some(sim) = &self.show_in_mixer {
            out.push_str(&format!(
                "{}SHOWINMIX {} {} {} {} {} {} {} {}\n",
                inner,
                b(sim.show_in_mixer),
                sim.unknown_field_2,
                sim.unknown_field_3,
                b(sim.show_in_track_list),
                sim.unknown_field_5,
                sim.unknown_field_6,
                sim.unknown_field_7,
                sim.unknown_field_8
            ));
        }
        if let Some(fm) = self.free_mode {
            out.push_str(&format!("{}FREEMODE {}\n", inner, free_mode_to_i32(&fm)));
        }
        // Track-group membership. REAPER omits the line entirely when a
        // track is in no group, and trims trailing zero fields; matching
        // that keeps an ungrouped project byte-identical through a
        // round-trip. Slots 65-128 have no known line — see
        // `TrackGrouping::to_rpp_fields`.
        for (key, fields) in [
            ("GROUP_FLAGS", self.group_flags.as_deref()),
            ("GROUP_FLAGS_HIGH", self.group_flags_high.as_deref()),
        ] {
            // Written as read, trailing zeros too (REAPER writes all 25
            // fields: vienna_couch, the golden template).
            let Some(fields) = fields.filter(|fields| !fields.is_empty()) else {
                continue;
            };
            let joined = fields.iter().map(u32::to_string).collect::<Vec<_>>().join(" ");
            out.push_str(&format!("{inner}{key} {joined}\n"));
        }
        if let Some(fl) = &self.fixed_lanes {
            out.push_str(&format!(
                "{}FIXEDLANES {} {} {} {} {}\n",
                inner,
                fl.bitfield,
                b(fl.allow_editing),
                b(fl.show_play_only_lane),
                b(fl.mask_playback),
                fl.recording_behavior
            ));
        }
        if let Some(ls) = &self.lane_solo {
            out.push_str(&format!(
                "{}LANESOLO {} {} {} {} {} {} {} {}\n",
                inner,
                ls.playing_lanes,
                ls.unknown_field_2,
                ls.unknown_field_3,
                ls.unknown_field_4,
                ls.unknown_field_5,
                ls.unknown_field_6,
                ls.unknown_field_7,
                ls.unknown_field_8
            ));
        }
        if let Some(lr) = &self.lane_record {
            out.push_str(&format!(
                "{}LANEREC {} {} {}\n",
                inner, lr.record_enabled_lane, lr.comping_enabled_lane, lr.last_comping_lane
            ));
        }
        if let Some(ln) = &self.lane_names {
            // REAPER's format is names only — `LANENAME "Lane" C1 1 2 3` —
            // no leading count (lane_count is derived metadata, not a field).
            out.push_str(&format!("{}LANENAME", inner));
            for name in &ln.lane_names {
                out.push_str(&format!(" \"{}\"", rpp_escape(name)));
            }
            out.push('\n');
        }
        if let Some(n) = self.item_lanes {
            out.push_str(&format!("{}ITEMLANES {}\n", inner, n));
        }
        for a in &self.comp_areas {
            out.push_str(&format!(
                "{}LINKEDLANE {} {} {} {} {} {} {}\n",
                inner, a.start, a.end, a.source_lane, a.comp_lane, a.unknown_field_5, a.fade_in, a.fade_out
            ));
        }
        if let Some(rec) = &self.record {
            out.push_str(&format!(
                "{}REC {} {} {} {} {} {} {}\n",
                inner,
                b(rec.armed),
                rec.input,
                monitor_mode_to_i32(&rec.monitor),
                record_mode_to_i32(&rec.record_mode),
                b(rec.monitor_track_media),
                b(rec.preserve_pdc_delayed),
                rec.record_path
            ));
        }
        if let Some(th) = &self.track_height {
            out.push_str(&format!("{}TRACKHEIGHT {} {}\n", inner, th.height, b(th.folder_override)));
        }
        if let Some(iq) = &self.input_quantize {
            out.push_str(&format!(
                "{}INQ {} {} {} {} {} {} {} {}\n",
                inner,
                b(iq.quantize_midi),
                iq.quantize_to_pos,
                b(iq.quantize_note_offs),
                iq.quantize_to,
                iq.quantize_strength,
                iq.swing_strength,
                iq.quantize_range_min,
                iq.quantize_range_max
            ));
        }
        out.push_str(&format!("{}NCHAN {}\n", inner, self.channel_count));
        // The master-send-channel-count line. REAPER inherits the value from
        // NCHAN by default; the official PT Reaper Converter always emits
        // it explicitly. Including it keeps line-by-line diffs stable.
        out.push_str(&format!("{}MAINSEND_NCH {}\n", inner, self.channel_count));
        if let Some(cfg) = &self.rec_cfg {
            out.push_str(&format!("{}RECCFG {}\n", inner, cfg));
        }
        if let Some(mcm) = &self.midi_color_map_fn {
            out.push_str(&format!("{}MIDICOLORMAPFN \"{}\"\n", inner, rpp_escape(mcm)));
        }
        // `FX 1` (FX-enabled) is the REAPER default — only emit when
        // disabled. The official PT Reaper Converter also omits it for
        // FX-enabled tracks.
        // REAPER always writes it; the reader reads none as off.
        out.push_str(&format!("{}FX {}\n", inner, b(self.fx_enabled)));
        if let Some(perf) = self.perf {
            out.push_str(&format!("{}PERF {}\n", inner, perf));
        }
        if let Some((offset, flags)) = self.play_offset {
            out.push_str(&format!("{}PLAYOFFS {} {}\n", inner, offset, flags));
        }
        if let Some((tcp, mcp)) = &self.layouts {
            out.push_str(&format!("{}LAYOUTS \"{}\" \"{}\"\n", inner, rpp_escape(tcp), rpp_escape(mcp)));
        }

        // Master send
        if let Some(ms) = &self.master_send {
            out.push_str(&format!("{}MAINSEND {} {}\n", inner, b(ms.enabled), ms.unknown_field_2));
        }

        // Receives
        for recv in &self.receives {
            out.push_str(&format!(
                "{}AUXRECV {} {} {} {} {} {} {} {} {} {} {} {}\n",
                inner,
                recv.source_track_index,
                recv.mode,
                recv.volume,
                recv.pan,
                b(recv.mute),
                b(recv.mono_sum),
                b(recv.invert_polarity),
                recv.source_audio_channels,
                recv.dest_audio_channels,
                recv.pan_law,
                recv.midi_channels,
                recv.automation_mode
            ));
        }

        // Hardware outputs
        for hw in &self.hardware_outputs {
            out.push_str(&format!(
                "{}HWOUT {} {} {} {} {} {} {} {} {}\n",
                inner,
                hw.output_index,
                hw.send_mode,
                hw.volume,
                hw.pan,
                b(hw.mute),
                b(hw.invert_polarity),
                hw.send_source_channel,
                hw.unknown_field_8,
                hw.automation_mode
            ));
        }

        // MIDI output
        if let Some(mo) = &self.midi_output {
            out.push_str(&format!("{}MIDIOUT {}", inner, mo.value()));
            if let Some(second) = mo.second {
                out.push_str(&format!(" {}", second));
            }
            out.push('\n');
        }

        // MIDI note names
        if !self.midi_note_names.is_empty() {
            out.push_str(&format!("{inner}<MIDINOTENAMES\n"));
        }
        for nn in &self.midi_note_names {
            out.push_str(&format!(
                "{}  {} {} \"{}\" {} {}\n",
                inner,
                nn.channel,
                nn.note_number,
                rpp_escape(&nn.note_name),
                nn.unknown_field_4,
                nn.note_number_2
            ));
        }
        if !self.midi_note_names.is_empty() {
            out.push_str(&format!("{inner}>\n"));
        }

        // Extension data
        for (key, value) in &self.extension_data {
            out.push_str(&format!("{}EXT {} {}\n", inner, key, value));
        }

        // Input FX chain
        if let Some(ifx) = &self.input_fx {
            write_chain_block(out, &inner, "FXCHAIN_REC", ifx);
        }

        // FX chain
        if let Some(fx) = &self.fx_chain {
            fx.write_rpp(out, &inner);
        }

        // Envelopes
        for env in &self.envelopes {
            env.write_rpp(out, &inner);
        }

        // Items
        for item in &self.items {
            item.write_rpp(out, &inner);
        }

        out.push_str(&format!("{}>\n", indent));
    }
}

// ---------------------------------------------------------------------------
// MarkerRegion
// ---------------------------------------------------------------------------

impl MarkerRegion {
    /// Write this marker/region as RPP MARKER line(s).
    ///
    /// Regions emit two MARKER lines: the start (with name) and the end (with "").
    pub fn write_marker_line(&self, out: &mut String, indent: &str) {
        // MARKER id position name flags color locked B guid additional [lane]
        //
        // An empty GUID is written `""`, not left out: the fields after it
        // are positional, and `B  0 2` reads back with the `0` as the GUID
        // and the lane as `additional` — the lane silently lost.
        let guid = if self.guid.is_empty() {
            "\"\"".to_string()
        } else {
            self.guid.clone()
        };
        out.push_str(&format!(
            "{}MARKER {} {} \"{}\" {} {} {} B {} {}",
            indent,
            self.id,
            self.position,
            rpp_escape(&self.name),
            self.flags,
            self.color,
            self.locked,
            guid,
            self.additional,
        ));
        if let Some(lane) = self.lane {
            out.push_str(&format!(" {}", lane));
        }
        out.push('\n');

        // Regions emit a second MARKER line for the end position
        if let Some(end) = self.end_position {
            out.push_str(&format!("{}MARKER {} {} \"\" {}\n", indent, self.id, end, self.flags));
        }
    }
}

// ---------------------------------------------------------------------------
// TempoTimeEnvelope
// ---------------------------------------------------------------------------

impl RppSerialize for TempoTimeEnvelope {
    fn write_rpp(&self, out: &mut String, indent: &str) {
        if self.points.is_empty() {
            return;
        }

        let inner = format!("{}  ", indent);

        out.push_str(&format!("{}<TEMPOENVEX\n", indent));
        out.push_str(&format!("{}ACT 1 -1\n", inner));
        out.push_str(&format!("{}VIS 1 0 1\n", inner));
        out.push_str(&format!("{}LANEHEIGHT 0 0\n", inner));
        out.push_str(&format!("{}ARM 0\n", inner));
        out.push_str(&format!("{}DEFSHAPE 0 -1 -1\n", inner));

        for pt in &self.points {
            out.push_str(&format!("{}PT {:.12} {:.10} {}", inner, pt.position, pt.tempo, pt.shape));
            if let Some(ts) = pt.time_signature_encoded {
                out.push_str(&format!(" {}", ts.cast_unsigned()));
                // When time signature is present, emit the full PT line
                out.push_str(&format!(
                    " {} {} {} \"{}\" {} {} {}",
                    b(pt.selected),
                    pt.unknown1,
                    pt.bezier_tension,
                    rpp_escape(&pt.metronome_pattern),
                    pt.unknown2,
                    pt.unknown3,
                    pt.unknown4,
                ));
            } else if pt.bezier_tension != 0.0 {
                // As REAPER saves a curve with no meter: `PT 4.095 300 5 0 0 0 1`.
                out.push_str(&format!(" 0 {} {} {}", b(pt.selected), pt.unknown1, pt.bezier_tension));
            }
            out.push('\n');
        }

        out.push_str(&format!("{}>\n", indent));
    }
}

/// One property line: `KEY a b c`.
fn line(out: &mut String, indent: &str, key: &str, parts: &[String]) {
    out.push_str(indent);
    out.push_str(key);
    for part in parts {
        out.push(' ');
        out.push_str(part);
    }
    out.push('\n');
}

macro_rules! parts {
    ($($v:expr),* $(,)?) => { vec![$($v.to_string()),*] };
}

/// [`parts!`] as an array, for a call that only reads the strings (`&parts_slice![…]`).
macro_rules! parts_slice {
    ($($v:expr),* $(,)?) => { [$($v.to_string()),*] };
}

fn quoted(s: &str) -> String {
    format!("\"{}\"", rpp_escape(s))
}

/// An envelope block (`TEMPOENVEX`, `MASTERPLAYSPEEDENV`): its settings
/// (REAPER's defaults when the reader found none), then what `body` writes.
fn write_envelope_block(
    out: &mut String,
    indent: &str,
    name: &str,
    settings: Option<&super::project::EnvelopeSettings>,
    body: impl FnOnce(&mut String, &str),
) {
    let inner = format!("{}  ", indent);
    out.push_str(&format!("{}<{}\n", indent, name));
    match settings {
        Some(env) => {
            if let Some(guid) = &env.guid {
                line(out, &inner, "EGUID", std::slice::from_ref(guid));
            }
            line(out, &inner, "ACT", &parts_slice![env.active.0, env.active.1]);
            line(out, &inner, "VIS", &parts_slice![env.visible.0, env.visible.1, env.visible.2]);
            line(out, &inner, "LANEHEIGHT", &parts_slice![env.lane_height.0, env.lane_height.1]);
            line(out, &inner, "ARM", &parts_slice![env.armed]);
            line(
                out,
                &inner,
                "DEFSHAPE",
                &parts_slice![env.default_shape.0.to_value(), env.default_shape.1, env.default_shape.2],
            );
        }
        None => {
            line(out, &inner, "ACT", &parts_slice![1, -1]);
            line(out, &inner, "VIS", &parts_slice![1, 0, 1]);
            line(out, &inner, "LANEHEIGHT", &parts_slice![0, 0]);
            line(out, &inner, "ARM", &parts_slice![0]);
            line(out, &inner, "DEFSHAPE", &parts_slice![0, -1, -1]);
        }
    }
    body(out, &inner);
    out.push_str(&format!("{}>\n", indent));
}

/// A tempo point: position, tempo, shape; the rest of the line whenever
/// any of it is set (a time signature, selection, tension, a pattern).
fn write_tempo_point(out: &mut String, indent: &str, pt: &super::time_tempo::TempoTimePoint) {
    out.push_str(&format!("{}PT {:.12} {:.10} {}", indent, pt.position, pt.tempo, pt.shape));
    let more = pt.time_signature_encoded.is_some()
        || pt.selected
        || pt.unknown1 != 0
        || pt.bezier_tension != 0.0
        || !pt.metronome_pattern.is_empty()
        || (pt.unknown2, pt.unknown3, pt.unknown4) != (0, 0, 0);
    if more {
        out.push_str(&format!(
            " {} {} {} {} \"{}\" {} {} {}",
            pt.time_signature_encoded.unwrap_or(0).cast_unsigned(),
            b(pt.selected),
            pt.unknown1,
            pt.bezier_tension,
            rpp_escape(&pt.metronome_pattern),
            pt.unknown2,
            pt.unknown3,
            pt.unknown4,
        ));
    }
    out.push('\n');
}

/// Every project property the reader keeps (`ProjectProperties`), each as
/// the line it was read from; the unknown ones as their tokens.
fn write_properties(p: &super::project::ProjectProperties, out: &mut String, inner: &str) {
    let l = |out: &mut String, key: &str, parts: Vec<String>| line(out, inner, key, &parts);
    match p.ripple {
        Some((a, c)) => l(out, "RIPPLE", parts![a, c]),
        None => l(out, "RIPPLE", parts![0]),
    }
    if let Some((a, c, d)) = p.group_override {
        l(out, "GROUPOVERRIDE", parts![a, c, d]);
    }
    if let Some(v) = p.auto_xfade {
        l(out, "AUTOXFADE", parts![v]);
    }
    if let Some(v) = p.env_attach {
        l(out, "ENVATTACH", parts![v]);
    }
    if let Some(v) = p.pooled_env_attach {
        l(out, "POOLEDENVATTACH", parts![v]);
    }
    if let Some((a, c)) = p.mixer_ui_flags {
        l(out, "MIXERUIFLAGS", parts![a, c]);
    }
    if let Some(v) = p.env_fade_sz10 {
        l(out, "ENVFADESZ10", parts![v]);
    }
    if let Some(v) = p.peak_gain {
        l(out, "PEAKGAIN", parts![v]);
    }
    if let Some(v) = p.feedback {
        l(out, "FEEDBACK", parts![v]);
    }
    if let Some(v) = p.pan_law {
        l(out, "PANLAW", parts![v]);
    }
    if let Some((a, c, d)) = p.proj_offs {
        l(out, "PROJOFFS", parts![a, c, d]);
    }
    if let Some((a, c)) = p.max_proj_len {
        l(out, "MAXPROJLEN", parts![a, c]);
    }
    if let Some((a, c, d, e, f, g, h, i)) = p.grid {
        l(out, "GRID", parts![a, c, d, e, f, g, h, i]);
    }
    if let Some((a, c, d, e, f, g, h)) = p.time_mode {
        l(out, "TIMEMODE", parts![a, c, d, e, f, g, h]);
    }
    if let Some((a, c, d)) = p.video_config {
        l(out, "VIDEO_CONFIG", parts![a, c, d]);
    }
    if let Some(v) = p.pan_mode {
        l(out, "PANMODE", parts![v]);
    }
    if let Some(v) = p.pan_law_flags {
        l(out, "PANLAWFLAGS", parts![v]);
    }
    if let Some(v) = p.cursor {
        l(out, "CURSOR", parts![v]);
    }
    if let Some((a, c, d)) = p.zoom {
        l(out, "ZOOM", parts![a, c, d]);
    }
    if let Some((a, c)) = p.v_zoom_ex {
        l(out, "VZOOMEX", parts![a, c]);
    }
    if let Some(v) = p.use_rec_cfg {
        l(out, "USE_REC_CFG", parts![v]);
    }
    if let Some(v) = p.rec_mode {
        l(out, "RECMODE", parts![v]);
    }
    if let Some((a, c, d, e, f, g, h, i, j, k, m)) = p.smpte_sync {
        l(out, "SMPTESYNC", parts![a, c, d, e, f, g, h, i, j, k, m]);
    }
    if let Some(v) = p.r#loop {
        l(out, "LOOP", parts![v]);
    }
    if let Some((a, c)) = p.loop_gran {
        l(out, "LOOPGRAN", parts![a, c]);
    }
    if let Some((a, c)) = &p.record_path {
        l(out, "RECORD_PATH", vec![quoted(a), quoted(c)]);
    }
    if let Some(v) = &p.render_file {
        l(out, "RENDER_FILE", vec![quoted(v)]);
    }
    if let Some(v) = &p.render_pattern {
        l(out, "RENDER_PATTERN", vec![quoted(v)]);
    }
    if let Some((a, c, d)) = p.render_fmt {
        l(out, "RENDER_FMT", parts![a, c, d]);
    }
    if let Some(v) = p.render_1x {
        l(out, "RENDER_1X", parts![v]);
    }
    if let Some((a, c, d, e, f)) = p.render_range {
        l(out, "RENDER_RANGE", parts![a, c, d, e, f]);
    }
    if let Some((a, c, d)) = p.render_resample {
        l(out, "RENDER_RESAMPLE", parts![a, c, d]);
    }
    if let Some(v) = p.render_add_to_proj {
        l(out, "RENDER_ADDTOPROJ", parts![v]);
    }
    if let Some(v) = p.render_stems {
        l(out, "RENDER_STEMS", parts![v]);
    }
    if let Some(v) = p.render_dither {
        l(out, "RENDER_DITHER", parts![v]);
    }
    if let Some((a, c, d, e)) = p.render_trim {
        l(out, "RENDER_TRIM", parts![a, c, d, e]);
    }
    if let Some(v) = p.time_lock_mode {
        l(out, "TIMELOCKMODE", parts![v]);
    }
    if let Some(v) = p.tempo_env_lock_mode {
        l(out, "TEMPOENVLOCKMODE", parts![v]);
    }
    if let Some(v) = p.item_mix {
        l(out, "ITEMMIX", parts![v]);
    }
    if let Some((a, c)) = p.def_pitch_mode {
        l(out, "DEFPITCHMODE", parts![a, c]);
    }
    if let Some(v) = p.take_lane {
        l(out, "TAKELANE", parts![v]);
    }
    if let Some((a, c, d)) = p.sample_rate {
        l(out, "SAMPLERATE", parts![a, c, d]);
    }
    if let Some(v) = p.lock {
        l(out, "LOCK", parts![v]);
    }
    if let Some((a, c, d, e)) = p.tempo {
        l(out, "TEMPO", parts![a, c, d, e]);
    }
    if let Some((a, c, d, e)) = p.play_rate {
        l(out, "PLAYRATE", parts![a, c, d, e]);
    }
    if let Some((a, c)) = p.selection {
        l(out, "SELECTION", parts![a, c]);
    }
    if let Some((a, c)) = p.selection2 {
        l(out, "SELECTION2", parts![a, c]);
    }
    if let Some(v) = p.master_auto_mode {
        l(out, "MASTERAUTOMODE", parts![v]);
    }
    if let Some((a, c)) = p.master_track_height {
        l(out, "MASTERTRACKHEIGHT", parts![a, c]);
    }
    if let Some(v) = p.master_peak_col {
        l(out, "MASTERPEAKCOL", parts![v]);
    }
    if let Some(v) = p.master_mute_solo {
        l(out, "MASTERMUTESOLO", parts![v]);
    }
    if let Some(v) = &p.master_track_view {
        l(
            out,
            "MASTERTRACKVIEW",
            parts![
                v.field1, v.field2, v.field3, v.field4, v.field5, v.field6, v.field7, v.field8, v.field9, v.field10, v.field11, v.field12,
                v.field13, v.field14
            ],
        );
    }
    for &(a, c, d, e, f, g, h, i) in &p.master_hw_out {
        l(out, "MASTERHWOUT", parts![a, c, d, e, f, g, h, i]);
    }
    if let Some((a, c)) = p.master_nch {
        l(out, "MASTER_NCH", parts![a, c]);
    }
    if let Some((a, c, d, e, f)) = p.master_volume {
        l(out, "MASTER_VOLUME", parts![a, c, d, e, f]);
    }
    if let Some(v) = p.master_pan_mode {
        l(out, "MASTER_PANMODE", parts![v]);
    }
    if let Some(v) = p.master_pan_law_flags {
        l(out, "MASTER_PANLAWFLAGS", parts![v]);
    }
    if let Some(v) = p.master_fx {
        l(out, "MASTER_FX", parts![v]);
    }
    if let Some(v) = p.master_sel {
        l(out, "MASTER_SEL", parts![v]);
    }
    if let Some(v) = p.global_auto {
        l(out, "GLOBAL_AUTO", parts![v]);
    }
    if let Some(m) = &p.metronome {
        let inner2 = format!("{}  ", inner);
        // Every REAPER-saved file here writes the header `6 2`; the reader keeps none of it.
        out.push_str(&format!("{}<METRONOME 6 2\n", inner));
        line(out, &inner2, "VOL", &parts_slice![m.volume.0, m.volume.1]);
        line(out, &inner2, "BEATLEN", &parts_slice![m.beat_length]);
        line(out, &inner2, "FREQ", &parts_slice![m.frequency.0, m.frequency.1, m.frequency.2]);
        line(
            out,
            &inner2,
            "SAMPLES",
            &[
                quoted(&m.samples.0),
                quoted(&m.samples.1),
                quoted(&m.samples.2),
                quoted(&m.samples.3),
            ],
        );
        line(out, &inner2, "SPLIGNORE", &parts_slice![m.split_ignore.0, m.split_ignore.1]);
        for d in &m.split_def {
            line(
                out,
                &inner2,
                "SPLDEF",
                &[
                    d.index.to_string(),
                    d.frequency.to_string(),
                    quoted(&d.sample_path),
                    d.flags.to_string(),
                    quoted(&d.name),
                ],
            );
        }
        line(out, &inner2, "PATTERN", &parts_slice![m.pattern.0, m.pattern.1]);
        line(out, &inner2, "PATTERNSTR", &[rpp_token(&m.pattern_string)]);
        line(out, &inner2, "MULT", &parts_slice![m.mult]);
        out.push_str(&format!("{}>\n", inner));
    }
    if let Some(env) = &p.master_play_speed_env {
        write_envelope_block(out, inner, "MASTERPLAYSPEEDENV", Some(env), |_, _| {});
    }
    // What the reader keeps but has no field for, as it read it.
    for (key, tokens) in &p.custom_properties {
        line(out, inner, key, &tokens.iter().map(ToString::to_string).collect::<Vec<_>>());
    }
}

// ---------------------------------------------------------------------------
// ReaperProject
// ---------------------------------------------------------------------------

/// A chain as block `name` (`FXCHAIN_REC`, `MASTERFXLIST`): its window and
/// header lines, then its effects.
fn write_chain_block(out: &mut String, indent: &str, name: &str, chain: &FxChain) {
    out.push_str(&format!("{}<{}\n", indent, name));
    let inner = format!("{}  ", indent);
    if let Some(rect) = &chain.window_rect {
        out.push_str(&format!("{}WNDRECT {} {} {} {}\n", inner, rect[0], rect[1], rect[2], rect[3]));
    }
    out.push_str(&format!("{}SHOW {}\n", inner, chain.show));
    out.push_str(&format!("{}LASTSEL {}\n", inner, chain.last_sel));
    out.push_str(&format!("{}DOCKED {}\n", inner, b(chain.docked)));
    for node in &chain.nodes {
        node.write_rpp(out, &inner);
    }
    out.push_str(&format!("{}>\n", indent));
}

impl RppSerialize for ReaperProject {
    fn write_rpp(&self, out: &mut String, indent: &str) {
        let inner = format!("{}  ", indent);

        out.push_str(&format!(
            "{}<REAPER_PROJECT {} \"{}\" {}\n",
            indent,
            self.version,
            rpp_escape(&self.version_string),
            self.timestamp
        ));

        // Every property the reader keeps, as it read it.
        write_properties(&self.properties, out, &inner);

        // Tempo envelope: its settings (the properties') and its points.
        let points = self.tempo_envelope.as_ref().map_or(&[][..], |env| env.points.as_slice());
        if self.properties.tempo_env.is_some() || !points.is_empty() {
            write_envelope_block(out, &inner, "TEMPOENVEX", self.properties.tempo_env.as_ref(), |out, inner| {
                for pt in points {
                    write_tempo_point(out, inner, pt);
                }
            });
        }

        // The project's own envelopes: the master's (`MASTERVOLENV2`…),
        // which REAPER saves beside the tempo map.
        for envelope in &self.envelopes {
            envelope.write_rpp(out, &inner);
        }

        // The automation item pools (`<POOLEDENV>`), whose items the
        // envelopes' `POOLEDENVINST` lines place.
        for pool in &self.pooled_envelopes {
            out.push_str(&pool.to_string());
        }

        // The master's effects (`<MASTERFXLIST>`; `MASTER_FX`, its switch,
        // is a property).
        for chain in &self.fx_chains {
            write_chain_block(out, &inner, "MASTERFXLIST", chain);
        }

        // Ruler lanes (v7.62+) — parsed on read (see the RULERLANE/RULERHEIGHT
        // arms in `decode_property`) but previously dropped on write, so a
        // lane's display name/color never survived a round trip even though
        // the markers/regions placed on it (via `MarkerRegion::lane`) did.
        for lane in &self.ruler_lanes {
            out.push_str(&format!(
                "{}RULERLANE {} {} \"{}\" {} {} 0\n",
                inner,
                lane.index,
                lane.flags,
                rpp_escape(&lane.name),
                lane.color,
                lane.extra
            ));
        }
        if let Some((total, secondary)) = self.ruler_height {
            out.push_str(&format!("{}RULERHEIGHT {} {}\n", inner, total, secondary));
        }

        // Markers and regions
        for marker in &self.markers_regions.all {
            marker.write_marker_line(out, &inner);
        }

        // Tracks
        for track in &self.tracks {
            track.write_rpp(out, &inner);
        }

        out.push_str(&format!("{}>\n", indent));
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builder::{ReaperProjectBuilder, TrackBuilder};
    use crate::types::track::{MuteSoloSettings, TrackSoloState};

    #[test]
    fn test_track_basic_roundtrip() {
        let mut track = TrackBuilder::new("Guitar").volume(0.8).pan(-0.25).build();
        // Builder doesn't populate mutesolo unless muted/soloed; set it
        // explicitly so the MUTESOLO line is emitted during serialization.
        track.mutesolo = Some(MuteSoloSettings {
            mute: false,
            solo: TrackSoloState::NoSolo,
            solo_defeat: false,
        });

        let rpp = track.to_rpp_string();
        assert!(rpp.starts_with("<TRACK\n"));
        // Simple identifiers like "Guitar" emit bare (no surrounding quotes)
        // to match the official PT Reaper Converter's token style. Names
        // with spaces or special chars are still quoted — see
        // `test_track_name_with_spaces` for that path.
        assert!(rpp.contains("NAME Guitar\n"));
        assert!(rpp.contains("VOLPAN 0.8 -0.25 -1"));
        assert!(rpp.contains("MUTESOLO 0 0 0"));
        assert!(rpp.contains("NCHAN 2"));
        // `FX 1` (FX enabled): REAPER writes it on every track (all 214
        // in the REAPER-saved files here), and the reader reads none as
        // off, so it's always written.
        assert!(rpp.contains("FX 1"));
        assert!(!rpp.contains("FX 0"));
        assert!(rpp.ends_with(">\n"));
    }

    #[test]
    fn test_track_with_folder() {
        let track = TrackBuilder::new("Drums").folder_start().build();

        let rpp = track.to_rpp_string();
        assert!(rpp.contains("ISBUS 1 1"));
    }

    #[test]
    fn test_track_with_fx_chain() {
        use crate::types::fx_chain::{FxChain, FxChainNode, FxPlugin, PluginType};

        // Use builder for the track shell, manual FxChain for plugin-specific fields
        // (fxid, state_data) that the .vst() shorthand doesn't expose.
        let mut track = TrackBuilder::new("Lead").build();
        track.fx_chain = Some(FxChain {
            window_rect: None,
            show: 0,
            last_sel: 0,
            docked: false,
            nodes: vec![FxChainNode::Plugin(FxPlugin {
                name: "VST: ReaEQ (Cockos)".to_string(),
                custom_name: None,
                plugin_type: PluginType::Vst,
                file: "reaeq.dll".to_string(),
                bypassed: false,
                offline: false,
                fxid: Some("{EQ-GUID}".to_string()),
                preset_name: None,
                float_pos: None,
                wak: None,
                wet: None,
                parallel: false,
                state_data: vec!["ZXE=".to_string()],
                raw_block: String::new(),
                param_envelopes: vec![],
                params_on_tcp: vec![],
                js_serialized: Vec::new(),
                modulations: Vec::new(),
                header_extra: None,
            })],
            raw_content: String::new(),
        });

        let rpp = track.to_rpp_string();
        assert!(rpp.contains("<FXCHAIN"));
        assert!(rpp.contains("ReaEQ"));
        assert!(rpp.contains("FXID {EQ-GUID}"));
    }

    #[test]
    fn test_item_with_wave_source() {
        let track = TrackBuilder::new("_")
            .item(1.0, 4.0, |i| i.name("Kick Pattern").source_wave("audio/kick.wav"))
            .build();
        let item = &track.items[0];

        let rpp = item.to_rpp_string();
        assert!(rpp.starts_with("<ITEM\n"));
        assert!(rpp.contains("POSITION 1"));
        assert!(rpp.contains("LENGTH 4"));
        assert!(rpp.contains("NAME \"Kick Pattern\""));
        // No `TAKE SEL` marker is emitted for a single-take item — REAPER
        // reads take #0's properties directly off the ITEM block.
        assert!(rpp.contains("<SOURCE WAVE"));
        assert!(rpp.contains("FILE \"audio/kick.wav\""));
    }

    #[test]
    fn test_track_parse_serialize_consistency() {
        // Build a track, serialize, parse back, verify key fields
        let track = TrackBuilder::new("Bass").guid("{BASS-GUID}").selected().volume(0.7).muted().build();

        let rpp = track.to_rpp_string();
        let parsed = Track::from_rpp_block(&rpp).expect("should parse serialized track");
        assert_eq!(parsed.name, "Bass");
        assert_eq!(parsed.track_id.as_deref(), Some("{BASS-GUID}"));
        assert!(parsed.selected);
        assert!(parsed.mutesolo.as_ref().unwrap().mute);
    }

    #[test]
    fn test_project_serialize() {
        let project = ReaperProjectBuilder::new()
            .timestamp(12345)
            .empty_track("Track 1")
            .empty_track("Track 2")
            .build();

        let rpp = project.to_rpp_string();
        assert!(rpp.starts_with("<REAPER_PROJECT 0.1"));
        assert!(rpp.contains("RIPPLE 0"));
        assert!(rpp.contains("<TRACK"));
        assert!(rpp.contains("NAME \"Track 1\""));
        assert!(rpp.contains("NAME \"Track 2\""));
    }

    #[test]
    fn test_indentation_nesting() {
        // Verify that nested structures get progressively deeper indentation
        let track = TrackBuilder::new("Test").item(0.0, 1.0, |i| i.source_wave("test.wav")).build();

        let rpp = track.to_rpp_string();
        // Track at indent 0, item at indent 1, source at indent 2.
        // No `TAKE SEL\n` line is emitted for take #0 — REAPER reads
        // the first take's properties directly off the ITEM block.
        assert!(rpp.contains("<TRACK\n"));
        assert!(rpp.contains("  <ITEM\n"));
        assert!(rpp.contains("    <SOURCE WAVE\n"));
        assert!(rpp.contains("      FILE \"test.wav\"\n"));
    }
}

#[cfg(test)]
mod group_flags_tests {
    use super::RppSerialize;
    use crate::builder::TrackBuilder;
    use crate::io::parse_project_text;

    /// `GROUP_FLAGS` / `GROUP_FLAGS_HIGH` are written back exactly as
    /// parsed, so a project that goes through the writer keeps its
    /// groups. Values are the REAPER-saved fixture's (a lead of
    /// everything in group 1; VCA follow of group 3 in the high line).
    #[test]
    fn group_flags_round_trip_through_the_writer() {
        let mut track = TrackBuilder::new("Lead").build();
        track.group_flags = Some(vec![1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 0, 0, 0, 0, 1]);
        track.group_flags_high = Some(vec![0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 4]);
        let rpp = track.to_rpp_string();
        assert!(rpp.contains("\n  GROUP_FLAGS 1 0 1 0 1 0 1 0 1 0 1 0 1 0 0 0 0 0 1\n"), "{rpp}");
        assert!(
            rpp.contains("\n  GROUP_FLAGS_HIGH 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 4\n"),
            "{rpp}"
        );

        let project = format!("<REAPER_PROJECT 0.1 \"7.75/linux-x86_64\" 1700000000\n{rpp}>\n");
        let parsed = parse_project_text(&project).unwrap();
        let back = &parsed.tracks[0];
        assert_eq!(back.group_flags, track.group_flags);
        assert_eq!(back.group_flags_high, track.group_flags_high);
    }

    /// A track in no group writes no line — `None` and an empty Vec
    /// alike — so an ungrouped project stays byte-identical.
    #[test]
    fn ungrouped_track_writes_no_group_line() {
        let mut track = TrackBuilder::new("Plain").build();
        assert!(!track.to_rpp_string().contains("GROUP_FLAGS"));
        track.group_flags = Some(Vec::new());
        assert!(!track.to_rpp_string().contains("GROUP_FLAGS"));
    }
}
