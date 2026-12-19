/*
 * com.fasttrackstudio.timeline-notes.draft/1 and .draft/2 (drafts)
 *
 * A draft: FastTrackStudio means to propose it to the CLAP project once it
 * has settled. Until then its ids carry `.draft`, as CLAP's own drafts do.
 *
 * A plug-in that plays notes sees the notes that WILL reach it: every note,
 * controller and note expression the host's timeline holds for this
 * plug-in's note ports, in quarter notes and seconds, with the tempo map,
 * the loop and the playback regions. A sampler can then start a legato
 * transition before its note so the note lands on the grid, and rebuild any
 * time-dependent voice state (a transition, a release tail, a round-robin
 * position) at any start point, with no reported latency.
 *
 * It is to note data what ARA is to audio: the plug-in reads the document
 * on the main thread, keeps its own copy, and its audio thread plays from
 * that copy against the CLAP transport. The full contract is
 * docs/specs/clap-timeline-notes.md in FastTrackStudio's studio repository;
 * this header is its normative summary.
 *
 * Two extensions, one per side:
 *
 *   FTS_EXT_TIMELINE_NOTES          the host's: fts_host_timeline_notes_t
 *   FTS_EXT_TIMELINE_NOTES (plugin) the plug-in's: fts_plugin_timeline_notes_t
 *
 * Both use the same id; CLAP keeps host and plug-in extensions apart.
 *
 * ── Rules ──────────────────────────────────────────────────────────────
 *
 * TIME. Every position is in project quarter notes (QN) from project time
 * zero AND in project seconds from it. QN 0 = second 0 = the CLAP
 * transport's song position 0. A note's seconds are the host's own (the
 * tempo map applied, ramps integrated by the host): the plug-in never has
 * to agree with the host on tempo arithmetic.
 *
 * WHAT COUNTS. The timeline is what the host would deliver to this
 * plug-in's note ports as it plays: item positions, offsets, loops, mutes
 * and the host's own deterministic MIDI processing (transpose, velocity,
 * quantize, articulation maps) applied. If something between the timeline
 * and the plug-in cannot be evaluated ahead (a MIDI-effect plug-in, a live
 * arpeggiator), the host offers no timeline for this instance
 * (revision 0): the plug-in plays the events it is sent.
 *
 * TWO INPUTS. Timeline notes and live notes never mix:
 *  - While the plug-in has claimed playback (set_playback_claimed), the
 *    host no longer sends the timeline's notes, controllers or note
 *    expressions as process() events. Everything that still arrives is
 *    live (a played keyboard, a monitored record-armed track, a
 *    programmatic note).
 *  - Whether claimed or not, a host offering this extension sets
 *    CLAP_EVENT_IS_LIVE on every live event and never on a timeline event.
 *  - A recorded take is timeline content when it is played back.
 *
 * THREADS. revision() is [thread-safe] and lock-free. Everything else is
 * [main-thread]. The plug-in MUST NOT call the host from process(): it
 * reads on the main thread when told the timeline changed, builds what it
 * plays from off the audio thread, and hands it over lock-free.
 *
 * DISCONTINUITIES. A host offering this extension starts a new process()
 * call at every discontinuity of the song position (a locate, a loop wrap,
 * the start of playback): a block never straddles one. The plug-in finds
 * one by comparing the block's song position with where the last block
 * ended (or by CLAP_TRANSPORT_IS_PLAYING turning on), and MUST then rebuild
 * its voice state as a linear play-through from the start of the song
 * would have it at that position: what it outputs from that block on is
 * the same, sample for sample, as a render from the start.
 *
 * LATENCY. A plug-in playing from the timeline reports no latency for it.
 * Its look-ahead comes from reading ahead, not from delaying the track.
 *
 * VERSIONS. The id carries the major version (`.draft/1`, `.draft/2`). A plug-in asks for the
 * newest id it knows first, then older ones. Within a major version a
 * struct may only grow at its end: every stream element has its size in
 * the header, and readers step by that size. fts_host_timeline_notes_t
 * and fts_plugin_timeline_notes_t never change within /1.
 */
#pragma once
#include <clap/clap.h>

static CLAP_CONSTEXPR const char FTS_EXT_TIMELINE_NOTES[] = "com.fasttrackstudio.timeline-notes.draft/1";

/* Version 2: version 1, and each note's typed articulation (`staccato`,
 * `legato`…, what the score names) beside the MIDI that selects it. Same
 * calls; its read writes the version 2 stream (below). A host offering 2
 * offers 1 too; a plug-in asks for 2 first. A version 2 stream is a version
 * 1 stream with a longer header and longer notes: a version 1 reader that
 * steps by the sizes reads it whole but the articulations. */
static CLAP_CONSTEXPR const char FTS_EXT_TIMELINE_NOTES_2[] = "com.fasttrackstudio.timeline-notes.draft/2";

/* "FTN1", little-endian; "FTN2" for a version 2 stream. */
#define FTS_TIMELINE_NOTES_MAGIC 0x314E5446u
#define FTS_TIMELINE_NOTES_MAGIC_2 0x324E5446u

/* fts_timeline_notes_header_t.flags */
enum {
   /* The timeline includes the host's own MIDI processing (the normal
    * case). Without it, the timeline is the raw clip content and the host
    * applies nothing more before the plug-in. */
   FTS_TIMELINE_NOTES_PROCESSED = 1 << 0,
   /* The loop (loop_start/loop_end) is on. */
   FTS_TIMELINE_NOTES_LOOP_ACTIVE = 1 << 1,
};

/* read()'s flags */
enum {
   /* from/to are seconds, not quarter notes. */
   FTS_TIMELINE_NOTES_RANGE_SECONDS = 1 << 0,
};

/* A note. A note belongs to a range when it sounds in it (start < to and
 * end > from), so a note that started before the range is always there:
 * it is what is sounding at the range's start. */
typedef struct fts_timeline_notes_note {
   double start_qn;
   double end_qn;            // > start_qn
   double start_seconds;     // the host's own seconds of start_qn
   double end_seconds;
   int32_t note_id;          // stable across edits that keep the note, else -1
   uint16_t port;            // note port index
   uint8_t channel;          // 0..15
   uint8_t key;              // 0..127
   uint8_t velocity;         // 1..127 (MIDI 1.0)
   uint8_t release_velocity; // 0..127, 64 when the source has none
   uint8_t reserved[6];      // 0
} fts_timeline_notes_note_t; // 48 bytes

/* fts_timeline_notes_ctrl_t.kind */
enum {
   FTS_TIMELINE_NOTES_CC = 0,               // number = controller, value 0..127
   FTS_TIMELINE_NOTES_PITCH_BEND = 1,       // value 0..16383, 8192 centre
   FTS_TIMELINE_NOTES_CHANNEL_PRESSURE = 2, // value 0..127
   FTS_TIMELINE_NOTES_POLY_PRESSURE = 3,    // number = key, value 0..127
   FTS_TIMELINE_NOTES_PROGRAM = 4,          // value = program 0..127
};

/* A channel controller. Keyswitch notes are notes, and CCs that select an
 * articulation (CC58, UACC's CC32) are controllers: the timeline carries
 * the MIDI that selects an articulation, exactly as it would arrive, and
 * the plug-in's own map decides what it means. The latest value of every
 * controller BEFORE a range's start is included in a range read, at its
 * own position, so the state at the start is known. */
typedef struct fts_timeline_notes_ctrl {
   double qn;
   double seconds;
   uint16_t port;
   uint8_t kind;    // FTS_TIMELINE_NOTES_*
   uint8_t channel; // 0..15
   uint8_t number;  // the controller (CC) or the key (poly pressure), else 0
   uint8_t reserved;
   uint16_t value;
} fts_timeline_notes_ctrl_t; // 24 bytes

/* A CLAP note expression (clap/events.h, CLAP_NOTE_EXPRESSION_*) on one
 * note of the stream: note_index is its index in the stream's notes. */
typedef struct fts_timeline_notes_expression {
   double qn;
   double seconds;
   double value;           // as clap_event_note_expression.value
   uint32_t note_index;
   int16_t expression_id;  // CLAP_NOTE_EXPRESSION_*
   uint16_t reserved;
} fts_timeline_notes_expression_t; // 32 bytes

/* fts_timeline_notes_tempo_t.flags: the tempo ramps linearly, in QN, to
 * the next point's bpm; without it the tempo steps there. */
#define FTS_TIMELINE_NOTES_TEMPO_RAMP (1u << 0)

typedef struct fts_timeline_notes_tempo {
   double qn;            // the first point is at QN 0
   double seconds;       // the host's own seconds of qn
   double bpm;           // quarter notes per minute
   uint16_t numerator;   // the time signature from here
   uint16_t denominator;
   uint32_t flags;       // FTS_TIMELINE_NOTES_TEMPO_*
} fts_timeline_notes_tempo_t; // 32 bytes

/* A playback region: where the host will play (a song of a set, a
 * section the user isolated). Informational: the transport still says
 * where each block is. */
typedef struct fts_timeline_notes_region {
   double start_qn;
   double end_qn;
   double start_seconds;
   double end_seconds;
} fts_timeline_notes_region_t; // 32 bytes

/* What read() writes: this header, then note_count notes, ctrl_count
 * controllers, expression_count expressions, tempo_count tempo points
 * and region_count regions, each array sorted by time and each element
 * *_size bytes. Native byte order: the stream never leaves the process. */
typedef struct fts_timeline_notes_header {
   uint32_t magic;        // FTS_TIMELINE_NOTES_MAGIC
   uint32_t header_size;  // sizeof(fts_timeline_notes_header_t)
   uint64_t revision;     // the revision this snapshot is
   double from_qn;        // the range read (as QN, whatever was asked)
   double to_qn;
   double end_qn;         // where the content ends
   double loop_start_qn;  // the loop, when FTS_TIMELINE_NOTES_LOOP_ACTIVE
   double loop_end_qn;
   uint32_t flags;        // FTS_TIMELINE_NOTES_PROCESSED | ..._LOOP_ACTIVE
   uint32_t note_count;
   uint32_t ctrl_count;
   uint32_t expression_count;
   uint32_t tempo_count;  // always the whole map
   uint32_t region_count;
   uint32_t note_size;
   uint32_t ctrl_size;
   uint32_t expression_size;
   uint32_t tempo_size;
   uint32_t region_size;
   uint32_t reserved;     // 0
} fts_timeline_notes_header_t; // 104 bytes

/* Version 2's note: version 1's, then its typed articulation, an index
 * into the stream's articulations, or FTS_TIMELINE_NOTES_NO_ARTICULATION. */
#define FTS_TIMELINE_NOTES_NO_ARTICULATION 0xFFFFu
typedef struct fts_timeline_notes_note2 {
   fts_timeline_notes_note_t note;
   uint16_t articulation;
   uint16_t reserved[3];       // 0
} fts_timeline_notes_note2_t;  // 56 bytes

/* One articulation's name: UTF-8, NUL-terminated (a longer one is cut at a
 * character's edge). Names are what the score says, lower case by
 * convention: staccato, spiccato, legato, marcato, tenuto, pizzicato,
 * tremolo, trill, harmonic, col-legno. A plug-in maps each to what its
 * patch selects it by, and leaves one it doesn't know. */
#define FTS_TIMELINE_NOTES_ARTICULATION_NAME_SIZE 64
typedef struct fts_timeline_notes_articulation {
   char name[FTS_TIMELINE_NOTES_ARTICULATION_NAME_SIZE];
} fts_timeline_notes_articulation_t; // 64 bytes

/* Version 2's header: version 1's, then the articulations' count and
 * element size. Their array follows the regions. note_size is
 * sizeof(fts_timeline_notes_note2_t). */
typedef struct fts_timeline_notes_header2 {
   fts_timeline_notes_header_t header; // magic FTS_TIMELINE_NOTES_MAGIC_2
   uint32_t articulation_count;
   uint32_t articulation_size;
} fts_timeline_notes_header2_t; // 112 bytes

typedef struct fts_host_timeline_notes {
   // The revision of the timeline. 0: there is none for this instance
   // (not on a track yet, or something before it can't be read ahead).
   // It moves on every change of anything read() can return.
   // [thread-safe]
   uint64_t(CLAP_ABI *revision)(const clap_host_t *host);

   // Write the timeline between from and to (QN, or seconds with
   // FTS_TIMELINE_NOTES_RANGE_SECONDS) into out: the header, then the
   // arrays. from = -INFINITY and to = INFINITY read everything. Returns
   // false when there is no timeline (revision 0).
   // [main-thread]
   bool(CLAP_ABI *read)(const clap_host_t *host, double from, double to, uint32_t flags,
                        const clap_ostream_t *out);

   // Claim (true) or give back (false) the timeline's playback (TWO
   // INPUTS above). Returns false if the host can't stop sending the
   // timeline's events; it still marks live ones CLAP_EVENT_IS_LIVE.
   // [main-thread]
   bool(CLAP_ABI *set_playback_claimed)(const clap_host_t *host, bool claimed);
} fts_host_timeline_notes_t;

typedef struct fts_plugin_timeline_notes {
   // The timeline changed between from_qn and to_qn (to_qn may be
   // INFINITY; a tempo change is from its point to INFINITY; a whole new
   // timeline is -INFINITY..INFINITY). revision is the new revision.
   // The host calls it after the change, never from inside process().
   // The plug-in reads what it needs again.
   // [main-thread]
   void(CLAP_ABI *changed)(const clap_plugin_t *plugin, uint64_t revision, double from_qn,
                           double to_qn);
} fts_plugin_timeline_notes_t;
