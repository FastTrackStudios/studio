use super::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub(super) type Edits = Vec<(usize, f64)>;

pub(super) fn commit(face: &FaceProps, changes: Edits, state: Option<String>) {
    let changes = changes
        .into_iter()
        .map(|(i, value)| {
            let p = &face.parameters[BASE + i];
            (p.id.clone(), p.clamp(value))
        })
        .collect::<Vec<_>>();
    if let Some(session) = &face.session {
        session.apply.call((changes, state));
    } else {
        for change in changes {
            face.on_change.call(change);
        }
    }
}

pub(super) fn group(face: &FaceProps, index: usize, value: f64, mask: usize, count: usize) -> Edits {
    let (start, stride) = match index {
        MB_GLOBAL_PARAMETERS..SOURCES => (MB_GLOBAL_PARAMETERS, MB_BAND_PARAMETERS),
        COLOR..SLOT_FLAGS => (COLOR, 6),
        _ => return vec![(index, value)],
    };
    let selected = (index - start) / stride;
    if mask & (1 << selected) == 0 {
        return vec![(index, value)];
    }
    let p = &face.parameters[BASE + index];
    let delta = p.normalize(value).get() - p.normalize(plain(face, index)).get();
    (0..count)
        .filter(|b| mask & (1 << b) != 0)
        .map(|b| {
            let i = start + b * stride + (index - start) % stride;
            let v = if b == selected || matches!(p.unit, Unit::Toggle | Unit::Choice(_)) {
                value
            } else {
                p.plain(Normalized::new(p.normalize(plain(face, i)).get() + delta))
            };
            (i, v)
        })
        .collect()
}

pub(super) fn target(i: usize) -> Option<ModTarget> {
    use ModTarget::*;
    Some(match i {
        6 => GlobalInput,
        7 => GlobalOutput,
        8 => GlobalMix,
        10..=14 => CrossoverFreq(i - 10),
        MB_GLOBAL_PARAMETERS..SOURCES => {
            let j = i - MB_GLOBAL_PARAMETERS;
            let param = *BandModParam::ALL.get((j % MB_BAND_PARAMETERS).checked_sub(1)?)?;
            Band {
                band: j / MB_BAND_PARAMETERS,
                param,
            }
        }
        SOURCES..ROUTES => {
            let j = i - SOURCES;
            let n = j / MOD_SOURCE_PARAMETERS;
            match j % MOD_SOURCE_PARAMETERS {
                3 => SourceRate(n),
                5 => SourceAttack(n),
                6 => SourceRelease(n),
                _ => return Option::None,
            }
        }
        ROUTES..MASTER if (i - ROUTES) % 3 == 2 => RouteDepth((i - ROUTES) / 3),
        COLOR..SLOT_FLAGS => Color {
            band: (i - COLOR) / 6,
            control: (i - COLOR) % 6,
        },
        SOURCE_OPTIONS..XY => {
            let j = i - SOURCE_OPTIONS;
            let control = match j % SOURCE_STRIDE {
                n @ 18..=22 => n - 18,
                27 => 5,
                _ => return Option::None,
            };
            SourceControl {
                source: j / SOURCE_STRIDE,
                control,
            }
        }
        XY..STEP_OPTIONS if (i - XY) % 3 < 2 => PadAxis((i - XY) / 3 * 2 + (i - XY) % 3),
        SOURCE_SHAPE..MULTIBAND_PARAMETER_COUNT if (i - SOURCE_SHAPE) % SHAPE_STRIDE < 5 => SourceControl {
            source: (i - SOURCE_SHAPE) / SHAPE_STRIDE,
            control: 6 + (i - SOURCE_SHAPE) % SHAPE_STRIDE,
        },
        n if n == MASTER + 1 => InputPan,
        n if n == MASTER + 2 => OutputPan,
        _ => return Option::None,
    })
}

pub(super) fn learn_cc(source: usize, packet: u32) -> Edits {
    let at = SOURCES + source * MOD_SOURCE_PARAMETERS;
    vec![
        (at, ModSourceKind::Midi as u8 as f64),
        (at + 4, MidiSourceKind::Controller as u8 as f64),
        (SOURCE_OPTIONS + source * SOURCE_STRIDE + 17, (packet & 127) as f64),
    ]
}

pub(super) fn route(face: &FaceProps, source: usize, destination: ModTarget) -> Option<(usize, Edits)> {
    let value = destination.to_index() as f64;
    let at = |i| ROUTES + i * MOD_SLOT_PARAMETERS;
    if let Some(i) = (0..MAX_MOD_SLOTS).find(|&i| plain(face, at(i)) == source as f64 && plain(face, at(i) + 1) == value) {
        return Some((i, vec![(SLOT_FLAGS + i * 2, 0.)]));
    }
    let i = (0..MAX_MOD_SLOTS).find(|&i| plain(face, at(i) + 1) == 0.)?;
    let r = at(i);
    Some((
        i,
        vec![
            (r, source as f64),
            (r + 1, value),
            (r + 2, 0.25),
            (SLOT_FLAGS + 2 * i, 0.),
            (SLOT_FLAGS + 2 * i + 1, 0.),
        ],
    ))
}

// Snapshots use stable contract ids. Missing values restore their defaults.
type Snapshot = BTreeMap<String, f64>;
#[derive(Clone, Default, Serialize, Deserialize)]
struct Bank {
    b: bool,
    other: Option<Snapshot>,
    saved: BTreeMap<String, Snapshot>,
}

fn snapshot(face: &FaceProps) -> Snapshot {
    face.parameters[BASE..]
        .iter()
        .enumerate()
        .filter_map(|(i, p)| {
            let ParameterId::Name(k) = &p.id else { return None };
            let value = plain(face, i);
            (value != p.default).then(|| (k.clone(), value))
        })
        .collect()
}

fn recall(face: &FaceProps, set: &Snapshot) -> Edits {
    face.parameters[BASE..]
        .iter()
        .enumerate()
        .filter_map(|(i, p)| {
            let ParameterId::Name(k) = &p.id else { return None };
            let value = set.get(k).copied().unwrap_or(p.default);
            (plain(face, i) != value).then_some((i, value))
        })
        .collect()
}

const FACTORY: [(&str, f64, &[(usize, f64, f64)]); 8] = [
    ("Lead vocal · velvet", 0.72, &[(12, 0.12, 180.), (1, 0.34, 6200.), (2, 0.16, 0.)]),
    ("Backing vocals · silk", 0.64, &[(2, 0.22, 380.), (6, 0.38, 5000.), (0, 0.12, 0.)]),
    ("Bass · small speakers", 0.85, &[(12, 0.08, 105.), (10, 0.52, 1700.), (6, 0.21, 0.)]),
    ("Drum bus · punch", 0.58, &[(13, 0.31, 155.), (9, 0.43, 5500.), (5, 0.27, 0.)]),
    ("Keys · tape bloom", 0.78, &[(5, 0.23, 240.), (6, 0.39, 3600.), (7, 0.25, 0.)]),
    ("Parallel crunch", 0.32, &[(11, 0.62, 0.)]),
    ("Mix bus · polish", 0.55, &[(12, 0.10, 135.), (0, 0.14, 5200.), (5, 0.11, 0.)]),
    ("Lo-fi bridge", 0.65, &[(6, 0.33, 320.), (24, 0.58, 4800.), (25, 0.44, 0.)]),
];

/// A preset of the list of them.
#[derive(Debug, PartialEq)]
enum Offered {
    Factory(usize),
    Saved(usize),
}

/// The list of presets: the factory's, then this project's own.
fn offered(saved: &[String]) -> Vec<components::MenuRow> {
    let under = |heading: &str, names: &mut dyn Iterator<Item = &str>| {
        let rows = names.map(|name| components::MenuRow::item(name, false));
        std::iter::once(components::MenuRow::Heading(heading.into()))
            .chain(rows)
            .collect::<Vec<_>>()
    };
    let mut rows = under("Factory", &mut FACTORY.iter().map(|(name, _, _)| *name));
    if !saved.is_empty() {
        rows.extend(under("This project", &mut saved.iter().map(String::as_str)));
    }
    rows
}

/// The preset of that list's `row`, its headings counted.
fn offered_at(row: usize) -> Offered {
    row.checked_sub(FACTORY.len() + 2)
        .map_or_else(|| Offered::Factory(row.saturating_sub(1).min(FACTORY.len() - 1)), Offered::Saved)
}

fn factory(face: &FaceProps, index: usize) -> Snapshot {
    let (_, mix, bands) = FACTORY[index];
    let mut values = vec![(0, 1.), (1, (bands.len() - 1) as f64), (8, mix)];
    for (i, &(style, drive, hz)) in bands.iter().enumerate() {
        let b = MB_GLOBAL_PARAMETERS + i * MB_BAND_PARAMETERS;
        values.extend([(b, style as f64), (b + 1, drive), (b + 8, 1.)]);
        if hz > 0. {
            values.push((10 + i, hz));
        }
    }
    values
        .into_iter()
        .filter_map(|(i, v)| match &face.parameters[BASE + i].id {
            ParameterId::Name(k) => Some((k.clone(), v)),
            _ => None,
        })
        .collect()
}

#[component]
pub(super) fn Presets(face: FaceProps) -> Element {
    let mut name = use_signal(String::new);
    let bank: Bank = face
        .session
        .as_ref()
        .and_then(|s| s.state.as_deref())
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or_default();
    let active = bank.b;
    let saved: Vec<_> = bank.saved.keys().cloned().collect();
    let mut swap = bank.clone();
    let mut copy = bank.clone();
    let mut save = bank.clone();
    let mut remove = bank.clone();
    let face = std::rc::Rc::new(face);
    let a = face.clone();
    let b = face.clone();
    let c = face.clone();
    let d = face.clone();
    let linked = face.session.is_some();
    let imported = face.clone();
    let choices = face.clone();
    let apply = use_callback(move |(title, values): (String, Edits)| {
        let mut set = Snapshot::new();
        for (i, value) in values {
            if let ParameterId::Name(k) = &imported.parameters[BASE + i].id {
                set.insert(k.clone(), value);
            }
        }
        name.set(title);
        commit(&imported, recall(&imported, &set), None);
    });
    rsx! {
        div {class:"sat-presets",
            components::Dropdown{class:"sat-choice",aria_label:"Load preset",shown:"Load preset…",rows:offered(&saved),onpick:move|row|match offered_at(row){
                Offered::Factory(i)=>commit(&face,recall(&face,&factory(&face,i)),None),
                Offered::Saved(n)=>if let Some(k)=saved.get(n) && let Some(set)=bank.saved.get(k){
                    name.set(k.clone());commit(&face,recall(&face,set),None);
                }
            }}
            import::Import{face:choices,apply}
            input{r#type:"text",placeholder:"Preset name",value:name(),oninput:move|e|name.set(e.value())}
            button{disabled:!linked||name().trim().is_empty(),onclick:move |_|{
                save.saved.insert(name().trim().to_owned(),snapshot(&a));commit(&a,vec![],serde_json::to_string(&save).ok());
            },"Save"}
            button{disabled:!linked||!remove.saved.contains_key(name().trim()),onclick:move |_|{
                remove.saved.remove(name().trim());commit(&d,vec![],serde_json::to_string(&remove).ok());name.set(String::new());
            },"Delete"}
            button{class:"lit",disabled:!linked,title:"Switch comparison",onclick:move |_|{
                let next=swap.other.replace(snapshot(&b));
                swap.b= !swap.b;
                commit(&b,next.as_ref().map_or_else(Vec::new,|set|recall(&b,set)),serde_json::to_string(&swap).ok());
            },if active{"B → A"}else{"A → B"}}
            button{disabled:!linked,onclick:move |_|{
                copy.other=Some(snapshot(&c));commit(&c,vec![],serde_json::to_string(&copy).ok());
            },if active{"Copy B to A"}else{"Copy A to B"}}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn check() -> Element {
        let params = saturation::parameters();
        let mut face = FaceProps {
            session: None,
            processor: String::new(),
            values: params.iter().map(|p| p.default).collect(),
            parameters: params,
            form: face_form::FormFactor::Panel,
            name: String::new(),
            bypassed: false,
            on_change: EventHandler::new(|_| {}),
            on_bypass: None,
        };
        let drive = MB_GLOBAL_PARAMETERS + 1;
        face.values[BASE + drive] = 0.3;
        face.values[BASE + drive + 2 * MB_BAND_PARAMETERS] = 0.94;
        let edits = group(&face, drive, 0.5, 0b101, 3);
        assert_eq!(edits, vec![(drive, 0.5), (drive + 2 * MB_BAND_PARAMETERS, 1.)]);
        let destination = target(drive).unwrap();
        let (i, changes) = route(&face, 4, destination).unwrap();
        assert_eq!(i, 0);
        for (index, v) in changes {
            face.values[BASE + index] = v;
        }
        assert_eq!(route(&face, 4, destination).unwrap().0, 0);
        assert_eq!(route(&face, 5, destination).unwrap().0, 1);
        assert_eq!(target(COLOR + 5), Some(ModTarget::Color { band: 0, control: 5 }));
        assert_eq!(target(4), None);
        let from = MAX_MOD_SOURCES + PADS * 2 - 1;
        let (_, axis) = route(&face, from, destination).unwrap();
        assert_eq!(axis[0].1, from as f64);
        for (i, value) in learn_cc(7, (100 << 8) | 74) {
            face.values[BASE + i] = face.parameters[BASE + i].clamp(value);
        }
        assert_eq!(plain(&face, SOURCES + 7 * MOD_SOURCE_PARAMETERS), ModSourceKind::Midi as u8 as f64);
        assert_eq!(plain(&face, SOURCES + 7 * MOD_SOURCE_PARAMETERS + 4), 5.);
        assert_eq!(plain(&face, SOURCE_OPTIONS + 7 * SOURCE_STRIDE + 17), 74.);
        let original = snapshot(&face);
        let bank = Bank {
            b: true,
            other: Some(original.clone()),
            saved: BTreeMap::from([("bus".into(), original.clone())]),
        };
        let restored: Bank = serde_json::from_str(&serde_json::to_string(&bank).unwrap()).unwrap();
        assert!(restored.b);
        assert_eq!(restored.other.as_ref(), restored.saved.get("bus"));
        for i in 0..FACTORY.len() {
            let set = factory(&face, i);
            for (idx, value) in recall(&face, &set) {
                face.values[BASE + idx] = value;
            }
            assert_eq!(plain(&face, 0), 1.);
            assert_eq!(plain(&face, ROUTES + 1), 0.);
        }
        for (idx, value) in recall(&face, &restored.saved["bus"]) {
            face.values[BASE + idx] = value;
        }
        assert_eq!(snapshot(&face), original);
        rsx! {span{"ok"}}
    }
    #[test]
    fn each_row_of_the_presets_is_the_one_it_says() {
        let rows = offered(&["Mine".into(), "Yours".into()]);
        let row = |name: &str| rows.iter().position(|row| *row == components::MenuRow::item(name, false)).unwrap();
        assert_eq!(offered_at(row(FACTORY[0].0)), Offered::Factory(0));
        assert_eq!(offered_at(row(FACTORY[7].0)), Offered::Factory(7));
        assert_eq!(offered_at(row("Mine")), Offered::Saved(0));
        assert_eq!(offered_at(row("Yours")), Offered::Saved(1));
        assert_eq!(offered(&[]).len(), FACTORY.len() + 1, "no heading over nothing");
    }

    #[test]
    fn grouped_gesture_routes_and_saved_snapshots_round_trip() {
        let mut dom = VirtualDom::new(check);
        dom.rebuild_in_place();
        assert!(dioxus_ssr::render(&dom).contains("ok"));
    }
}
