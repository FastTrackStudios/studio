//! A law checked: its numbers are usable, so both directions are total.

use crate::manifest::Law;

/// A [`Law`] whose numbers have been checked ([`Checked::new`]).
#[derive(Debug, Clone, PartialEq)]
pub enum Checked {
    Same,
    Linear { slope: f64, at: f64 },
    Log { face: (f64, f64), engine: (f64, f64) },
    Curve { points: Vec<(f64, f64)> },
    Table { values: Vec<f64> },
    Lookup { values: Vec<f64> },
}

impl Checked {
    /// The law as written, or why it can't run.
    ///
    /// # Errors
    /// A zero slope, a log through zero, a curve with fewer than two points
    /// or not strictly monotonic, an empty table, a number that isn't finite.
    pub fn new(law: &Law) -> Result<Checked, String> {
        let finite = |values: &[f64]| values.iter().all(|v| v.is_finite());
        match law {
            Law::Same => Ok(Checked::Same),
            Law::Linear { slope, at } => {
                if !finite(&[*slope, *at]) || *slope == 0.0 {
                    return Err(format!("a linear law needs a finite, non-zero slope (slope {slope}, at {at})"));
                }
                Ok(Checked::Linear { slope: *slope, at: *at })
            }
            Law::Log { face, engine } => {
                let (Some(face), Some(engine)) = (pair(face), pair(engine)) else {
                    return Err("a log law's face and engine are each two numbers, (from to)".into());
                };
                if !finite(&[face.0, face.1, engine.0, engine.1]) || face.0 == face.1 {
                    return Err(format!(
                        "a log law's face range ({} {}) needs two different finite ends",
                        face.0, face.1
                    ));
                }
                if engine.0 <= 0.0 || engine.1 <= 0.0 || engine.0 == engine.1 {
                    return Err(format!(
                        "a log law's engine range ({} {}) needs two different ends above zero",
                        engine.0, engine.1
                    ));
                }
                Ok(Checked::Log { face, engine })
            }
            Law::Curve { points } => {
                let points: Option<Vec<(f64, f64)>> = points.iter().map(|p| pair(p)).collect();
                let Some(points) = points.filter(|p| p.len() >= 2) else {
                    return Err("a curve is two or more (control engine) points".into());
                };
                if !points.iter().all(|(f, e)| f.is_finite() && e.is_finite()) {
                    return Err("a curve's points are finite numbers".into());
                }
                if !strictly_monotonic(points.iter().map(|p| p.0)) || !strictly_monotonic(points.iter().map(|p| p.1)) {
                    return Err("a curve's points rise (or fall) strictly in both the control and the engine, so it runs both ways".into());
                }
                Ok(Checked::Curve { points })
            }
            Law::Table { values } => {
                if values.is_empty() || !finite(values) {
                    return Err("a table law needs one or more finite values".into());
                }
                Ok(Checked::Table { values: values.clone() })
            }
            Law::Lookup { values } => {
                if values.is_empty() || !finite(values) {
                    return Err("a lookup law needs one or more finite values".into());
                }
                Ok(Checked::Lookup { values: values.clone() })
            }
        }
    }

    /// The engine's value for the control's `value`.
    #[must_use]
    pub fn to_engine(&self, value: f64) -> f64 {
        match self {
            Checked::Same => value,
            Checked::Linear { slope, at } => slope * value + at,
            Checked::Log { face, engine } => {
                let at = ((value - face.0) / (face.1 - face.0)).clamp(0.0, 1.0);
                engine.0 * (engine.1 / engine.0).powf(at)
            }
            Checked::Curve { points } => through(points.iter().copied(), value),
            Checked::Table { values } => {
                let last = values.len() - 1;
                values[(value.round().max(0.0) as usize).min(last)]
            }
            Checked::Lookup { values } => values.iter().position(|v| (v - value).abs() < 0.5).unwrap_or(0) as f64,
        }
    }

    /// The control's value that shows the engine's `value`.
    #[must_use]
    pub fn to_face(&self, value: f64) -> f64 {
        match self {
            Checked::Same => value,
            Checked::Linear { slope, at } => (value - at) / slope,
            Checked::Log { face, engine } => {
                let at = ((value.max(f64::MIN_POSITIVE) / engine.0).ln() / (engine.1 / engine.0).ln()).clamp(0.0, 1.0);
                face.0 + at * (face.1 - face.0)
            }
            Checked::Curve { points } => through(points.iter().map(|&(f, e)| (e, f)), value),
            Checked::Lookup { values } => {
                let last = values.len() - 1;
                values[(value.round().max(0.0) as usize).min(last)]
            }
            Checked::Table { values } => values
                .iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| (*a - value).abs().total_cmp(&(*b - value).abs()))
                .map_or(0.0, |(at, _)| at as f64),
        }
    }
}

/// Two numbers, if that's what `values` is.
pub(crate) fn pair(values: &[f64]) -> Option<(f64, f64)> {
    match values {
        [a, b] => Some((*a, *b)),
        _ => None,
    }
}

fn strictly_monotonic(values: impl Iterator<Item = f64> + Clone) -> bool {
    let rising = values.clone().zip(values.clone().skip(1)).all(|(a, b)| b > a);
    let falling = values.clone().zip(values.skip(1)).all(|(a, b)| b < a);
    rising || falling
}

/// `x` on the straight lines through `points` (sorted either way by x),
/// held at the ends.
fn through(points: impl Iterator<Item = (f64, f64)>, x: f64) -> f64 {
    let mut points: Vec<(f64, f64)> = points.collect();
    if points[0].0 > points[points.len() - 1].0 {
        points.reverse();
    }
    let first = points[0];
    let last = points[points.len() - 1];
    if x <= first.0 {
        return first.1;
    }
    if x >= last.0 {
        return last.1;
    }
    points
        .windows(2)
        .find(|w| x <= w[1].0)
        .map_or(last.1, |w| w[0].1 + (x - w[0].0) / (w[1].0 - w[0].0) * (w[1].1 - w[0].1))
}
