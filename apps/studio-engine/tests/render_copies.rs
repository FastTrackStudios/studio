//! A render plays a copy of the song with plug-in instances of its own,
//! made by the live engine's host and loaded with the live instances'
//! state: so it hears what playback hears, a change made on a plug-in
//! itself included (its own editor, which the project doesn't hold), and
//! the live instances play on untouched.

#[allow(dead_code)] // the support shared by the old suites' ports; this uses part
mod old_support;

use std::sync::Arc;

use audio::Audio;
use effect_chains::Owner;
use old_support::{InProcess, Making, Plug, Song, left_of_file};
use parameters::{Normalized, ParameterId};
use plugin_host::PluginHost as _;
use processor::{Inputs, Outputs, Port, Processor};
use time::Block;
use track::TrackId;

const THROUGH: &[Port] = &[Port::input::<Audio>("in"), Port::output::<Audio>("out")];
const GAIN_ID: &str = "copies.gain";

/// Its input times its value 0 (normalized, 0 to 1).
struct Gain {
    values: Arc<old_support::Values>,
}

impl Processor for Gain {
    fn name(&self) -> &'static str {
        "gain"
    }

    fn ports(&self) -> &[Port] {
        THROUGH
    }

    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let (Some(input), Some(out)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        let gain = self.values.get(0) as f32;
        let frames = (block.frames as usize).min(out.frames());
        for channel in 0..out.channels().min(input.channels()) {
            for (out, input) in out.channel_mut(channel)[..frames].iter_mut().zip(&input.channel(channel)[..frames]) {
                *out = input * gain;
            }
        }
    }
}

fn host() -> Arc<InProcess> {
    InProcess::new(vec![
        Plug::new(GAIN_ID, 0, |making: Making| {
            Box::new(Gain { values: making.values }) as Box<dyn Processor>
        })
        .with_values(1),
    ])
}

/// The whole song rendered by the render service: its master's left channel.
fn render_master(song: &Song) -> Vec<f32> {
    use render::Listening as _;
    let files = song
        .engine()
        .listening
        .render_mix(render::RenderMix {
            request: render::RenderRequest {
                source: render::Source::Master,
                naming: render::Naming {
                    folder: "Renders".into(),
                    pattern: "$track".into(),
                },
                ..render::RenderRequest::default()
            },
            bypass_signal: false,
            exact: true,
            full: false,
        })
        .expect("a render");
    left_of_file(&song.folder.join("Song").join(&files[0].path))
}

#[test]
fn a_render_hears_a_value_set_on_the_live_plug_in_itself_and_leaves_it_alone() {
    let host = host();
    let song = Song::new("copies-state", 128, Some(&host));
    song.track(1, "Tone", None);
    let mut click = vec![0.0; 8_192];
    click[1_000] = 0.5;
    song.audio(1, 1, 0.0, &click);
    // At full gain in the project (value 0 at 1.0).
    song.effect(Owner::Track(TrackId(1)), 10, &format!("clap:{GAIN_ID}"), &[(0, 1.0)]);
    let _ = song.engine(); // the song's actions, applied
    let [live] = host.instances_of(GAIN_ID)[..] else {
        panic!("one live instance")
    };
    // Turned down on the plug-in itself, not in the project.
    host.set_value(live, ParameterId::Number(0), Normalized::new(0.25)).unwrap();

    let master = render_master(&song);
    let peak = master.iter().fold(0.0_f32, |peak, sample| peak.max(sample.abs()));
    assert!(
        (peak - 0.125).abs() < 1e-6,
        "the render heard the live instance's value: peak {peak}"
    );
    let instances = host.instances_of(GAIN_ID);
    assert_eq!(instances.len(), 2, "the render made an instance of its own");
    assert_eq!(
        host.value(live, ParameterId::Number(0)).unwrap().get(),
        0.25,
        "the live instance kept its value"
    );
}
