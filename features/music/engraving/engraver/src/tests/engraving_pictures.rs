//! One small picture for each thing the engraver once drew wrong beside a
//! printed lead sheet, against `tests/golden/engraving/`. The charts are
//! made up.

#![cfg(feature = "paint")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::golden::{assert_golden, page_of, page_one, phone_page};
use crate::renderer::ChartView;

fn picture(name: &str, part: f64, source: &str) {
    let chart = keyflow_lang::text::chart::parse_chart(source).expect("the chart parses");
    let mut view = ChartView::new().expect("view");
    assert_golden(&format!("engraving/{name}"), &page_one(&mut view, &chart, 1, 1.5, part));
}

/// A tie over a barline is one arc, and one over a line break is two halves.
#[test]
fn ties_and_slurs_cross_barlines() {
    picture(
        "ties-and-slurs",
        0.4,
        "Ties - Test\n#C 96bpm 4/4 treble\n\nVS 5\n\
         << C ; m{ E:42 G:42~ } >>\n<< F ; m{ G:44 (A:44 C:54 B:44 } >>\n<< G ; m{ A:44 G:44) F:42 } >>\n\
         << C ; m{ E:42. D:44~ } >>\n<< G ; m{ D:41 } >>\n",
    );
}

/// A slur inside another keeps its own two ends, and the outer arches over
/// it: in one bar, and with both begun in the bar before.
#[test]
fn a_slur_inside_another_is_two_arcs() {
    picture(
        "slurs-inside-slurs",
        0.3,
        "Slurs - Test\n#C 96bpm 4/4 treble\n\nVS 3\n\
         << C ; m{ (C:54 (D:54 E:54) F:54) } >>\n<< F ; m{ (A:44 C:54 (D:54 C:54 } >>\n<< G ; m{ B:44) A:44 G:42) } >>\n",
    );
}

/// A hairpin is one wedge from its first beat to its last, over barlines.
#[test]
fn a_hairpin_is_one_wedge() {
    picture(
        "hairpin",
        0.3,
        "Hairpin - Test\n#C 96bpm 4/4\n\nVS 4\ndyn p\nhairpin < 2..+2\nC //// F //// G ////\ndyn f\nC ////\n",
    );
}

/// Chord symbols of a line share one height, above its highest note, and
/// each syllable stands under its note.
#[test]
fn symbols_and_words_line_up() {
    picture(
        "symbols-and-words",
        0.3,
        "Words - Test\n#C 96bpm 4/4 treble\n\nVS 3\n\
         << C ; m{ E:48 F:48 G:48 A:48 G:42 } >>\n<< Am ; m{ A:54 G:54 E:52 } >>\n<< F ; m{ F:42 G:42 } >>\n\
         [lyrics lrc]\n@1 Slow- @1:1.5 ly @1:2 now @1:3 the @2 morn- @2:2 ing @2:3 comes @3 a- @3:3 round\n",
    );
}

/// A beamed triplet has its number at the beam and no bracket, in either
/// voice; a triplet of quarters keeps its bracket.
#[test]
fn tuplet_numbers_sit_at_their_beam() {
    picture(
        "tuplets",
        0.3,
        "Tuplets - Test\n#C 96bpm 4/4 treble\n\nVS 3\n\
         << C ; m{ G:48t D:48t E:48t F:44 G:42 } >>\n\
         << F ; m{ A:44 B:44 C:52 } ; m{ F:44 E:48t F:48t G:48t F:42 } >>\n<< G ; m{ G:44t A:44t B:44t G:42 } >>\n",
    );
}

/// Marks centre on their notehead, a bar's first accidental clears the
/// barline, and a marcato is not drawn over an accent.
#[test]
fn marks_and_accidentals_keep_their_place() {
    picture(
        "marks",
        0.3,
        "Marks - Test\n#C 96bpm 4/4 treble\n\nVS 4\n\
         << G ; m{ B:44-> D:54-. F:54-- A:54-^ } >>\n<< F# ; m{ F#:44 A#:44 C#:52 } >>\n<< C ; m{ C:61-fermata } >>\n\
         >C_4 \\marcato C_4 r2\n",
    );
}

/// A chord pushed into the bar before stands clear of that bar's own last
/// symbol, a stacked slash chord included.
#[test]
fn a_pushed_chord_clears_the_bar_before() {
    picture(
        "pushed-chord",
        0.3,
        "Pushes - Test\nbEb 96bpm 4/4\n\nVS 4\nEb // Bb/D //\nCm7 / Gm7 / Ab / Bb7sus /\nEbmaj7/Bb /// Cm6/Eb /\n'F7 ////\n",
    );
}

/// Cue notes are small, stems up, over the player's own rest or slashes.
#[test]
fn cue_notes_are_small() {
    picture(
        "cue-notes",
        0.3,
        "Cues - Test\n#C 96bpm 4/4 treble\n\nVS 4\n\
         @guitar \"Guitar\"\n<< r1 ; m{ cue r4 E:58 F#:58 G:54. D:58 } >>\n<< r1 ; m{ cue E:52 C:54 A:44 } >>\n\
         << G ; m{ B:44 D:54 G:42 } >>\n<< C ; m{ cue G:58 A:58 C:64 G:52 } >>\n",
    );
}

/// A `%` bar is its sign, a line's endings stand at one height, and only a
/// repeat without endings says how often it plays.
#[test]
fn repeats_are_signs() {
    picture(
        "repeats",
        0.35,
        "Repeats - Test\n#C 96bpm 4/4\n\nCH 4\n|: Cmaj7/G // F // | % | Am | F :|x3\n\n\
         BR 4\n|: C | [1] Gsus4/C // G // :| [2] F | Am\n",
    );
}

/// 6/8 is counted, and its tempo printed, in dotted quarters; a tempo
/// change over a bar is drawn as the header's is; a dynamic stands on its
/// beat whatever the bar's rhythm.
#[test]
fn six_eight_reads_in_dotted_quarters() {
    picture(
        "six-eight",
        0.3,
        "Six Eight - Test\n#C 108bpm 6/8 treble\n\nVS 3\n\
         dyn f@4\n<< C ; m{ E:48 F:48 G:48 A:44 G:48 } >>\nF\n->90bpm G\n",
    );
}

/// Hits name each new chord, and once; a chord pushed inside its bar keeps
/// its accent, and one pushed in from the next line has room for it under
/// its symbol and is named again over that line's first beat; a tie reaches over a barline that's written out.
#[test]
fn accents_stand_under_their_chords() {
    picture(
        "accents",
        0.56,
        "Accents - Test\n#D 120bpm 4/4\n\n[Hits] 2\n>F_4 >F_4 r8 >F_8 >C_4 | C_8 >G_4. >F_2\n\n\
         VS 2\nF_2. C_4 ~ | C_8 G_4. F_2\n\nBR 4\nG | Em // >'D // | G | A\n\nPRE 2\n>'G / >'G / >'G / >'G / | C\n",
    );
}

/// Eighths are beamed by the meter's groups: threes in 12/8, 9/8, 6/8 and
/// 3/8, two, two and three in 7/8, three and two in 5/8.
#[test]
fn eighths_beam_by_the_meters_groups() {
    picture(
        "beams-by-meter",
        0.45,
        "Meters - Test\n#C 96bpm 12/8 treble\n\nVS 6\n\
         << C ; m{ E:48 F:48 G:48 A:48 G:48 F:48 E:48 D:48 C:48 D:48 E:48 F:48 } >>\n\
         T9/8 C m{ E:48 F:48 G:48 A:48 G:48 F:48 E:48 D:48 C:48 }\n\
         T7/8 C m{ E:48 F:48 G:48 A:48 G:48 F:48 E:48 }\n\
         T5/8 C m{ E:48 F:48 G:48 A:48 G:48 }\n\
         T3/8 C m{ E:48 F:48 G:48 }\n\
         T6/8 C m{ E:48 F:416 G:416 A:48 G:48 F:44 }\n",
    );
}

/// A made-up chart with what a phone's page has to find room for: a header
/// with a count-in, a direction over a section's first bar, words under
/// stems, and a cue beside a dynamic.
const ON_A_PHONE: &str = "Paper Lantern (Number Chart) - Test Band\nbAb 72bpm 6/8\n\nCount 1\n\nVS 8\n1 . 4/1 1\n6m 5 4 4\n\n\
     CH 8\ndyn f\n^\"Lift\" 4 5 6m 1/3\n4 5 1_4. 1_4. 5'\n[lyrics lrc]\n@1 Over @3 and again\n@5 under @6 now @7 on\n\n\
     VS 8\n1 5/7 6m 4\n2m7 5sus 1 1\n\n\
     BR 4\n@bells \"Bells melody\"\ndyn mp@2\n4_8t 5_8t 6m_8t 4_8 4_4. 2m7 s2. 5sus\n\nCH 4\n4 5 6m 1\n";

fn phone(name: &str, page: u32, size: (f64, f64)) {
    let chart = keyflow_lang::text::chart::parse_chart(ON_A_PHONE).expect("the chart parses");
    assert_golden(&format!("engraving/{name}"), &phone_page(&chart, page, size, 1.8));
}

/// Upright: the header is three rows, a section stands as far from words
/// over it as from plain bars, and a dynamic clears the cue under it.
#[test]
fn a_phone_s_page_is_full_of_music() {
    phone("phone-upright", 0, (460.0, 820.0));
}

/// On its side: the title's block is a third of the page, and the next page
/// holds a chorus and the verse after it.
#[test]
fn a_phone_on_its_side_loses_no_page_to_the_header() {
    phone("phone-sideways", 0, (970.0, 260.0));
    phone("phone-sideways-next", 1, (970.0, 260.0));
}

/// A beam written by hand (`[` to `]`) replaces the meter's own; `[]` is a
/// note by itself, with its flag.
#[test]
fn beams_go_where_they_are_written() {
    picture(
        "beams-by-hand",
        0.3,
        "Beams - Test\n#C 96bpm 4/4\n\nVS 3\n\
         << C ; m{ E:48 F:48 G:48 A:48 G:48 F:48 E:48 D:48 } >>\n\
         << F ; m{ E:48[ F:48 G:48] A:48[ G:48 F:48] E:48[ D:48] } >>\n\
         << G ; m{ G:48[] A:48 G:416[ F:416 E:416 D:416] C:42 } >>\n",
    );
}

/// The plain beats of a bar a push spills into are slashes, however the bar
/// is written, and the pushed chord stands over the eighth it comes in on.
#[test]
fn a_push_spills_into_plain_beats() {
    picture(
        "push-spills",
        0.55,
        "Spills - Test\n#C 96bpm 4/4\n\nVS 12\nA | >'G | C | 'F\nA //// | >'G //// | C //// | 'F ////\nA D | 'G | C_2 E_4 F_4 | 'F\n",
    );
}

/// `rit.` is its word and dashes to where it ends, over barlines and a line's
/// end, where it is named again; `a tempo` stands on its beat.
#[test]
fn a_gradual_tempo_is_its_word_and_dashes() {
    picture(
        "gradual-tempo",
        0.4,
        "Gradual - Test\n#C 96bpm 4/4\n\nVS 12\nC\nrit 1..+1:2 ->70bpm\nF // G //\nAm\na tempo\nF\nC\nG\nF\n\
         accel 3..+2\nAm // G //\nC\nF\n->120bpm C\nG\n",
    );
}

/// A double, a dashed and a final barline close the bars they are written
/// before, and the chart's last bar is closed as ever.
#[test]
fn a_bar_is_closed_with_the_line_written() {
    picture(
        "barlines",
        0.4,
        "Barlines - Test\n#C 96bpm 4/4\n\nVS 8\nC\n\\doubleBar F\n\\dashedBar G\nC\n\\finalBar F\n\\doubleBar R1*2\nC\n",
    );
}

/// Two pages of a chart that swings, set as `setting` says.
fn two_pages(setting: &str) -> chord_chart::Chart {
    let bars = ["C // F /", "G", "Am", "F"].repeat(20).join("\n");
    let text = format!("Long Way Down - Test\n#C 96bpm 4/4\n{setting}\nCount 2\n\nVS 80\n{bars}\n");
    keyflow_lang::text::chart::parse_chart(&text).expect("the chart parses")
}

/// A page after the first says whose it is and which; the chart's own footer
/// stands where the app's does; "Swing" is beside the tempo, clear of the
/// count-in.
#[test]
fn a_second_page_has_the_title_and_its_number() {
    let mut view = ChartView::new().expect("view");
    let chart = two_pages("\\swing = triplet\n\\footer = \"Second set\"\n");
    assert_golden("engraving/swing-header", &page_one(&mut view, &chart, 1, 1.5, 0.25));
    assert_golden("engraving/second-page", &page_of(&mut view, &chart, 2, 1, 1.0, 1.0));
}

/// A chart's staff size, bars a line and paper are its printed page's, and a
/// phone's column is the same without them.
#[test]
fn a_chart_sets_its_printed_page() {
    use crate::api::pipeline::ChartPipeline;
    use crate::engraver::layout::chart::{ChartLayoutConfig, LayoutMode};
    let pipeline = ChartPipeline::shared().expect("the pipeline builds");
    let laid = |setting: &str, mode: &LayoutMode, config: &ChartLayoutConfig| {
        let layout = pipeline.layout_with_config(&two_pages(setting), mode, config);
        let lines: usize = layout.pages.iter().map(|page| page.systems.len()).sum();
        let width = layout.pages.first().map_or(0.0, |page| page.width.round());
        (lines, layout.pages.len(), width)
    };
    let a4 = LayoutMode::paginated_a4();
    let page = |setting: &str| laid(setting, &a4, &ChartLayoutConfig::master_rhythm());
    let usual = page("");
    assert_eq!((usual.0, usual.2), (20, 595.0));
    assert_eq!(page("\\bars_per_line = 2\n").0, 40);
    assert_eq!(page("\\bars_per_line = 8\n\\staff_size = 60\n").0, 10);
    assert!(page("\\staff_size = 200\n").1 > usual.1, "bigger music, more pages");
    assert_eq!(page("\\paper = letter\n").2, 612.0);
    let phone = |setting: &str| {
        let mode = LayoutMode::ContinuousScroll { width: 390.0 };
        let layout = pipeline.layout_with_config(&two_pages(setting), &mode, &ChartLayoutConfig::phone_column(None));
        let beats = layout.beat_positions.iter();
        beats
            .map(|beat| (beat.measure_x0.round(), beat.staff_y.round()))
            .collect::<Vec<_>>()
    };
    let column = phone("");
    assert!(column.len() > 80);
    assert_eq!(phone("\\staff_size = 140\n\\bars_per_line = 2\n\\paper = letter\n"), column);
}

/// How each chord is held, under the title: open strings, a barre, a shape
/// up the neck, and one of the chart's own; more rows on a phone.
#[test]
fn fretboard_diagrams_stand_under_the_title() {
    let text = "Slow River - Test\n#G 96bpm 4/4\n\\fretboards = guitar\n\\frets = \"G 320033\"\n\nVS 8\nG | Bm7 | Cmaj7 | D/F#\nEm7 | F | C#m7b5 | Eb9\n";
    let chart = keyflow_lang::text::chart::parse_chart(text).expect("the chart parses");
    let mut view = ChartView::new().expect("view");
    assert_golden("engraving/fretboards", &page_one(&mut view, &chart, 1, 1.5, 0.4));
    assert_golden("engraving/fretboards-phone", &phone_page(&chart, 0, (390.0, 700.0), 1.8));
}

/// A key and a meter that change where the next line starts are printed at
/// the end of this one too, a short line's as well as a full one's.
#[test]
fn a_change_on_the_next_line_is_warned_of() {
    picture(
        "courtesy-signs",
        0.5,
        "Courtesy - Test\n#D 96bpm 4/4\n\nVS 6\nD\nG\nA\nD\nT3/4 G\nD\n\nCH 4 #Bb\nT4/4 Bb\nEb\nF\nBb\n",
    );
}
