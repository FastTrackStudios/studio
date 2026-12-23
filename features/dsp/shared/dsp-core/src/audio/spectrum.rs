//! A measured spectrum as the points a panel draws.

/// What a point reads where nothing was measured.
pub const SILENT_DB: f32 = -120.0;

/// `db` at `hz` (rising) as `points` levels from 20 Hz to 20 kHz, even in
/// octaves: the loudest of the bins a point covers, or between its two
/// neighbours where the bins are wider than the points.
#[must_use]
pub fn spread(hz: &[f32], db: &[f32], points: usize) -> Vec<f32> {
    let step = 1000_f32.powf(1.0 / points.saturating_sub(1).max(1) as f32);
    let half = step.sqrt();
    (0..points)
        .map(|point| {
            let at = 20.0 * step.powi(point as i32);
            let from = hz.partition_point(|f| *f < at / half);
            let to = hz.partition_point(|f| *f < at * half).min(db.len());
            let covered = db.get(from..to).unwrap_or(&[]);
            if !covered.is_empty() {
                return covered.iter().copied().fold(SILENT_DB, f32::max);
            }
            let (Some(low), Some(high)) = (from.checked_sub(1), db.get(from)) else {
                return SILENT_DB;
            };
            let t = (at - hz[low]) / (hz[from] - hz[low]);
            (db[low] + t * (high - db[low])).max(SILENT_DB)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tone_lands_on_its_point() {
        const POINTS: usize = 128;
        let hz: Vec<f32> = (0..1025).map(|i| i as f32 * 48_000.0 / 2048.0).collect();
        let mut db = vec![-90.0; hz.len()];
        db[43] = -6.0;
        let points = spread(&hz, &db, POINTS);
        assert_eq!(points.len(), POINTS);
        let loudest = (0..POINTS).max_by(|a, b| points[*a].total_cmp(&points[*b])).unwrap();
        let at = 20.0 * 1000_f32.powf(loudest as f32 / (POINTS - 1) as f32);
        assert!((at / hz[43] - 1.0).abs() < 0.06, "{at} Hz");
        assert!((points[loudest] + 6.0).abs() < 1e-3);
        assert!(spread(&[], &[], POINTS).iter().all(|v| *v == SILENT_DB));
    }
}
