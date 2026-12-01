use super::*;

const CHART: &str = "Song - Band\nTranscribed By Someone\n#Db 90bpm 4/4\n\nCount 2\n\nVS 4\nDb // Bbm7 //\nGb_2 'Ab_2\nr4 >Db_4 C#m7/G# //\nF7(b9)\n";

fn parse(text: &str) -> Chart {
    keyflow_lang::text::chart::parse_document(text).expect("parses").0
}

#[test]
fn a_chart_reads_back_from_its_midi() {
    let chart = parse(CHART);
    let midi = write(&chart, &written_bars(&chart));
    let text = read(&midi).unwrap();
    let back = parse(&text);
    assert_eq!(shape::shape(&chart).differences(&shape::shape(&back)), [], "{text}");
}
