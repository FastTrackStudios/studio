#[test]
#[ignore = "probe"]
fn probe() {
    let text = std::fs::read_to_string(std::env::var("KF").unwrap()).unwrap();
    let (c, _) = keyflow_lang::text::chart::parse_document(&text).unwrap();
    println!("tempo {:?} changes {:?}", c.tempo.as_ref().map(|t| t.bpm), c.tempo_changes.iter().map(|t| (t.section_index, t.to_tempo.bpm, t.position.total_duration.clone())).collect::<Vec<_>>());
    for s in &c.sections { for m in s.measures() { println!("{:?} rc{} {:?}/{:?} {:?}", s.section.section_type, m.repeat_count, m.start_repeat, m.end_repeat, m.chords.iter().map(|c| c.full_symbol.clone()).collect::<Vec<_>>()); } }
}
