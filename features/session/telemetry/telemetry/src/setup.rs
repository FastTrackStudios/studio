//! The one place that knows where spans, events and metrics go.
//!
//! Library crates only use `tracing`. An app calls [`init`] first thing in
//! `main` and keeps the guard until it exits.

use std::collections::HashMap;

use opentelemetry::{KeyValue, global, trace::TracerProvider};
use opentelemetry_otlp::{MetricExporter, SpanExporter, WithExportConfig, WithHttpConfig};
use opentelemetry_sdk::{Resource, metrics::SdkMeterProvider, propagation::TraceContextPropagator, trace::SdkTracerProvider};
use tracing_subscriber::{
    EnvFilter, Layer, filter::LevelFilter, fmt::MakeWriter, fmt::format::FmtSpan, layer::SubscriberExt, registry::LookupSpan,
    util::SubscriberInitExt,
};

use crate::crash;
use crate::privacy::{self, Consent};

/// Flushes what's still queued when dropped. Keep it alive for the whole of `main`.
pub struct Telemetry {
    export: Option<(SdkTracerProvider, SdkMeterProvider)>,
}

#[derive(Debug, thiserror::Error)]
#[error("couldn't set up the OTLP exporter: {0}")]
pub struct TelemetryError(#[from] opentelemetry_otlp::ExporterBuildError);

/// Events at info and above are printed to stderr. With `RUST_LOG` set it
/// chooses how much is, and each span is printed too when it closes.
///
/// Spans at info and above, and every metric, are also exported over OTLP
/// (HTTP). Where to is [`destination`]'s decision:
///
/// - a collector the environment names (`OTEL_EXPORTER_OTLP_ENDPOINT`, with
///   `OTEL_EXPORTER_OTLP_HEADERS` for its credentials): a developer's own
///   collector. It is probed at start, and not used if nothing listens there
///   within [`PROBE`]: said once, instead of every batch failing ("export
///   exhausted") for the whole run;
/// - otherwise [`DEFAULT_ENDPOINT`], with the ingest key this build carries
///   ([`BAKED_INGEST_KEY`], or `FTS_OTLP_INGEST_KEY` at run time): every
///   install's default;
/// - a build with no key and no named collector exports nothing, and says so
///   once.
///
/// `OTEL_SDK_DISABLED=true`, `DO_NOT_TRACK=1` and `FTS_TELEMETRY=off` turn
/// exporting off (tests, and anyone who asks not to be measured).
///
/// Offline never stalls the app: spans queue in a bounded batch (a full one
/// drops), exports run on their own threads, and each gives up after
/// [`EXPORT_TIMEOUT`], so even quitting offline waits that long at most.
pub fn init(service: &'static str) -> Result<Telemetry, TelemetryError> {
    // RUST_LOG decides what's printed. It doesn't change what's exported.
    let console = printed(EnvFilter::try_from_default_env().ok(), std::io::stderr);
    // What a watched thread (a window's) ran, for its late frames to name.
    let registry = tracing_subscriber::registry().with(console).with(crate::hitch::Watch);

    // The person's choice, and the install's random id (not made for someone who said no).
    let dir = privacy::config_dir();
    let consent = dir.as_deref().map_or(Consent::Unasked, Consent::read);
    let install_id = match (&dir, consent) {
        (Some(dir), consent) if consent.allows_export() => privacy::install_id(dir),
        _ => "none".to_string(),
    };
    // A panic leaves a crash file whatever the choice (it stays on the machine); it is sent only when exporting.
    let crash = crash::Context {
        app: service,
        version: env!("CARGO_PKG_VERSION"),
        commit: COMMIT,
        os: std::env::consts::OS,
        arch: std::env::consts::ARCH,
        install_id: install_id.clone(),
    };
    crash::install_hook(crash.clone(), dir);
    if !consent.allows_export() {
        registry.init();
        return Ok(Telemetry { export: None });
    }

    let (traces_exporter, metrics_exporter) = match destination(|name| std::env::var(name).ok(), BAKED_INGEST_KEY) {
        Destination::Off(Why::Disabled) => {
            registry.init();
            return Ok(Telemetry { export: None });
        }
        Destination::Off(Why::NoKey) => {
            registry.init();
            tracing::warn!(
                "telemetry off: this build has no ingest key (FTS_OTLP_INGEST_KEY) and OTEL_EXPORTER_OTLP_ENDPOINT names no collector"
            );
            return Ok(Telemetry { export: None });
        }
        Destination::Named(endpoint) => {
            if !answers(&endpoint) {
                registry.init();
                tracing::info!(%endpoint, "telemetry not exported: no collector answers there (OTEL_EXPORTER_OTLP_ENDPOINT names one)");
                return Ok(Telemetry { export: None });
            }
            (
                SpanExporter::builder().with_http().build()?,
                MetricExporter::builder().with_http().build()?,
            )
        }
        Destination::Default { key } => {
            // No probe: the app starts at once whether or not the network is up.
            let header = || HashMap::from([(KEY_HEADER.to_string(), key.0.clone())]);
            (
                SpanExporter::builder()
                    .with_http()
                    .with_endpoint(format!("{DEFAULT_ENDPOINT}/v1/traces"))
                    .with_headers(header())
                    .with_timeout(EXPORT_TIMEOUT)
                    .build()?,
                MetricExporter::builder()
                    .with_http()
                    .with_endpoint(format!("{DEFAULT_ENDPOINT}/v1/metrics"))
                    .with_headers(header())
                    .with_timeout(EXPORT_TIMEOUT)
                    .build()?,
            )
        }
    };

    // What an install says about itself: its random id, the build, the OS. Never a host name or account.
    // `FTS_MACHINE_LABEL` ("voyager") is for our own machines to set, so an agent can ask for "Signal on
    // Voyager"; an install doesn't set it, and nothing is made from the host name.
    let machine = std::env::var("FTS_MACHINE_LABEL")
        .ok()
        .map(|label| label.trim().to_string())
        .filter(|label| !label.is_empty());
    let resource = Resource::builder()
        .with_service_name(service)
        .with_attributes(
            [
                KeyValue::new("service.version", crash.version),
                KeyValue::new("fts.commit", crash.commit),
                KeyValue::new("os.type", crash.os),
                KeyValue::new("host.arch", crash.arch),
                KeyValue::new("fts.install_id", install_id),
            ]
            .into_iter()
            .chain(machine.map(|label| KeyValue::new("fts.machine", label))),
        )
        .build();
    let traces = SdkTracerProvider::builder()
        .with_batch_exporter(crate::withheld::Withheld::new(traces_exporter))
        .with_resource(resource.clone())
        .build();
    let flushing = traces.clone();
    crash::set_flush(move || {
        let _ = flushing.force_flush(); // at a crash there's nobody to tell if it fails
    });
    let metrics = SdkMeterProvider::builder()
        .with_periodic_exporter(metrics_exporter)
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

/// What's printed `to` a person's terminal or the system's journal: what
/// `RUST_LOG` `asked` for, each span's end with it. Not asked, events alone:
/// a window ends hundreds of spans a second, and an idle Session printed
/// 70 KB of them and more.
fn printed<S, W>(asked: Option<EnvFilter>, to: W) -> impl Layer<S>
where
    S: tracing::Subscriber + for<'span> LookupSpan<'span>,
    W: for<'writer> MakeWriter<'writer> + Send + Sync + 'static,
{
    let ends = if asked.is_some() { FmtSpan::CLOSE } else { FmtSpan::NONE };
    tracing_subscriber::fmt::layer()
        .with_writer(to)
        .with_span_events(ends)
        .with_filter(asked.unwrap_or_else(|| EnvFilter::new(DEFAULT_FILTER)))
}

/// What's printed when `RUST_LOG` isn't set: info, but not the document
/// library's own. Loro instruments its internals at info.
pub const DEFAULT_FILTER: &str = "info,loro_internal=warn,loro=warn";

/// `level`, with the dependencies that instrument their insides at it
/// (Loro) held at warn: what's exported.
fn quiet_dependencies(level: LevelFilter) -> tracing_subscriber::filter::Targets {
    tracing_subscriber::filter::Targets::new()
        .with_default(level)
        .with_target("loro_internal", LevelFilter::WARN)
        .with_target("loro", LevelFilter::WARN)
}

/// How long the collector has to answer at start, unless
/// `STUDIO_OTLP_PROBE_MS` says otherwise (a phone over a tailnet relay
/// can take longer than a machine's own collector).
pub const PROBE: std::time::Duration = std::time::Duration::from_millis(300);

fn probe() -> std::time::Duration {
    std::env::var("STUDIO_OTLP_PROBE_MS")
        .ok()
        .and_then(|ms| ms.trim().parse::<u64>().ok())
        .map_or(PROBE, std::time::Duration::from_millis)
}

pub use crate::privacy::DEFAULT_ENDPOINT;

/// The header the ingest key travels in.
pub const KEY_HEADER: &str = "X-Ingest-Key";

/// The commit a release was built from (`FTS_COMMIT`, set by `scripts/bundle`),
/// for crash reports and the resource. A dev build has none.
const COMMIT: &str = match option_env!("FTS_COMMIT") {
    Some(commit) => commit,
    None => "dev",
};

/// The ingest key this build carries: `FTS_OTLP_INGEST_KEY` as it was when
/// the build ran (never committed; `docs/telemetry.md` says where each build
/// path reads it from). `None` when the build had none, and then nothing is
/// exported unless the environment names a collector. The key can only write
/// telemetry (no read, no admin); rotating it is a new key in infra and a new
/// build.
pub const BAKED_INGEST_KEY: Option<&str> = option_env!("FTS_OTLP_INGEST_KEY");

/// How long one export may take before it is given up. Short, so that
/// quitting offline never makes the app wait on the network.
pub const EXPORT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(3);

/// The ingest key, which never prints: it is in `Debug` output (a failed
/// assertion, a logged value) as `<redacted>`.
#[derive(PartialEq, Eq)]
struct IngestKey(String);

impl std::fmt::Debug for IngestKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("IngestKey(<redacted>)")
    }
}

/// Why nothing is exported.
#[derive(Debug, PartialEq, Eq)]
enum Why {
    /// Someone asked: `OTEL_SDK_DISABLED`, `DO_NOT_TRACK` or `FTS_TELEMETRY`.
    Disabled,
    /// No collector named, and no key to send to the default one.
    NoKey,
}

/// Where spans and metrics go.
#[derive(Debug, PartialEq, Eq)]
enum Destination {
    Off(Why),
    /// The collector the environment names (its address as given): the
    /// exporters read its credentials from `OTEL_EXPORTER_OTLP_HEADERS`.
    Named(String),
    /// [`DEFAULT_ENDPOINT`], with this key in [`KEY_HEADER`].
    Default {
        key: IngestKey,
    },
}

/// Where telemetry goes, from the environment (`var`) and the key the build
/// carries (`baked`). Someone's "off" wins over everything; then a named
/// collector (the traces' own address first); then the default endpoint, if
/// there is a key for it (`FTS_OTLP_INGEST_KEY` at run time, else the baked one).
fn destination(var: impl Fn(&str) -> Option<String>, baked: Option<&str>) -> Destination {
    let set = |name: &str| var(name).map(|value| value.trim().to_string()).filter(|value| !value.is_empty());
    if privacy::switched_off_by(&var).is_some() {
        return Destination::Off(Why::Disabled);
    }
    if let Some(endpoint) = ["OTEL_EXPORTER_OTLP_TRACES_ENDPOINT", "OTEL_EXPORTER_OTLP_ENDPOINT"]
        .into_iter()
        .find_map(set)
    {
        return Destination::Named(endpoint);
    }
    match set("FTS_OTLP_INGEST_KEY").or_else(|| baked.map(str::trim).filter(|key| !key.is_empty()).map(String::from)) {
        Some(key) => Destination::Default { key: IngestKey(key) },
        None => Destination::Off(Why::NoKey),
    }
}

/// The host and port an endpoint URL names (`http://host:4318/v1/traces`
/// → `host:4318`; no port: 80 for http, 443 for https).
fn host_and_port(endpoint: &str) -> Option<String> {
    let endpoint = endpoint.trim();
    let (port, rest) = match endpoint.split_once("://") {
        Some((scheme, rest)) => (if scheme.eq_ignore_ascii_case("https") { 443 } else { 80 }, rest),
        None => (80, endpoint),
    };
    let authority = rest.split(['/', '?', '#']).next().filter(|authority| !authority.is_empty())?;
    let authority = authority.rsplit_once('@').map_or(authority, |(_, host)| host);
    let has_port = authority
        .rsplit_once(':')
        .is_some_and(|(host, port)| !host.ends_with(':') && port.parse::<u16>().is_ok() && !host.is_empty());
    Some(if has_port {
        authority.to_string()
    } else {
        format!("{authority}:{port}")
    })
}

/// Whether anything listens at `endpoint`: a TCP connection within
/// [`PROBE`] (or `STUDIO_OTLP_PROBE_MS`) to any of its addresses.
fn answers(endpoint: &str) -> bool {
    use std::net::{TcpStream, ToSocketAddrs};
    let Some(address) = host_and_port(endpoint) else { return false };
    address
        .to_socket_addrs()
        .is_ok_and(|mut addresses| addresses.any(|at| TcpStream::connect_timeout(&at, probe()).is_ok()))
}

impl Telemetry {
    /// Whether spans go anywhere: a collector answered at start.
    pub fn exporting(&self) -> bool {
        self.export.is_some()
    }

    /// Send what's queued now rather than with the next batch: for spans
    /// that must not wait (a crash report, when the app may go down again).
    pub fn flush(&self) {
        if let Some((traces, _)) = &self.export
            && let Err(why) = traces.force_flush()
        {
            tracing::debug!(error = %why, "telemetry: flush failed");
        }
    }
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
    fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name| pairs.iter().find(|(key, _)| *key == name).map(|(_, value)| value.to_string())
    }

    fn key(text: &str) -> super::IngestKey {
        super::IngestKey(text.to_string())
    }

    /// What's printed, kept instead.
    #[derive(Clone, Default)]
    struct Paper(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

    impl std::io::Write for Paper {
        fn write(&mut self, line: &[u8]) -> std::io::Result<usize> {
            self.0.lock().expect("one writer at a time").write(line)
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// What's printed while a span with an event in it runs and ends.
    fn lines(asked: Option<&str>) -> Vec<String> {
        use tracing_subscriber::layer::SubscriberExt;

        let paper = Paper::default();
        let to = paper.clone();
        let printed = super::printed(asked.map(tracing_subscriber::EnvFilter::new), move || to.clone());
        tracing::subscriber::with_default(tracing_subscriber::registry().with(printed), || {
            tracing::info_span!("a_tick").in_scope(|| tracing::info!("the song is open"));
        });
        let text = String::from_utf8(paper.0.lock().expect("nobody writes now").clone()).expect("words");
        text.lines().map(str::to_owned).collect()
    }

    #[test]
    fn a_span_that_ends_is_printed_only_when_rust_log_asks() {
        let unasked = lines(None);
        assert_eq!(unasked.len(), 1, "the event alone: {unasked:?}");
        assert!(unasked[0].contains("the song is open"), "{unasked:?}");
        let asked = lines(Some("info"));
        assert_eq!(asked.len(), 2, "the event and the span's end: {asked:?}");
        assert!(asked[1].contains("a_tick") && asked[1].contains("close"), "{asked:?}");
        assert_eq!(lines(Some("warn")), [""; 0], "RUST_LOG still chooses how much");
    }

    /// Where telemetry goes: off when asked, else the collector the
    /// environment names, else the default endpoint with a key, else off.
    #[test]
    fn it_goes_where_the_environment_and_the_build_say() {
        use super::{Destination::*, Why, destination};
        let default = |text: &str| Default { key: key(text) };

        assert_eq!(
            destination(env(&[]), Some("baked")),
            default("baked"),
            "an install: the default endpoint, the key it carries"
        );
        assert_eq!(
            destination(env(&[("FTS_OTLP_INGEST_KEY", "run")]), Some("baked")),
            default("run"),
            "a run-time key beats the baked one"
        );
        assert_eq!(
            destination(env(&[("FTS_OTLP_INGEST_KEY", "run")]), None),
            default("run"),
            "and stands in for a build with none"
        );
        assert_eq!(destination(env(&[]), None), Off(Why::NoKey), "no key, no collector: off");
        assert_eq!(destination(env(&[]), Some("  ")), Off(Why::NoKey), "a blank key is none");

        let named = |pairs: &[(&str, &str)]| destination(env(pairs), Some("baked"));
        assert_eq!(
            named(&[("OTEL_EXPORTER_OTLP_ENDPOINT", "http://box:4318")]),
            Named("http://box:4318".into()),
            "a named collector beats the default"
        );
        assert_eq!(
            named(&[
                ("OTEL_EXPORTER_OTLP_ENDPOINT", "http://box:4318"),
                ("OTEL_EXPORTER_OTLP_TRACES_ENDPOINT", "http://traces:1")
            ]),
            Named("http://traces:1".into()),
            "the traces' own first"
        );
        assert_eq!(
            named(&[("OTEL_EXPORTER_OTLP_ENDPOINT", "  ")]),
            default("baked"),
            "an empty endpoint is unset"
        );

        for off in [
            ("OTEL_SDK_DISABLED", "true"),
            ("OTEL_SDK_DISABLED", " TRUE "),
            ("DO_NOT_TRACK", "1"),
            ("DO_NOT_TRACK", "true"),
            ("FTS_TELEMETRY", "off"),
            ("FTS_TELEMETRY", "OFF"),
            ("FTS_TELEMETRY", "0"),
        ] {
            assert_eq!(named(&[off]), Off(Why::Disabled), "{off:?}");
            assert_eq!(
                named(&[off, ("OTEL_EXPORTER_OTLP_ENDPOINT", "http://box:4318")]),
                Off(Why::Disabled),
                "off wins over a named collector: {off:?}"
            );
        }
        assert_eq!(
            named(&[("DO_NOT_TRACK", "0"), ("FTS_TELEMETRY", "on"), ("OTEL_SDK_DISABLED", "false")]),
            default("baked"),
            "the other values leave it on"
        );
    }

    /// What an install says about itself carries no host name, user or process:
    /// the SDK's default detectors add none (a new SDK that does fails this).
    #[test]
    fn the_resource_has_no_host_or_user() {
        let resource = super::Resource::builder().with_service_name("signal").build();
        let keys: Vec<String> = resource.iter().map(|(key, _)| key.as_str().to_string()).collect();
        for key in &keys {
            assert!(
                !["host.name", "host.id", "user.", "process.", "os.description", "device.id"]
                    .iter()
                    .any(|bad| key.starts_with(bad)),
                "{key} in {keys:?}"
            );
        }
        assert!(keys.iter().any(|key| key == "service.name"), "{keys:?}");
    }

    /// The key is in `Debug` output (a failed assertion, a log) never.
    #[test]
    fn the_key_never_prints() {
        let shown = format!("{:?}", super::Destination::Default { key: key("s3cret-value") });
        assert!(!shown.contains("s3cret"), "{shown}");
        assert!(shown.contains("redacted"), "{shown}");
    }

    /// The address probed for a named collector.
    #[test]
    fn the_collector_probed_is_the_one_exported_to() {
        use super::host_and_port;
        assert_eq!(host_and_port("http://localhost:4318").as_deref(), Some("localhost:4318"));
        assert_eq!(host_and_port("http://box:4318/v1/traces").as_deref(), Some("box:4318"));
        assert_eq!(host_and_port("https://otel.example").as_deref(), Some("otel.example:443"));
        assert_eq!(host_and_port("http://user:pw@box/x").as_deref(), Some("box:80"));
        assert_eq!(host_and_port("http://[::1]:4318").as_deref(), Some("[::1]:4318"));
        assert_eq!(host_and_port("http://").as_deref(), None);
    }

    /// Nothing listening: not exported. A listener: exported.
    #[test]
    fn a_collector_that_answers_is_exported_to_and_one_that_doesnt_isnt() {
        let _alone = crate::SPAWN_AND_SOCKETS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let open = format!("http://{}", listener.local_addr().unwrap());
        assert!(super::answers(&open));
        drop(listener);
        assert!(!super::answers(&open), "nothing listens there now");
    }

    #[test]
    fn it_exports_unless_told_not_to() {
        let exporting = |value: Option<&str>| {
            crate::privacy::switched_off_by(|name| value.filter(|_| name == "OTEL_SDK_DISABLED").map(str::to_owned)).is_none()
        };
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
