//! Wireless Device Monitor — universal wireless device monitor for Windows.

pub mod app;
pub mod core;
pub mod logging;
pub mod platform;
pub mod ui;

use anyhow::Context as _;

const APP_NAME: &str = "Wireless Device Monitor";
const MUTEX_NAME: &str = r"Local\WirelessDeviceMonitor.SingleInstance";

/// Starts the application.
///
/// # Errors
///
/// Returns an error when logging, the single-instance guard, or the UI cannot
/// be initialized.
pub fn run() -> anyhow::Result<()> {
    let _log_guard = logging::init().context("failed to initialize logging")?;

    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        "starting Wireless Device Monitor"
    );

    let Some(_instance) = platform::single_instance::acquire(MUTEX_NAME)? else {
        tracing::info!("another instance is running; bringing it to the front");
        let _ = platform::single_instance::focus_existing_window(APP_NAME);
        return Ok(());
    };

    let theme = platform::system_theme();
    tracing::info!(?theme, "system theme detected");

    let viewport = eframe::egui::ViewportBuilder::default()
        .with_inner_size([480.0, 720.0])
        .with_min_inner_size([360.0, 480.0]);

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        APP_NAME,
        options,
        Box::new(move |creation_context| {
            ui::theme::apply(&creation_context.egui_ctx, theme);
            Ok(Box::new(app::WdmApp::new(theme)))
        }),
    )
    .map_err(|error| anyhow::anyhow!("failed to run the application: {error}"))
}
