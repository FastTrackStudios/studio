//! Two real EQ → compressor strips, fed by the ahead pass. Count the
//! successful groups so an all-scalar comparison cannot pass.

use super::toys::gain::gain;
use audio::Audio;
use parameters::{Normalized, ParameterId};
use processor::{Batch, Format, Inputs, Outputs, Port, Processor};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering::Relaxed},
};
use time::{Block, SampleRate};

struct Observed<P>(P, Arc<AtomicUsize>);

impl<P: Processor> Processor for Observed<P> {
    fn name(&self) -> &'static str {
        self.0.name()
    }
    fn ports(&self) -> &[Port] {
        self.0.ports()
    }
    fn latency(&self) -> u32 {
        self.0.latency()
    }
    fn batch(&self) -> Option<Batch> {
        self.0.batch()
    }
    fn batch_state(&mut self) -> Option<&mut dyn core::any::Any> {
        self.0.batch_state()
    }
    fn batch_finished(&mut self, block: &Block, inputs: &Inputs<'_>) {
        self.0.batch_finished(block, inputs);
        self.1.fetch_add(1, Relaxed);
    }
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        self.0.process(block, inputs, outputs);
    }
}

fn render(grouped: bool) -> Vec<f32> {
    let rate = SampleRate::constant(48_000);
    let frames = 256;
    let (mut graph, mut device) = graph_engine::graph(
        Format {
            channels: 2,
            max_frames: frames,
            events: 8,
        },
        16,
    );
    let eq_calls = Arc::new(AtomicUsize::new(0));
    let comp_calls = Arc::new(AtomicUsize::new(0));
    let mut controllers = Vec::new();
    for i in 0..2 {
        let (tone, source) = gain(1.);
        let from = graph.add(source).unwrap();
        graph.set_substitute(from).unwrap();
        let (eq, processor) = eq_engine::Eq::new(rate, frames);
        eq.set(&ParameterId::name(&eq::band_id(eq::id::BAND_GAIN, i)), Normalized::new(0.8))
            .unwrap();
        eq.set(&ParameterId::name(&eq::band_id(eq::id::BAND_ON, i)), Normalized::new(1.))
            .unwrap();
        let filter = graph.add(Observed(processor, eq_calls.clone())).unwrap();
        let (comp, processor) = comp_engine::Comp::new(rate, frames);
        let compressor = graph.add(Observed(processor, comp_calls.clone())).unwrap();
        let out = graph.add_outlet::<Audio>().unwrap();
        for (a, b) in [(from, filter), (filter, compressor), (compressor, out)] {
            graph.connect(a, "out", b, "in").unwrap();
        }
        graph.set_ahead(filter, true).unwrap();
        graph.set_ahead(compressor, true).unwrap();
        controllers.push((tone, eq, comp));
    }
    graph.commit().unwrap();
    let mut block = Block::new(0, frames, rate);
    device.process(&block).unwrap();
    let mut pass = device.ahead_pass(0);
    if grouped {
        pass = pass.with_batches();
    }
    assert!(device.hand_over());
    assert!(pass.begin());
    let mut audio = Vec::new();
    for i in 0..240 {
        block = block.next();
        if i == 128 {
            controllers[1]
                .2
                .set(&ParameterId::name(comp::id::THRESHOLD), Normalized::new(0.35))
                .unwrap();
        }
        pass.process(&block, &mut |slot, _, buffer| {
            let out = buffer.get_mut::<Audio>().unwrap();
            for ch in 0..2 {
                for (k, v) in out.channel_mut(ch).iter_mut().enumerate() {
                    *v = ((k + slot as usize + ch + i) % 37) as f32 / 37. - 0.5;
                }
            }
        });
        for lane in 0..2 {
            for ch in 0..2 {
                audio.extend_from_slice(pass.lane(lane).unwrap().channel(ch));
            }
        }
    }
    pass.end();
    assert_eq!(eq_calls.load(Relaxed) > 0, grouped, "EQ");
    assert_eq!(comp_calls.load(Relaxed) > 0, grouped, "compressor");
    audio
}

#[test]
fn real_eq_and_compressor_groups_match_individual_strips() {
    let ordinary = render(false);
    assert!(ordinary.iter().any(|x| x.abs() > 0.01));
    let grouped = render(true);
    assert!(ordinary.iter().zip(grouped).all(|(a, b)| a.to_bits() == b.to_bits()));
}
