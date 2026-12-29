//! Playback metering and non-blocking delivery checks.
use super::*;

#[component]
pub(super) fn Offline(slots: Vec<(Option<u64>, String)>) -> Element {
    let mut show = use_signal(|| false);
    let mut counts = std::collections::BTreeMap::new();
    for (slot, name) in &slots {
        let label = slot.map_or_else(|| name.clone(), |id| format!("Master · {id} · {name}"));
        *counts.entry(label).or_insert(0) += 1;
    }
    rsx! {
        div{style:"position:relative",
            button{class:"amber",style:"width:100%;text-align:left",onclick:move |_|show.toggle(),"{slots.len()} offline inserts   ▾"}
            if show(){
                div{class:"offline-detail",for (name,count) in counts{div{"{count} × {name}"}}}
            }
        }
    }
}

pub(super) fn warnings(set: &Setlist, report: &AlbumReport) -> Vec<(EntryId, String, String)> {
    let mut issues = vec![];
    for entry in &set.entries {
        let Piece::Song { plan, title, .. } = &entry.piece else { continue };
        let id = entry.id;
        let mut flags = Vec::new();
        if title.trim().is_empty() {
            flags.push("Missing title".into());
        }
        if plan.album.isrc.trim().is_empty() {
            flags.push("Missing ISRC".into());
        }
        if report.setlist == set.id.0 && report.outdated.contains(&id.0) {
            flags.push("Out of date".into());
        }
        if let Some(m) = report.measured.iter().find(|m| m.entry == Some(id.0) && report.setlist == set.id.0) {
            let tail = m.to - m.last_sound.unwrap_or(m.from);
            if tail >= 5. {
                flags.push(format!("{tail:.1} s silent tail"));
            }
            if let Some(db) = stops_at(&plan.album, m) {
                flags.push(format!("Still playing where it ends ({db:.0} dB)"));
            }
            if !m.unavailable.is_empty() {
                flags.push(if m.unavailable.len() == 1 {
                    format!("Offline · {}", m.unavailable[0].1)
                } else {
                    format!("{} offline inserts", m.unavailable.len())
                });
            }
            let ceiling = f64::from(plan.album.ceiling_tenths_db.unwrap_or(-10)) / 10.;
            let peak = m.loudness.true_peak_dbtp.max(m.loudness.peak_dbfs);
            if peak > ceiling {
                flags.push(format!("{peak:+.1} dBTP above {ceiling:.1} ceiling"));
            }
        } else {
            flags.push("Unprepared".into());
        }
        if !flags.is_empty() {
            issues.push((
                id,
                if title.is_empty() {
                    format!("Entry {}", id.0)
                } else {
                    setlist::song_name(title)
                },
                flags.join("   /   "),
            ));
        }
    }
    issues
}

pub(super) fn meters(report: &AlbumReport) -> Element {
    let db = |v: f64| {
        if v <= -100. {
            "—".into()
        } else if v.abs() < 0.05 {
            "0.0".into()
        } else {
            format!("{v:.1}")
        }
    };
    let [input, output, gr] = report.history.last().copied().unwrap_or([-120., -120., 0.]);
    let [m, s, i] = report.live_lufs.unwrap_or([-200.; 3]);
    let envelope = |channel: usize| {
        report
            .history
            .iter()
            .enumerate()
            .map(|(n, v)| {
                let x = 4 * (80 - report.history.len().min(80) + n) + 2;
                let y = (-v[channel]).clamp(0., 48.);
                let command = if n == 0 { "M" } else { "L" };
                format!("{command}{x} {y} ")
            })
            .collect::<String>()
    };
    let bars = report
        .history
        .iter()
        .enumerate()
        .map(|(n, v)| {
            let x = 4 * (80 - report.history.len().min(80) + n) + 2;
            format!("M{x} 0v{} ", (v[2] * 4.).min(48.))
        })
        .collect::<String>();
    rsx! {
        div {class:"meter-bank",
            div {class:"lufs",
                for (label,v) in [("Momentary",m),("Short-term",s),("Integrated",i)]{
                    div{small{"{label} · LUFS"} "{db(v)}"}
                }
            }
            for (label,v,max,colour) in [("Input",input,60.,"#77b3ff"),("Output",output,60.,"#73d8bf"),("GR",gr,12.,"#f4b769")]{
                {let width=if label=="GR"{v/max}else{1.+v/max};rsx!{
                    div {class:"meter-line",
                        span{"{label}"}
                        div {style:"background:#2d3540;height:9px;flex:1",div{style:"width:{width.clamp(0.,1.)*100.}%;height:100%;background:{colour}"}}
                        span{style:"text-align:right","{db(f64::from(v))} dB"}
                    }
                }}
            }
            div {style:"display:flex;justify-content:space-between", small{"Input / Output / GR · 8 s"} span {style:"color:#f4b769","Max {report.held_gr:.1} dB"}}
            svg{view_box:"0 0 320 48",preserve_aspect_ratio:"none",style:"width:100%;height:46px;background:#101318",
                path{d:"M0 12H320M0 24H320M0 36H320",stroke:"#343b44"}
                path{d:bars,stroke:"#f4b769",stroke_width:"3"}
                path{d:envelope(0),stroke:"#77b3ff",fill:"none",stroke_width:"1.5"}
                path{d:envelope(1),stroke:"#73d8bf",fill:"none",stroke_width:"1.5"}
            }
        }
    }
}

#[test]
fn album_preflight_links_the_right_song_and_ignores_a_previous_set() {
    let set: Setlist = serde_json::from_value(serde_json::json!({"id":"record","name":"Record","entries":[
        {"id":2,"piece":{"kind":"song","song":"intro","title":"Intro"}}
    ]}))
    .unwrap();
    let mut report = AlbumReport {
        setlist: "record".into(),
        outdated: vec![2],
        measured: vec![
            serde_json::from_value(serde_json::json!({
                "entry":2,"title":"Intro","artist":"","isrc":"","chain":[],"from":2.0,"to":47.0,"last_sound":8.0,
                "unavailable":[[4,"Tape"]],
                "loudness":{"integrated_lufs":-15.0,"short_term_max_lufs":-13.0,"range_lu":4.0,"true_peak_dbtp":0.3,"peak_dbfs":-0.2}
            }))
            .unwrap(),
        ],
        ..Default::default()
    };
    let issues = warnings(&set, &report);
    assert_eq!(issues[0].0, EntryId(2));
    for warning in ["ISRC", "Out of date", "39.0 s", "Tape", "+0.3 dBTP"] {
        assert!(issues[0].2.contains(warning));
    }
    assert!(!issues[0].2.contains("Still playing"));
    report.setlist = "another".into();
    let other = warnings(&set, &report);
    assert!(!other[0].2.contains("Out of date"));
    assert!(!other[0].2.contains("Tape"));
}

#[test]
fn album_preflight_says_when_a_song_stops_while_it_is_still_playing() {
    let measured = |waveform: &[u8]| -> render::AlbumMeasurement {
        serde_json::from_value(serde_json::json!({
            "entry":2,"title":"Intro","artist":"","isrc":"","chain":[],"from":0.0,"to":47.0,"last_sound":47.0,"waveform":waveform,
            "loudness":{"integrated_lufs":-15.0,"short_term_max_lufs":-13.0,"range_lu":4.0,"true_peak_dbtp":-1.3,"peak_dbfs":-1.4}
        }))
        .unwrap()
    };
    let cut = setlist::AlbumTrack::default();
    let faded = setlist::AlbumTrack {
        fade_out_ms: 3000,
        ..Default::default()
    };
    let db = stops_at(&cut, &measured(&[255, 200, 64, 3])).expect("cut off, whatever little the last slice holds");
    assert!((db + 24.).abs() < 0.1, "{db}");
    assert_eq!(stops_at(&faded, &measured(&[255, 200, 64, 64])), None, "a fade is an ending");
    assert_eq!(stops_at(&cut, &measured(&[255, 60, 12, 6])), None, "rung out");
    assert_eq!(stops_at(&cut, &measured(&[])), None);
}
