//! The models a stage runs: the parametric engine, or one of the hardware
//! models. Moved from `plugin-core`'s `fx/eq.rs` (`model_id`, `model_name`),
//! which reads them from here.

/// One model a stage can run.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Model {
    /// Stable id. **Persisted** (the plug-in's `model_id`): a session
    /// restores the model from this, the index only when it's missing.
    pub id: &'static str,
    /// What the `model` parameter prints, and a stack chip's tooltip.
    pub name: &'static str,
}

/// Every model, by the `model` parameter's value: 0 the parametric engine,
/// 1 Pultec, 2 Neve, 3 API, 4 SSL E, 5 SSL G.
pub const MODELS: &[Model] = &[
    Model {
        id: "parametric",
        name: "Default",
    },
    Model {
        id: "pultec",
        name: "Pultec EQP-1A",
    },
    Model {
        id: "neve_1073",
        name: "Neve 1073",
    },
    Model {
        id: "api_550a",
        name: "API 550A",
    },
    Model {
        id: "ssl_e",
        name: "SSL E",
    },
    Model {
        id: "ssl_g",
        name: "SSL G",
    },
];

/// The `model` value `id` names, if there's such a model.
#[must_use]
pub fn model_index(id: &str) -> Option<usize> {
    MODELS.iter().position(|model| model.id == id)
}
