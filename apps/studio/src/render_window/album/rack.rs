//! Give the mixer a one-strip document. Its edits belong to this set entry.
use super::*;
use effect_chains::{BlockId, EffectChains, OwnedChain, Owner};
use mixer_view_model::{Edit as MixerEdit, Refusal};
use project::{ProjectAction, ProjectState};
use signal_view_model::SignalEdit;

#[derive(Clone, PartialEq)]
#[expect(clippy::large_enum_variant, reason = "The rack keeps only one clipboard value per window.")]
pub(super) enum CopyFx {
    All(signal::Chain),
    One(signal::Block),
}

fn paste(chain: &mut signal::Chain, fx: CopyFx) {
    match fx {
        CopyFx::All(all) => *chain = all,
        CopyFx::One(mut source) => {
            let blocks = &mut chain.lanes[0].blocks;
            if let Some(block) = blocks.iter_mut().find(|b| b.kind == source.kind) {
                source.id.clone_from(&block.id);
                *block = source;
            } else {
                let id = blocks
                    .iter()
                    .filter_map(|b| b.id.parse::<u64>().ok())
                    .max()
                    .unwrap_or(0)
                    .saturating_add(1);
                source.id = id.to_string();
                let at = blocks
                    .iter()
                    .position(|b| b.kind.processor().id == "master-limiter")
                    .unwrap_or(blocks.len());
                blocks.insert(at, source);
            }
        }
    }
}

fn offline_slots(effects: &EffectChains, missing: &[(Option<u64>, String)]) -> Vec<u64> {
    missing
        .iter()
        .filter_map(|(id, said)| {
            let slot = (*id)?;
            let (_, _, block) = effects.block(slot)?;
            said.contains(&*block.shown_name()).then_some(slot)
        })
        .collect()
}

/// The numeric controls and the limiter face edit one block. A drive
/// typed after saving an EQ chain also adds the limiter to that chain.
pub(super) fn output(chain: &mut signal::Chain, album: &setlist::AlbumTrack, reset: bool) {
    if chain.lanes.len() != 1 {
        return;
    }
    let limit = |b: &signal::Block| b.kind.processor().id == "master-limiter";
    if (album.drive_tenths_db.is_some() || album.ceiling_tenths_db.is_some()) && !chain.lanes[0].blocks.iter().any(limit) {
        paste(chain, CopyFx::One(signal::Block::signal("1", "master-limiter")));
    }
    if let Some(limiter) = chain.lanes[0].blocks.iter_mut().find(|b| limit(b)) {
        for (key, value) in [("in_gain", album.drive_tenths_db), ("ceiling", album.ceiling_tenths_db)] {
            if let Some(v) = value {
                limiter.params.insert(key.into(), f64::from(v) / 10.);
            } else if reset {
                limiter.params.remove(key);
            }
        }
    }
}

#[component]
pub(super) fn Rack(
    set: Setlist,
    id: EntryId,
    original: String,
    offline: ReadSignal<Vec<(Option<u64>, String)>>,
    clipboard: Signal<Option<CopyFx>>,
    mut opened: Signal<Option<u64>>,
    meters: Element,
    hold: EventHandler<bool>,
    compare: EventHandler<()>,
    commit: EventHandler<Result<Edit, String>>,
) -> Element {
    let screen: Screen = use_context();
    let Some(Piece::Song { part, plan, title, .. }) = set.entry(id).map(|e| &e.piece) else {
        return rsx! {};
    };
    let album = plan.album.clone();
    let b = album.version_b;
    let saved = &album.masters[usize::from(b)];
    let mut chain: signal::Chain =
        serde_json::from_str(if saved.is_empty() { &original } else { saved }).unwrap_or_else(|_| effect_chains::new_chain(Owner::Master));
    output(&mut chain, &album, false);
    let (part, set_id, title) = (*part, set.id.clone(), setlist::song_name(title));
    let save = use_callback(move |(chain, next): (signal::Chain, bool)| {
        let action = |album| SetlistAction::SetEntryMaster {
            setlist: set_id.clone(),
            entry: id,
            part,
            album,
        };
        let mut changed = album.clone();
        changed.masters[usize::from(b)] = serde_json::to_string(&chain).map_err(|e| e.to_string())?;
        if next != b {
            let slot = usize::from(next);
            if changed.masters[slot].is_empty() {
                changed.masters[slot] = changed.masters[usize::from(b)].clone();
            }
            if let Some(trim) = changed.other_trim {
                changed.trim_tenths_db = trim;
                changed.drive_tenths_db = changed.other_drive;
                changed.ceiling_tenths_db = changed.other_ceiling;
            }
            changed.other_trim = Some(album.trim_tenths_db);
            changed.other_drive = album.drive_tenths_db;
            changed.other_ceiling = album.ceiling_tenths_db;
            compare.call(());
        } else {
            let limiter = chain
                .lanes
                .iter()
                .flat_map(|l| &l.blocks)
                .find(|b| b.kind.processor().id == "master-limiter");
            let db = |key: &str| limiter.and_then(|b| b.params.get(key)).map(|v| (10. * v).round() as i16);
            changed.drive_tenths_db = db("in_gain");
            changed.ceiling_tenths_db = db("ceiling");
        }
        changed.version_b = next;
        commit.call(Ok(Edit {
            apply: action(changed),
            undo: action(album.clone()),
        }));
        Ok::<_, String>(())
    });
    let doc = ProjectState {
        effects: EffectChains::from_parts(
            [OwnedChain {
                owner: Owner::Master,
                chain: chain.clone(),
            }],
            |_| true,
        ),
        ..Default::default()
    };
    let mut song = use_signal(|| doc.clone());
    if song.peek().effects != doc.effects {
        song.set(doc.clone());
    }
    let apply = use_callback(move |actions: Vec<ProjectAction>| {
        let edited = song.peek().apply_all(&actions).map_err(|e| e.to_string())?;
        let mut updated = edited
            .effects
            .chain(Owner::Master)
            .cloned()
            .unwrap_or_else(|| effect_chains::new_chain(Owner::Master));
        if let Some(lane) = updated.lanes.first_mut() {
            lane.blocks.sort_by_key(|b| b.kind.processor().id == "master-limiter");
        }
        if let Some(lane) = updated.lanes.first()
            && lane.blocks.iter().filter(|b| b.kind.processor().id == "master-limiter").count() > 1
        {
            return Err("One true peak limiter per master".into());
        }
        save.call((updated, b))?;
        song.set(edited);
        Ok::<_, String>(())
    });
    let execute = use_callback(move |edit| match edit {
        MixerEdit::Project(a) => apply.call(vec![a]).map_err(Refusal::Said),
        MixerEdit::Together(a) => apply.call(a).map_err(Refusal::Said),
        _ => Err(Refusal::Said("Master inserts only".into())),
    });
    let turn = use_callback(move |edit| match edit {
        SignalEdit::Effects(a) => apply.call(vec![ProjectAction::Effects(a)]),
        SignalEdit::Together(actions) => apply.call(actions.into_iter().map(ProjectAction::Effects).collect()),
        _ => Err("Master inserts only".to_owned()),
    });
    let hold = use_callback(move |on: bool| hold.call(on));
    let chains = use_memo(move || song.read().effects.clone());
    let (registry, catalog) = use_hook(crate::screen::signal_parts);
    use_context_provider(|| signal_view::Holding(hold));
    // The limiter's few, large, in the album's low room: its input and its
    // ceiling, without the match a print never has.
    use_context_provider(|| signal_view::OwnControls(&["master-limiter"]));
    use_context_provider(|| signal_view::strip::StripFaces {
        chains: chains.into(),
        registry: registry.clone(),
        catalog: catalog.clone(),
        execute: turn,
    });
    let mut guis = mixer_view::controls::use_embedded_fx_guis();
    use_hook(|| signal_view::strip::register_strip_faces(&mut guis));

    let mut pins = use_signal(Vec::<u64>::new);
    let open = use_callback(move |id: BlockId| opened.set(Some(id.0)));
    let timeline = use_signal(timeline::Timeline::default);
    let replace = use_callback(|_| {});
    let transfer = use_callback(|_| {});
    let freeze = use_callback(|_| {});
    let stage = use_callback(|_| {});
    let played = use_signal(Vec::new);
    // The engine lists the open song's offline effects. This rack can show
    // another song, whose block ids may be the same.
    let unavailable = use_memo(move || offline_slots(&song.read().effects, &offline.read()));
    use_context_provider(|| mixer_view::InsertsHost {
        refused: screen.refused,
        unavailable: unavailable.into(),
        why_not: None,
        song: song.into(),
        timeline: timeline.into(),
        replace,
        freeze,
        compare: None,
        trace: None,
        scope: None,
        show_only: None,
        render_stems: None,
        print_path: None,
        versions: None,
        punch: None,
        previews: None,
        transfer,
        stage,
        presets: screen.presets.into(),
        open,
        let_go: None,
        browse: None,
    });
    let mut windows = pins();
    if let Some(id) = opened()
        && !windows.contains(&id)
    {
        windows.push(id);
    }
    let (switch, copy) = (chain.clone(), chain.clone());
    rsx! {
        div {style:"width:236px;display:grid;gap:6px",
            div {style:"display:flex;gap:6px;align-items:center",
                strong {style:"flex:1","Master"}
                for next in [false,true]{
                    {let chain=switch.clone();rsx!{button {class:if next==b{"primary"}else{""},onclick:move |_|if next!=b{let _=save.call((chain.clone(),next));},if next{"Take B"}else{"Take A"}}}}
                }
            }
            div {class:"fx-host",mixer_view::components::rack::MasterRack{project:doc.clone(),execute}}
            div {style:"display:flex;gap:6px",
                button {onclick:move |_|clipboard.set(Some(CopyFx::All(copy.clone()))),"Copy chain"}
                button {disabled:clipboard.read().is_none(),onclick:move |_|if let Some(fx)=clipboard(){let mut to=chain.clone();paste(&mut to,fx);let _=save.call((to,b));},"Paste"}
            }
        }
        div {class:"fx-host",
            for block in windows{
                if let Some((_,_,effect))=doc.effects.block(block){
                    {let fx=effect.clone();let pinned=pins.read().contains(&block);rsx!{
                        div {key:"{block}",class:if pinned{"pinned"}else{"processor"},
                            div{class:"panel","data-limit":if effect.kind.processor().id=="master-limiter"{"true"}else{"false"},
                            div{style:"height:100%;min-height:174px",
                            signal_view::window::EffectWindow{chains:doc.effects.clone(),block,track:title.clone(),registry:registry.clone(),catalog:catalog.clone(),execute:turn,turn,hold,played,
                                onshow:move|id|opened.set(Some(id)),
                                tools:rsx!{
                                    button {class:"tool",onclick:move |_|clipboard.set(Some(CopyFx::One(fx.clone()))),"Copy FX"}
                                    button {class:"tool",onclick:move |_|if pinned{pins.write().retain(|p|*p!=block);opened.set(Some(block));}else{pins.write().push(block);},if pinned{"Unpin"}else{"Pin"}}
                                    button {class:"tool",onclick:move |_|{pins.write().retain(|p|*p!=block);if opened()==Some(block){opened.set(None);}},"×"}
                                }
                            }
                            }}
                            if !pinned{{meters.clone()}}
                        }
                    }}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn album_offline_slots_belong_to_this_song_and_this_effect() {
        let mut chain = effect_chains::new_chain(Owner::Master);
        chain.lanes[0].blocks.push(signal::Block::signal("1", "eq"));
        let doc = EffectChains::from_parts(
            [OwnedChain {
                owner: Owner::Master,
                chain,
            }],
            |_| true,
        );
        assert_eq!(offline_slots(&doc, &[(Some(1), "eq".into())]), vec![1]);
        assert!(offline_slots(&doc, &[]).is_empty());
        assert!(offline_slots(&doc, &[(Some(1), "comp".into()), (None, "eq".into())]).is_empty());
    }

    #[test]
    fn album_output_controls_create_and_reset_the_visible_limiter() {
        let mut chain = signal::Chain::serial("master", vec![signal::Block::signal("1", "eq")]);
        let plan = setlist::AlbumTrack {
            drive_tenths_db: Some(16),
            ceiling_tenths_db: Some(-10),
            ..Default::default()
        };
        output(&mut chain, &plan, false);
        output(&mut chain, &plan, false);
        assert_eq!(chain.lanes[0].blocks.len(), 2);
        assert_eq!(chain.lanes[0].blocks[1].params["in_gain"], 1.6);
        output(&mut chain, &Default::default(), true);
        assert!(chain.lanes[0].blocks[1].params.is_empty());
    }
    #[test]
    fn album_copy_preserves_the_destination_id_and_final_limiter() {
        let mut chain = signal::Chain::serial(
            "master",
            vec![signal::Block::signal("9", "eq"), signal::Block::signal("10", "master-limiter")],
        );
        let mut other = signal::Block::signal("1", "eq");
        other.params.insert("gain_1".into(), 3.);
        paste(&mut chain, CopyFx::One(other));
        paste(&mut chain, CopyFx::One(signal::Block::signal("9", "comp")));
        let blocks = &chain.lanes[0].blocks;
        assert_eq!(blocks[0].id, "9");
        assert_eq!(blocks[0].params["gain_1"], 3.);
        assert_eq!(blocks[1].id, "11");
        assert_eq!(blocks[2].kind.processor().id, "master-limiter");
        assert_eq!(median(vec![-15., -10., render::SILENCE, -16., -11.]), -13.);
    }
}
