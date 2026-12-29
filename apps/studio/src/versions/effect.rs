//! The two settings of one insert, heard in context at equal loudness.
//! The temporary snapshot and the change both belong to the offline copy.
use super::{Edit, Pair, Preview, Screen, SnapshotId, matched, starts};
use dioxus::prelude::*;
use project::Project as _;
use signal_view_model::{SignalEdit, edit};
use std::sync::Arc;

fn prepare(
    engine: &studio_engine::Engine,
    id: u64,
    saved: &signal::Block,
    on_b: bool,
    from: f64,
    until: Option<f64>,
) -> Result<Pair, String> {
    let song = engine.project.state();
    let (owner, layer, now) = song.effects.block(id).ok_or("Effect removed")?;
    if now.kind != saved.kind || now.id != saved.id {
        return Err("Effect replaced".into());
    }
    let Some(SignalEdit::Together(changes)) = edit::restore(owner, layer, now, saved) else {
        return Err("A and B are identical".into());
    };
    let copy = studio_engine::start_with_effects(
        studio_engine::Config {
            output: studio_engine::Output::Offline,
            rate: engine.config.rate,
            capacity: engine.config.capacity,
            bpm: engine.config.bpm,
            ..Default::default()
        },
        engine.built_ins(),
    )
    .map_err(|e| e.to_string())?;
    let media = engine
        .session_folder()
        .or_else(|| engine.imported_from().and_then(|p| p.parent().map(ToOwned::to_owned)))
        .unwrap_or_default();
    copy.play_project(&song, &media).map_err(|e| e.to_string())?;
    let snapshot = SnapshotId((1..).find(|&n| song.snapshots.get(SnapshotId(n)).is_none()).unwrap());
    let name = format!("Effect comparison {}", snapshot.0);
    let mut actions = vec![
        Edit::TakeSnapshot {
            id: snapshot,
            name: name.clone(),
            scope: None,
            only: Some([mix_snapshot::Category::FxParams, mix_snapshot::Category::FxState].into()),
            parent: None,
        }
        .into(),
    ];
    actions.extend(changes.into_iter().map(project::ProjectAction::from));
    copy.project.execute_all(actions).map_err(|e| e.to_string())?;
    let mut audio = copy.snapshot_pair(snapshot, from, until)?;
    // The changed copy plays first. Its setting is the one not heard live.
    if !on_b {
        audio.swap(0, 1)
    }
    matched(name, audio, engine.audition.rate)
}

#[component]
pub(crate) fn EffectMatch(id: u64, saved: signal::Block, on_b: bool) -> Element {
    let screen: Screen = use_context();
    let mut preview = use_signal(Preview::default);
    let mut playing = use_signal(|| false);
    let engine = screen.platform.hub.as_ref().map(|h| h.borrow().engine().clone());
    let player = engine.clone();
    let stop = move || {
        if playing.peek().to_owned()
            && let Some(e) = &player
        {
            e.audition.stop();
        }
    };
    use_drop(stop.clone());
    let project = screen.project;
    let now = use_memo(move || project.read().effects.block(id).map(|(_, _, block)| block.clone()));
    let reset = stop.clone();
    use_effect(move || {
        let _ = now.read();
        reset();
        playing.set(false);
        preview.set(Preview::Idle);
    });
    let Some(engine) = engine else { return rsx! {} };
    let player = engine.clone();
    let play = use_callback(move |side: usize| {
        let Preview::Ready(pair, _) = preview.peek().clone() else { return };
        match player.audition.play(player.audition.stop(), pair.samples[side].clone()) {
            Ok(()) => playing.set(true),
            Err(why) => preview.set(Preview::Failed(why)),
        }
    });
    let measure = move |_| {
        let e = engine.clone();
        let saved = saved.clone();
        let (from, until, measuring) = starts(&screen.transport.peek(), screen.timeline.peek().presence.edit_cursor);
        let token = Arc::new(());
        preview.set(Preview::Working(token.clone(), measuring));
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(prepare(&e, id, &saved, on_b, from, until));
        });
        spawn(async move {
            while matches!(&*preview.peek(),Preview::Working(now, _) if Arc::ptr_eq(now,&token)) {
                match rx.try_recv() {
                    Ok(Ok(pair)) => {
                        preview.set(Preview::Ready(Arc::new(pair), None));
                        break;
                    }
                    Ok(Err(why)) => {
                        preview.set(Preview::Failed(why));
                        break;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => futures_timer::Delay::new(std::time::Duration::from_millis(50)).await,
                    Err(_) => {
                        preview.set(Preview::Failed("Preview stopped".into()));
                        break;
                    }
                }
            }
        });
    };
    let style = "height:28px;border:0;border-radius:5px;padding:0 8px;background:#27272a;color:#eee;font-size:12px;";
    let close = move |_| {
        stop();
        playing.set(false);
        preview.set(Preview::Idle)
    };
    rsx! {
        match &*preview.read(){
            Preview::Idle=>rsx!{button{"data-match-effect":"",style,title:"Match A and B in the mix: in the loop when one is on, else from the edit cursor",onclick:measure,"Match"}},
            Preview::Working(..)=>rsx!{button{style,onclick:close,"Cancel…"}},
            Preview::Failed(why)=>rsx!{button{style:"{style} color:#ffbc71;max-width:155px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;",title:"{why}",onclick:close,"{why} ×"}},
            Preview::Ready(pair, _)=>rsx!{
                for (i,side) in ["A","B"].into_iter().enumerate(){
                    button{"data-match-play":"{side}",style,title:format!("Before matching {:.1} LUFS",pair.levels[i]),onclick:move |_|play.call(i),"▶ {side}"}
                }
                button{style,title:"End matched comparison",onclick:close,"×"}
            }
        }
    }
}

#[cfg(test)]
#[test]
#[ignore = "Needs a private copy of a mix and an EQ slot"]
fn effect_preview_of_a_song() {
    let engine = crate::start_engine(studio_engine::Config {
        output: studio_engine::Output::Offline,
        ..Default::default()
    })
    .unwrap();
    let path = std::path::PathBuf::from(std::env::var_os("EFFECT_SONG").unwrap());
    engine.open_song_file(&path).unwrap();
    let before = engine.project.state();
    let id = std::env::var("EFFECT_SLOT").unwrap().parse().unwrap();
    let mut other = before.effects.block(id).unwrap().2.clone();
    other.params.insert("output_gain".into(), -10.);
    let pair = prepare(&engine, id, &other, false, 48., None).unwrap();
    assert_eq!(engine.project.state(), before);
    let levels = pair
        .samples
        .each_ref()
        .map(|v| super::loudness(v.as_flattened(), engine.audition.rate).unwrap());
    println!("Raw {:?}, matched {levels:?} LUFS", pair.levels);
    assert!((pair.levels[0] - pair.levels[1]).abs() > 0.01);
    assert!((levels[0] - levels[1]).abs() < 0.1);
}
