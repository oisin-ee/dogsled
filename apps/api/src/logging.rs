//! The API's logger: Loco's logger with one more filter.
//!
//! Loco 1.2.0 builds its logger in `loco_rs::logger::init` (`src/logger.rs`,
//! lines 104–175): the stdout layer and the optional file layer, under the
//! `EnvFilter` of `init_env_filter` (lines 192–212), where `RUST_LOG` or
//! `logger.override_filter` can enable any target at any level.
//! `Hooks::init_logger` (`src/app.rs`, lines 493–502) lets an application
//! build the logger itself, and `init_layer` (lines 222–247) and
//! `init_env_filter` are public for that. [`init`] repeats `loco_rs::logger::init`
//! with those parts, and adds [`wire_cap`] after the `EnvFilter`.
//!
//! Tungstenite traces the request head of the upstream handshake, with the
//! portal bearer, and the payload of every frame, with the browser's session
//! token. Its targets never pass below `warn`, whatever the configuration or
//! `RUST_LOG` says.

use loco_rs::{
    Error, Result,
    app::Hooks,
    config,
    logger::{Rotation, init_env_filter, init_layer},
};
use std::sync::OnceLock;
use tracing::{Level, Metadata, Subscriber};
use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::{
    Layer, Registry,
    filter::{FilterFn, filter_fn},
    layer::SubscriberExt,
    util::SubscriberInitExt,
};

/// The crates that log WebSocket wire data: the handshake and each frame.
const WIRE_TARGETS: &[&str] = &["tungstenite", "tokio_tungstenite"];

/// Keeps the worker of a non-blocking file layer for the process.
static FILE_WORKER: OnceLock<WorkerGuard> = OnceLock::new();

type Layers = Vec<Box<dyn Layer<Registry> + Sync + Send>>;

/// Install the logger of `config`, as `loco_rs::logger::init` does.
///
/// # Errors
/// The file layer cannot start, or a logger is already installed.
pub fn init<H: Hooks>(config: &config::Logger) -> Result<()> {
    let layers = layers(config)?;
    if layers.is_empty() {
        return Ok(());
    }
    subscriber::<H>(config, layers)
        .try_init()
        .map_err(|error| Error::Message(error.to_string()))
}

/// `layers` under the filter of `config` and [`wire_cap`].
pub fn subscriber<H: Hooks>(
    config: &config::Logger,
    layers: Layers,
) -> impl Subscriber + Send + Sync + 'static {
    tracing_subscriber::registry()
        .with(layers)
        .with(init_env_filter::<H>(
            config.override_filter.as_ref(),
            &config.level,
        ))
        .with(wire_cap())
}

/// Refuse every event and span of [`WIRE_TARGETS`] below `warn`.
pub fn wire_cap() -> FilterFn<fn(&Metadata<'_>) -> bool> {
    filter_fn(|metadata| *metadata.level() <= Level::WARN || !is_wire(metadata.target()))
}

fn is_wire(target: &str) -> bool {
    WIRE_TARGETS.iter().any(|wire| {
        target
            .strip_prefix(wire)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with("::"))
    })
}

/// The stdout layer and the file layer of `config`, when each is enabled.
fn layers(config: &config::Logger) -> Result<Layers> {
    let mut layers: Layers = Vec::new();
    if let Some(file) = config.file_appender.as_ref().filter(|file| file.enable) {
        let rotation = match file.rotation {
            Rotation::Minutely => tracing_appender::rolling::Rotation::MINUTELY,
            Rotation::Hourly => tracing_appender::rolling::Rotation::HOURLY,
            Rotation::Daily => tracing_appender::rolling::Rotation::DAILY,
            Rotation::Never => tracing_appender::rolling::Rotation::NEVER,
        };
        let appender = tracing_appender::rolling::Builder::default()
            .max_log_files(file.max_log_files)
            .rotation(rotation)
            .filename_prefix(file.filename_prefix.clone().unwrap_or_default())
            .filename_suffix(file.filename_suffix.clone().unwrap_or_default())
            .build(file.dir.as_deref().unwrap_or("./logs"))
            .map_err(Error::msg)?;
        layers.push(if file.non_blocking {
            let (writer, worker) = tracing_appender::non_blocking(appender);
            FILE_WORKER
                .set(worker)
                .map_err(|_| Error::string("the file logger is already installed"))?;
            init_layer(writer, &file.format, false)
        } else {
            init_layer(appender, &file.format, false)
        });
    }
    if config.enable {
        layers.push(init_layer(std::io::stdout, &config.format, true));
    }
    Ok(layers)
}
