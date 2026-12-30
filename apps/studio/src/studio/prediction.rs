//! Default Q after detection and Apply after a plan are predictable. Keep at most
//! one answer and still run the normal collaboration and comparison checks.
use super::{Action, Apart, Arc, ProjectState};
use editing::{EditGroupId, EditRequest};
use project::Project as _;
use std::sync::{Mutex, PoisonError};
use sync::SharedDocument as _;

#[derive(Default, Clone)]
pub(super) struct Preparation(Arc<Mutex<Option<Ready>>>);

struct Ready {
    request: EditRequest,
    version: sync::Version,
    on: ProjectState,
    result: studio_engine::WorkedOut,
}

fn quantise(group: EditGroupId) -> EditRequest {
    EditRequest::QuantizeEvents {
        group,
        place: Default::default(),
        settings: editing::Patch {
            grid: Some(16),
            ..Default::default()
        },
        lock: None,
        plan: Vec::new(),
    }
}

impl Ready {
    fn applies(&self, asked: &EditRequest, version: &sync::Version, song: &ProjectState) -> bool {
        self.request == *asked && self.version == *version && self.on == *song
    }
}

impl Apart {
    pub(super) fn prepared(&self, song: &ProjectState, action: &Action) -> Option<studio_engine::WorkedOut> {
        let Action::Edit(asked @ (EditRequest::QuantizeEvents { .. } | EditRequest::Plan { apply: true, .. })) = action else {
            return None;
        };
        let ready = self.preparation.0.lock().unwrap_or_else(PoisonError::into_inner).take()?;
        if !ready.applies(asked, &self.shared.version(), song) {
            return None;
        }
        tracing::debug!(target:"studio::edits",phase="prepared quantise","edit");
        Some(ready.result)
    }

    /// A large plan is asked for on the worker. Before returning it, prepare
    /// its exact Apply against this version. A plan is still useful even when
    /// its cuts cannot be made. The next edit will report its own refusal.
    pub(super) fn prepare_plan(&self, on: &ProjectState, action: &Action) {
        let Action::Edit(EditRequest::Plan {
            group,
            place,
            settings,
            apply: false,
        }) = action
        else {
            return;
        };
        let Some(kit) = on.editing.group(*group) else { return };
        if cfg!(target_arch = "wasm32") || kit.events.len().saturating_mul(kit.tracks.len()) < 4096 {
            return;
        }
        let request = EditRequest::Plan {
            group: *group,
            place: place.clone(),
            settings: settings.clone(),
            apply: true,
        };
        let version = self.shared.version();
        let Ok(result) = self
            .engine
            .work_out(on.clone(), &Action::Edit(request.clone()), &self.stop().quietly())
        else {
            return;
        };
        if self.still_open().is_err() || version != self.shared.version() {
            return;
        }
        let Some(after) = self.project.prepare_batch(result.actions.clone()) else {
            return;
        };
        self.layout.prepare(on, &after);
        self.engine.prepare_players(project::StepView {
            before: on.clone().into(),
            after: after.into(),
            undone: false,
            writing: true,
        });
        if self.still_open().is_ok() && self.shared.version() == version {
            *self.preparation.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(Ready {
                request,
                version,
                on: on.clone(),
                result,
            });
        }
    }

    pub(super) fn anticipate(&self, action: &Action) {
        let Action::Edit(EditRequest::Detect { group, .. }) = action else {
            return;
        };
        if cfg!(target_arch = "wasm32") {
            return;
        }
        let group = *group;
        let apart = self.clone();
        let version = self.shared.version();
        let _ = std::thread::Builder::new().name("prepare-quantise".into()).spawn(move || {
            let on = apart.project.state();
            let Some(kit) = on.editing.group(group) else { return };
            // A groove or follow track can be replaced on disk without a
            // document change. Never predict an answer that reads those files.
            if kit.events.len().saturating_mul(kit.tracks.len()) < 4096
                || kit.settings.groove.is_some()
                || matches!(kit.settings.target, editing::Target::Follow(_))
                || apart.shared.version() != version
            {
                return;
            }
            let request = quantise(group);
            // Nobody asked for it, so nothing says it's worked out; and it's
            // of no use once the song is another.
            let changed = {
                let (apart, version) = (apart.clone(), version.clone());
                move || apart.still_open().is_err() || apart.shared.version() != version
            };
            let quietly = studio_engine::Stop::when(changed).quietly();
            let Ok(result) = apart.engine.work_out(on.clone(), &Action::Edit(request.clone()), &quietly) else {
                return;
            };
            if apart.still_open().is_ok() && apart.shared.version() == version {
                let prepared = apart.project.prepare_batch(result.actions.clone());
                *apart.preparation.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(Ready {
                    request,
                    version,
                    on: on.clone(),
                    result,
                });
                if let Some(after) = prepared {
                    // SAFETY: Linux PRIO_PROCESS with id zero names only this
                    // disposable worker. No GUI or audio thread changes priority.
                    #[cfg(target_os = "linux")]
                    unsafe {
                        libc::setpriority(libc::PRIO_PROCESS, 0, 19);
                    }
                    apart.engine.prepare_players(project::StepView {
                        before: on.into(),
                        after: after.into(),
                        undone: false,
                        writing: true,
                    });
                }
            }
        });
    }
}

#[test]
fn preparation_is_for_one_request_on_one_copy() {
    let request = quantise(EditGroupId(1));
    assert_eq!(
        request,
        serde_json::from_value::<EditRequest>(serde_json::json!({
          "action": "quantize_events","group":1,"settings":{"grid":16}
        }))
        .unwrap()
    );
    let version = sync::Version(vec![1]);
    let on = ProjectState::default();
    let ready = Ready {
        request: request.clone(),
        version: version.clone(),
        on: on.clone(),
        result: studio_engine::WorkedOut {
            actions: Vec::new(),
            answer: serde_json::Value::Null,
        },
    };
    assert!(ready.applies(&request, &version, &on));
    assert!(!ready.applies(&quantise(EditGroupId(2)), &version, &on));
    assert!(!ready.applies(&request, &sync::Version(vec![2]), &on));
    let mut changed = on.clone();
    changed.editing = editing::Editing::from_groups([editing::EditGroup::new(EditGroupId(1), "Kit", editing::Preset::plain())]);
    assert!(!ready.applies(&request, &version, &changed));
}
