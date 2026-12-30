//! Check a strip against the three-second target before committing its fader.
use super::*;

#[component]
pub(super) fn Preview() -> Element {
    let screen: Screen = use_context();
    let mut preview = screen.level_preview;
    let Some(staged) = preview() else { return rsx! {} };
    let Some(moved) = staged.moves.first().copied() else {
        return rsx! {};
    };
    let project = screen.project.read();
    let Some(track) = project.tracks.get(moved.track) else {
        return rsx! {};
    };
    let locked = project.mixer.strip(moved.track).volume_locked;
    let difference = moved.short_term_max_lufs - staged.target.lufs;
    let message = if locked {
        if difference.abs() <= 0.1 {
            "Locked · on target".into()
        } else {
            format!("Locked · {difference:+.1} LU from target")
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
