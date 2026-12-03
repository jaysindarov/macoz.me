//! Logging. Files only under `%APPDATA%\Lumen\logs`, plus stderr in debug builds.
//!
//! Log lines must never contain window titles, file paths from the user's documents, or
//! app usage that could identify them beyond what debugging needs (`knowledge.md` §11.7).

use anyhow::Result;
use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::EnvFilter;

use crate::paths;

/// Initialise tracing. Keep the returned guard alive for the life of the process, or
/// buffered log lines are lost on exit.
pub fn init(component: &str) -> Result<WorkerGuard> {
    let dir = paths::log_dir()?;
    let appender = tracing_appender::rolling::daily(dir, format!("{component}.log"));
    let (writer, guard) = tracing_appender::non_blocking(appender);

    let filter = EnvFilter::try_from_env("LUMEN_LOG").unwrap_or_else(|_| EnvFilter::new("info"));

    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(writer)
        .with_ansi(false)
        .with_target(true)
        .init();

    tracing::info!(component, version = crate::VERSION, "starting");
    // Panics leave a scrubbed report on disk (never sent anywhere).
    crate::crash::install(Box::leak(component.to_string().into_boxed_str()));
    Ok(guard)
}
