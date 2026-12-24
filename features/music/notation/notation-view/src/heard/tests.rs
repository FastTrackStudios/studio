use std::rc::Rc;

use chart::ChartViewAction as A;

use super::*;
use crate::modes::Model;
use crate::tools;

/// A page over a chart of one bar a melody, listened to as the view does.
struct Page {
    context: Context,
    ear: Ear,
}

impl Page {
    fn new(bars: &[&str]) -> Page {
        let bars: Vec<String> = bars.iter().map(|bar| format!("<< C ; m{{ {bar} }} >>")).collect();
        let mut page = Page {
            context: Context::default(),
            ear: Ear::default(),
        };
        page.read(&format!("Song\n120bpm 4/4 #C\n\nvs {}\n| {} |\n", bars.len(), bars.join(" | ")));
        assert_eq!(page.ear.hear(&page.context), None, "a chart opened is silent");
        page
    }

    fn read(&mut self, text: &str) {
        self.context.model = Some(Rc::new(Model::read(text).expect("the chart reads")));
    }

    /// `action` done and its edit read back: what is heard of it.
    fn heard(&mut self, action: A) -> Option<Struck> {
        let edit = tools::run(&mut self.context, action);
        if let Some(edit) = &edit {
            self.ear.wrote(edit);
        }
        if let Some(ChartAction::SetChartText { text }) = &edit {
            // The page drawn before the edit is back says nothing yet.
            if self.context.model.as_ref().is_some_and(|model| model.text != *text) {
                assert_eq!(self.ear.hear(&self.context), None, "not before the chart has it");
            }
            self.read(text);
        }
        let heard = self.ear.hear(&self.context);
        assert_eq!(self.ear.hear(&self.context), None, "told once");
        heard
    }

    fn pick(&mut self, bar: usize, quarter: u32) {
        let model = self.context.model.clone().expect("a model");
        let at = Pos {
            bar,
            tick: quarter * TICKS_PER_WHOLE / 4,
        };
        let pick = notes::drawn(&model.score, at, 0, Some(0)).expect("a note there");
        self.context.press_note(&model, pick, crate::keys::Held::default());
        // Drawn again: the page is on it.
        assert_eq!(self.ear.hear(&self.context), None);
    }
}

fn notes_of(pitches: &[u8]) -> Option<Struck> {
    Some(Struck::Notes(pitches.to_vec()))
}

#[test]
fn a_note_moved_by_a_key_or_joined_by_an_interval_is_heard_as_it_became() {
    let mut page = Page::new(&["C:44 D:44 E:44 F:44"]);
    page.pick(0, 0);
    assert_eq!(page.heard(A::StepPitch { up: true }), notes_of(&[61]));
    assert_eq!(page.heard(A::StepOctave { up: true }), notes_of(&[73]));
    page.pick(0, 1);
    assert_eq!(page.heard(A::NoteInputByName), None);
    let Some(Struck::Notes(chord)) = page.heard(A::AddInterval { interval: 3 }) else {
        panic!("the interval is heard");
    };
    assert_eq!(chord, [62, 65], "with the chord it joined");
}

#[test]
fn moving_about_a_length_a_mark_and_a_note_taken_out_are_silent() {
    let mut page = Page::new(&["C:44 D:44 E:44 F:44"]);
    page.pick(0, 0);
    for action in [
        A::StepChart { by: 1 },
        A::HalveDuration,
        A::ToggleChordMark {
            articulation: chart::Articulation::Accent,
        },
        A::ChartDelete,
    ] {
        assert_eq!(page.heard(action), None, "{action:?}");
    }
}

#[test]
fn each_note_entered_is_heard_the_same_one_again_too() {
    let mut page = Page::new(&["C:54 C:54 E:54 F:54"]);
    page.pick(0, 0);
    assert_eq!(page.heard(A::NoteInputByName), None);
    // Over the C that is there: the chart stays as it was.
    assert_eq!(page.heard(A::ChartLetter { letter: 'C' }), notes_of(&[72]));
    assert_eq!(page.heard(A::ChartLetter { letter: 'C' }), notes_of(&[72]));
    assert_eq!(page.heard(A::ChartLetter { letter: 'G' }), notes_of(&[67]));
    assert_eq!(page.heard(A::AddToChord { letter: 'B' }), notes_of(&[67, 71]));
    assert!(page.heard(A::StepPitch { up: true }).is_some());
    assert_eq!(page.heard(A::EnterRest), None, "a rest has no sound");
}

#[test]
fn an_edit_from_elsewhere_or_one_refused_is_silent() {
    let mut page = Page::new(&["C:44 D:44 E:44 F:44"]);
    page.pick(0, 0);
    page.read("Song\n120bpm 4/4 #C\n\nvs 1\n| << C ; m{ G:44 D:44 E:44 F:44 }>> |\n");
    assert_eq!(page.ear.hear(&page.context), None);
}
