//! What a frame goes out through, as on the app's wire: the grand master
//! over every intensity, and a freeze (STOP, STOP GROOVE) holding the
//! bytes last sent, their strobes stopped.

use fixture::Attribute;
use show_cook::live::Frame;

/// A channel: its universe, and its place there from 0.
type Channel = (u16, usize);

pub(crate) struct Wire {
    /// The dimmers, and the colour emitters of a fixture with none.
    intensities: Vec<Channel>,
    /// The strobe channels, each at the byte that shuts it and the one it
    /// doesn't strobe at.
    strobes: Vec<(Channel, u8, u8)>,
    out: Frame,
    /// The frame a freeze holds, and the level it's held at.
    frozen: Option<(Frame, f32)>,
}

impl Wire {
    pub(crate) fn of(patch: &patch::Patch, fixtures: &fixture::FixtureLibrary) -> Wire {
        let (mut intensities, mut strobes) = (Vec::new(), Vec::new());
        for patched in patch.fixtures() {
            let Ok(mode) = fixtures.check_fixture(&patched.fixture) else {
                continue;
            };
            let channels = &mode.channels.channels;
            let dimmed = channels.iter().any(|(_, attribute)| *attribute == Attribute::Dimmer);
            let shut = fixture_test::strobes_stopped(&mode.channels, &[], |_| None);
            let still = fixture_test::strobes_stopped(&mode.channels, &mode.rest, |_| None);
            for address in &patched.addresses {
                let at = |offset: u16| (address.universe, usize::from(address.start_channel.saturating_sub(1) + offset));
                intensities.extend(channels.iter().filter_map(|(offset, attribute)| match attribute {
                    Attribute::Dimmer => Some(at(*offset)),
                    Attribute::ColorAdd { .. } if !dimmed => Some(at(*offset)),
                    _ => None,
                }));
                strobes.extend(
                    shut.iter()
                        .zip(&still)
                        .map(|((offset, shut), (_, still))| (at(*offset), *shut, *still)),
                );
            }
        }
        // A fixture patched lamp by lamp is as many records on one footprint:
        // scaled once, not once a lamp.
        intensities.sort_unstable();
        intensities.dedup();
        Wire {
            intensities,
            strobes,
            out: Frame::new(&[]),
            frozen: None,
        }
    }

    /// The stage held as last sent, at `level`; none: let go.
    pub(crate) fn freeze(&mut self, level: Option<f32>) {
        let was = self.frozen.take();
        self.frozen = level.map(|level| {
            let held = was.map_or_else(
                || {
                    let mut held = self.out.clone();
                    for (channel, shut, still) in &self.strobes {
                        if let Some(slot) = slot(&mut held, *channel).filter(|slot| **slot != *shut) {
                            *slot = *still;
                        }
                    }
                    held
                },
                |(held, _)| held,
            );
            (held, level)
        });
    }

    /// `frame` as it goes out, the grand master at `master`.
    pub(crate) fn out(&mut self, frame: &Frame, master: f32) -> &Frame {
        let (from, level) = self.frozen.as_ref().map_or((frame, master), |(held, level)| (held, *level));
        self.out.numbers = from.numbers;
        self.out.levels.copy_from_slice(&from.levels[..]);
        if level < 1.0 {
            for channel in &self.intensities {
                if let Some(byte) = slot(&mut self.out, *channel) {
                    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a byte scaled down")]
                    let scaled = (f32::from(*byte) * level.max(0.0)).round() as u8;
                    *byte = scaled;
                }
            }
        }
        &self.out
    }
}

fn slot(frame: &mut Frame, (universe, channel): Channel) -> Option<&mut u8> {
    let at = frame.numbers.iter().position(|number| *number == universe && universe != 0)?;
    frame.levels[at].get_mut(channel)
}
