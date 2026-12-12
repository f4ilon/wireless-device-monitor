use std::{fs, io};

use anyhow::Context as _;
use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::{EnvFilter, layer::SubscriberExt as _, util::SubscriberInitExt as _};

use crate::platform::paths;

/// Initializes stderr and rolling-file logging.
///
/// The returned guard must stay alive for the duration of the process so that
/// buffered log records are flushed.
///
/// # Errors
///
/// Returns an error when the log directory cannot be created or the global
/// subscriber is already installed.
pub fn init() -> anyhow::Result<WorkerGuard> {
    let log_dir = paths::log_dir();
    fs::create_dir_all(&log_dir)
        .with_context(|| format!("failed to create log directory {}", log_dir.display()))?;

    let appender = tracing_appender::rolling::daily(&log_dir, "wdm.log");
    let (file_writer, guard) = tracing_appender::non_blocking(appender);

    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("info,wireless_device_monitor=debug"));

    tracing_subscriber::registry()
        .with(filter)
        .with(
            tracing_subscriber::fmt::layer()
                .with_writer(file_writer)
                .with_ansi(false),
        )
        .with(tracing_subscriber::fmt::layer().with_writer(io::stderr))
        .try_init()
        .context("failed to install the tracing subscriber")?;

    Ok(guard)
}
