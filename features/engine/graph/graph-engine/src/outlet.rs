use std::marker::PhantomData;

use processor::{Inputs, Media, Outputs, Port, Processor};
use time::Block;

/// One of the graph's outputs, for any media: passes its input through.
/// What makes it an outlet is that the graph aligns every outlet with the
/// latest, so everything leaves together (see
/// [`GraphController::add_outlet`](crate::GraphController::add_outlet)).
pub struct Outlet<M> {
    ports: [Port; 2],
    media: PhantomData<fn() -> M>,
}

impl<M: Media> Default for Outlet<M> {
    fn default() -> Self {
        Outlet {
            ports: [Port::input::<M>("in"), Port::output::<M>("out")],
            media: PhantomData,
        }
    }
}

impl<M: Media> Processor for Outlet<M> {
    fn name(&self) -> &'static str {
        "outlet"
    }

    fn ports(&self) -> &[Port] {
        &self.ports
    }

    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        if let (Some(input), Some(output)) = (inputs.get::<M>(0), outputs.get_mut::<M>(0)) {
            M::merge(output, input, block.frames);
        }
    }
}
