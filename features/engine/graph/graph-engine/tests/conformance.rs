//! The processor contract's promises, kept by the graph's own processor,
//! the outlet.

processor_conformance::suite!(graph_engine::Outlet::<audio::Audio>::default);

/// The engine's graph keeps the graph's promises. Its real-time half is
/// dropped: nothing runs, and a few commits fit in the queue.
mod graph_promises {
    use graph_engine::graph;
    use processor::Format;

    const FORMAT: Format = Format {
        max_frames: 64,
        channels: 1,
        events: 8,
    };

    fn controller() -> graph_engine::GraphController {
        graph(FORMAT, 8).0
    }

    graph_conformance::suite!(controller);
}
