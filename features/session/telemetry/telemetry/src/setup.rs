//! The one place that knows where spans, events and metrics go.
//!
//! Library crates only use `tracing`. An app calls [`init`] first thing in
//! `main` and keeps the guard until it exits.

use opentelemetry::{global, trace::TracerProvider};
use opentelemetry_otlp::{MetricExporter, SpanExporter};
use opentelemetry_sdk::{Resource, metrics::SdkMeterProvider, propagation::TraceContextPropagator, trace::SdkTracerProvider};
use tracing_subscriber::{EnvFilter, Layer, filter::LevelFilter, fmt::format::FmtSpan, layer::SubscriberExt, util::SubscriberInitExt};

/// Flushes what's still queued when dropped. Keep it alive for the whole of `main`.
pub struct Telemetry {
    export: Option<(SdkTracerProvider, SdkMeterProvider)>,
}

#[derive(Debug, thiserror::Error)]
#[error("couldn't set up the OTLP exporter: {0}")]
pub struct TelemetryError(#[from] opentelemetry_otlp::ExporterBuildError);

/// Spans and events are printed to stderr, one line per span when it
/// closes; `RUST_LOG` chooses how much.
///
/// Spans at info and above, and every metric, are also exported over OTLP
/// (HTTP) to the collector on this machine, which forwards them to
/// OpenObserve. The address is `OTEL_EXPORTER_OTLP_ENDPOINT` when set, and
/// otherwise OTLP's default, `http://localhost:4318`. `OTEL_SDK_DISABLED=true`
/// turns exporting off: tests, and machines with no collector.
pub fn init(service: &'static str) -> Result<Telemetry, TelemetryError> {
    // RUST_LOG decides what's printed. It doesn't change what's exported.
    let printed = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(DEFAULT_FILTER));
    let console = tracing_subscriber::fmt::layer()
        .with_writer(std::io::stderr)
        .with_span_events(FmtSpan::CLOSE)
        .with_filter(printed);
    // What a watched thread (a window's) ran, for its late frames to name.
    let registry = tracing_subscriber::registry().with(console).with(crate::hitch::Watch);

    if !exporting(std::env::var("OTEL_SDK_DISABLED").ok().as_deref()) {
        registry.init();
        return Ok(Telemetry { export: None });
    }

    let resource = Resource::builder().with_service_name(service).build();
    let traces = SdkTracerProvider::builder()
        .with_batch_exporter(SpanExporter::builder().with_http().build()?)
        .with_resource(resource.clone())
        .build();
    let metrics = SdkMeterProvider::builder()
        .with_periodic_exporter(MetricExporter::builder().with_http().build()?)
        .with_resource(resource)
        .build();
    global::set_text_map_propagator(TraceContextPropagator::new());
    registry
        .with(
            tracing_opentelemetry::layer()
                .with_tracer(traces.tracer(service))
                .with_filter(quiet_dependencies(LevelFilter::INFO)),
        )
        .with(tracing_opentelemetry::MetricsLayer::new(metrics.clone())) // every metric, at any level
        .init();
    Ok(Telemetry {
        export: Some((traces, metrics)),
    })
}

/// What's printed when `RUST_LOG` isn't set: info, but not the document
/// library's own span closes. Loro instruments its internals at info, and
/// a long-running Studio printed every one: 250 MB in 35 minutes headless.
pub const DEFAULT_FILTER: &str = "info,loro_internal=warn,loro=warn";

/// `level`, with the dependencies that instrument their insides at it
/// (Loro) held at warn: what's exported.
fn quiet_dependencies(level: LevelFilter) -> tracing_subscriber::filter::Targets {
    tracing_subscriber::filter::Targets::new()
        .with_default(level)
        .with_target("loro_internal", LevelFilter::WARN)
        .with_target("loro", LevelFilter::WARN)
}

/// OpenTelemetry's own switch: export unless `OTEL_SDK_DISABLED` is `true`.
fn exporting(sdk_disabled: Option<&str>) -> bool {
    !sdk_disabled.is_some_and(|value| value.trim().eq_ignore_ascii_case("true"))
}

impl Drop for Telemetry {
    fn drop(&mut self) {
        if let Some((traces, metrics)) = self.export.take() {
            // Shutting down flushes. If the collector is down there's nobody
            // to tell, and the app is exiting either way.
            let _ = traces.shutdown();
            let _ = metrics.shutdown();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::exporting;

    #[test]
    fn it_exports_unless_told_not_to() {
        assert!(exporting(None));
        // Loro's own info spans aren't printed or exported by default.
        let filter = tracing_subscriber::EnvFilter::new(super::DEFAULT_FILTER);
        assert!(filter.to_string().contains("loro_internal=warn"), "{filter}");
        let exported = super::quiet_dependencies(super::LevelFilter::INFO);
        assert!(
            !exported.would_enable("loro_internal::oplog", &tracing::Level::INFO) && exported.would_enable("studio", &tracing::Level::INFO)
        );
        assert!(exporting(Some("false")) && exporting(Some("")));
        assert!(!exporting(Some("true")) && !exporting(Some("TRUE")) && !exporting(Some(" true ")));
    }
}
