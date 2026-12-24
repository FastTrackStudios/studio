//! The chart's tempo, meter and key where it's played: what the control
//! bar shows while the chart plays, here or in the session it's joined to.

use chart::ChartPage;
use time::Seconds;

use crate::chart::OpenChart;

/// What is in force at a place of the chart.
#[derive(Debug, Clone, PartialEq)]
pub struct Now {
    /// Beats a minute, as the chart counts them.
    pub tempo: Option<f64>,
    pub meter: (u8, u8),
    pub key: Option<String>,
}

impl Now {
    /// How the chart opens.
    #[must_use]
    pub fn opening(page: &ChartPage) -> Now {
        Now {
            tempo: page.tempo,
            meter: page.meter,
            key: page.key.clone(),
        }
    }

    /// In force `at` seconds of `chart` (its `page`): the changes written up
    /// to the bar that plays there, and in a song its tempo map's own.
    #[must_use]
    pub fn at(chart: &OpenChart, page: &ChartPage, at: f64) -> Now {
        let mut now = Now::opening(page);
        let Some(playing) = page.playing(at).map(|bar| bar.number) else {
            return now;
        };
        for bar in page.bars().take_while(|bar| bar.number <= playing) {
            now.tempo = bar.tempo.or(now.tempo);
            now.meter = bar.meter;
            now.key = bar.key.clone().or(now.key);
        }
        if chart.song.is_some() {
            let map = chart.tempo();
            let opens = page
                .bars()
                .flat_map(|bar| &bar.plays)
                .map(|(from, _)| *from)
                .fold(f64::INFINITY, f64::min);
            let opening = map.tempo_at(Seconds(if opens.is_finite() { opens } else { 0.0 }));
            now.tempo = Some(page.tempo.unwrap_or(opening) * map.tempo_at(Seconds(at)) / opening);
        }
        now
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_display_says_what_is_in_force_where_it_plays() {
        let chart = OpenChart::new(
            "Made Up",
            "Made Up - Nobody\n#G 120bpm 4/4\n\nVS 2\nG | C\n\nCH 2 #A\n->60bpm A | !T3/4 D\n",
        );
        let page = chart.page().expect("it reads");
        let from = |bar: usize| page.bars().nth(bar).expect("a bar").plays[0].0 + 0.1;
        let now = |bar: usize| Now::at(&chart, &page, from(bar));
        assert_eq!(
            now(1),
            Now {
                tempo: Some(120.0),
                meter: (4, 4),
                key: Some("G".into())
            }
        );
        assert_eq!(
            now(2),
            Now {
                tempo: Some(60.0),
                meter: (4, 4),
                key: Some("A".into())
            }
        );
        assert_eq!(
            now(3),
            Now {
                tempo: Some(60.0),
                meter: (3, 4),
                key: Some("A".into())
            }
        );
        assert_eq!(Now::at(&chart, &page, -1.0), Now::opening(&page));
    }
}
