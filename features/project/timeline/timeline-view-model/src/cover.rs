//! What of a muted clip is under what's heard on its track.

/// Where a track is heard, in seconds: stretches in order, none touching
/// the next.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Heard(Vec<(f64, f64)>);

impl FromIterator<(f64, f64)> for Heard {
    /// From its heard clips' starts and ends, in any order.
    fn from_iter<T: IntoIterator<Item = (f64, f64)>>(clips: T) -> Heard {
        let mut clips: Vec<(f64, f64)> = clips.into_iter().collect();
        clips.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut heard: Vec<(f64, f64)> = Vec::new();
        for (start, end) in clips {
            match heard.last_mut() {
                Some(last) if start <= last.1 => last.1 = last.1.max(end),
                _ => heard.push((start, end)),
            }
        }
        Heard(heard)
    }
}

impl Heard {
    /// Whether what's heard lies over nearly all of `start..end`: enough
    /// that a name written on the clip under it would only show through.
    #[must_use]
    pub fn covers(&self, start: f64, end: f64) -> bool {
        let first = self.0.partition_point(|stretch| stretch.1 <= start);
        let under: f64 = self
            .0
            .iter()
            .skip(first)
            .take_while(|stretch| stretch.0 < end)
            .map(|stretch| stretch.1.min(end) - stretch.0.max(start))
            .sum();
        end > start && under >= 0.9 * (end - start)
    }
}

#[cfg(test)]
mod tests {
    use super::Heard;

    #[test]
    fn a_clip_is_covered_by_what_is_heard_over_nearly_all_of_it() {
        let heard: Heard = [(20.0, 30.0), (0.0, 10.0), (9.0, 12.0), (12.0, 14.0)].into_iter().collect();
        assert!(heard.covers(0.0, 14.0), "three clips end to end");
        assert!(heard.covers(1.0, 15.0), "all but its last second");
        assert!(!heard.covers(0.0, 30.0), "six seconds of it show between them");
        assert!(!heard.covers(14.0, 20.0), "in the gap");
        assert!(!heard.covers(5.0, 5.0), "nothing to cover");
        assert!(!Heard::default().covers(0.0, 1.0), "nothing heard");
    }
}
