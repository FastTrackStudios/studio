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

/// How much of a clip its name lies over, seconds, with a whole song in
/// sight; nearer it's less.
const NAME: f64 = 15.0;

impl Heard {
    /// Whether something heard lies over the name of the clip from `start`
    /// to `end`, which stands at its start: the two would be written
    /// through each other.
    #[must_use]
    pub fn over_name(&self, start: f64, end: f64) -> bool {
        let next = self.0.partition_point(|stretch| stretch.1 <= start);
        self.0.get(next).is_some_and(|stretch| stretch.0 < end.min(start + NAME))
    }
}

#[cfg(test)]
mod tests {
    use super::Heard;

    #[test]
    fn a_name_is_under_what_is_heard_over_its_clips_start() {
        let heard: Heard = [(40.0, 50.0), (0.0, 10.0), (9.0, 12.0)].into_iter().collect();
        assert!(heard.over_name(0.0, 200.0), "over the start of a print as long as the song");
        assert!(heard.over_name(11.0, 60.0), "the end of one over it");
        assert!(heard.over_name(30.0, 60.0), "one that starts within the name");
        assert!(!heard.over_name(12.0, 200.0), "nothing for a while: it can be read");
        assert!(!heard.over_name(30.0, 38.0), "it ends before the next");
        assert!(!heard.over_name(60.0, 90.0), "nothing after");
        assert!(!Heard::default().over_name(0.0, 1.0), "nothing heard");
    }
}
