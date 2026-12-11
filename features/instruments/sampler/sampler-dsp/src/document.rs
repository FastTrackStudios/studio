//! Stand-in for the sampler's `document` module (document mode stays with
//! the hosting, not moved): only the two debug switches the engine reads.

pub(crate) fn no_prefire() -> bool {
    std::env::var_os("SIGNAL_NO_PREFIRE").is_some()
}

pub(crate) fn arrival_semantics_env() -> (f32, f32) {
    match std::env::var("SIGNAL_ARRIVAL_SEMANTICS") {
        Ok(v) => {
            let mut it = v.split(',');
            let f = it.next().and_then(|x| x.trim().parse().ok()).unwrap_or(1.0);
            let b = it.next().and_then(|x| x.trim().parse().ok()).unwrap_or(0.0);
            (f, b)
        }
        Err(_) => (1.0, 0.0),
    }
}
