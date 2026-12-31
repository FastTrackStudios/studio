//! Check a strip against the three-second target before committing its fader.
use super::*;

#[component]
pub(super) fn Preview() -> Element {
    let screen: Screen = use_context();
    let mut preview = screen.level_preview;
    let Some(staged) = preview() else { return rsx! {} };
    if staged.control == gain_staging::Where::Fader {
        let project = screen.project.read();
        let target = staged.target.lufs;
        let rows=staged.moves.iter().filter_map(|m|{
            let track=project.tracks.get(m.track)?;
            let strip=project.mixer.strip(m.track);
            let locked=strip.volume_locked;
            let (own,drift,holds)=mixer_view_model::staging::against(&strip,target,m.short_term_max_lufs);
            let silent=m.held==Some(gain_staging::Held::Silent);
            let warning=locked && (silent || !holds);
            let status=match (locked,silent,warning) {
                (true,true,_)=>format!("Locked at {own:.1} · silent"),
                (true,false,true)=>format!("Locked at {own:.1} · {drift:+.1} LU"),
                (true,false,false)=>format!("Locked at {own:.1} · on target"),
                (false,true,_)=>"Silent".into(),
                (false,false,_)=>format!("{drift:+.1} LU"),
            };
            let reading=|n:f64|if silent {"—".to_owned()}else{format!("{n:.1}")};
            let color=if warning {"#ffbc66"} else {"#bac5d6"};
            let changed=if warning {"yes"}else{"no"};
            let name=track.name.clone();
            let short=reading(m.short_term_max_lufs);
            let integrated=reading(m.integrated_lufs);
            let peak=reading(m.true_peak_dbtp);
            let id=m.track;
            let apply=screen.clone();
            Some(rsx!{
                div {"data-level-track":"{id.0}","data-level-drift":"{changed}",style:"display:flex;align-items:center;border-top:1px solid #414550;padding:8px 0",
                    div {style:"flex:1;min-width:0;overflow:hidden",
                        strong { "{name}" }
                        div {style:"color:{color};margin-top:4px","{status}"}
                    }
                    for value in [short,integrated,peak] {
                        span {style:"width:46px;text-align:right","{value}"}
                    }
                }
                if !locked && !silent {
                    button {style:"min-height:44px;background:#363c46;color:white;padding:0 12px;border-radius:6px",
                        onclick:move |_|{
                            preview.set(None);
                            apply.stage_gains(gain_staging::MatchLoudness{tracks:[id].into(),span:None,target:Default::default(),control:gain_staging::Where::LockShortTerm,together:false,dry_run:true});
                        },"Preview and lock…"}
                }
            })
        });
        return rsx! {
            div {style:"position:fixed;inset:0;background:#0009;z-index:9999;display:flex;align-items:center;justify-content:center",
                components::OnTop {on_close:move |()|preview.set(None)}
                div {role:"dialog",aria_modal:"true",aria_label:"Track levels",style:"width:520px;max-width:92%;max-height:80%;overflow:auto;padding:16px;background:#1b1e24;color:white;border-radius:10px;font-size:13px;font-variant-numeric:tabular-nums",
                    strong {"Loudest 3 seconds against {target} LUFS"}
                    div {style:"display:flex;margin:14px 0 6px;color:#bac5d6",span{style:"flex:1","Track / difference"}
                        for label in ["3 s","LUFS-I","dBTP"] {span{style:"width:46px;text-align:right","{label}"}}
                    }
                    {rows}
                    div {style:"display:flex;justify-content:flex-end;margin-top:8px",
                        button {"data-level-close":"",style:"height:44px;padding:0 16px;background:#363c46;color:white;border-radius:6px",onclick:move |_|preview.set(None),"Close"}
                    }
                }
            }
        };
    }
    let Some(moved) = staged.moves.first().copied() else {
        return rsx! {};
    };
    let project = screen.project.read();
    let Some(track) = project.tracks.get(moved.track) else {
        return rsx! {};
    };
    let strip = project.mixer.strip(moved.track);
    let locked = strip.volume_locked;
    let (target, drift, holds) = mixer_view_model::staging::against(&strip, staged.target.lufs, moved.short_term_max_lufs);
    let message = if locked {
        if holds {
            format!("Locked at {target:.1} LUFS · on target")
        } else {
            format!("Locked at {target:.1} LUFS · {drift:+.1} LU from it")
        }
    } else if moved.held.is_some() {
        "Target exceeds peak limit or fader range".into()
    } else {
        format!("Fader {:+.1} dB to reach {:.1} LUFS", moved.by_db, staged.target.lufs)
    };
    let readings = [
        ("Loudest 3 seconds", format!("{:.1} LUFS", moved.short_term_max_lufs)),
        ("Integrated", format!("{:.1} LUFS", moved.integrated_lufs)),
        ("True peak", format!("{:.1} dBTP", moved.true_peak_dbtp)),
    ];
    let apply = screen.clone();
    rsx! {
        div {style:"position:fixed;inset:0;background:#0009;z-index:9999;display:flex;align-items:center;justify-content:center",
            components::OnTop {on_close:move |()|preview.set(None)}
            div {role:"dialog",aria_modal:"true",aria_label:"Gain stage",
                style:"width:300px;max-width:85%;padding:18px;background:var(--surface,#181a20);color:var(--text,#eee);border-radius:10px;font-size:14px",
                strong { "Gain stage · {track.name}" }
                div {style:"margin:14px 0;font-variant-numeric:tabular-nums",
                    for (label,reading) in readings {
                        div {style:"display:flex;justify-content:space-between;line-height:28px",span{"{label}"} strong{"{reading}"}}
                    }
                }
                div {"{message}"}
                div {style:"display:flex;justify-content:flex-end;gap:10px;margin-top:18px",
                    button {style:"height:44px;padding:0 14px;background:#363c46;color:white;border-radius:6px",onclick:move |_|preview.set(None),"Close"}
                    if !locked && moved.held.is_none() {
                        button {"data-level-lock":"",style:"height:44px;padding:0 14px;background:#2668d5;color:white;border-radius:6px",
                            onclick:move |_|{
                                let Some(staged)=preview.write().take() else{return};
                                let edits=studio_engine::gain_staged(&staged,&apply.studio().borrow().project());
                                if edits.is_empty(){
                                    apply.refused.clone().set(Some("Fader changed. Measure again.".into()));
                                }else{
                                    apply.run_actions(edits.into_iter().filter_map(named).collect());
                                }
                            },"Set and lock"}
                    }
                }
            }
        }
    }
}
