//! Wireless Device Monitor — universal wireless device monitor for Windows.

pub mod app;
pub mod config;
pub mod core;
pub mod logging;
pub mod platform;
pub mod providers;
pub mod storage;
pub mod tray;
pub mod ui;

use anyhow::Context as _;

pub(crate) const APP_NAME: &str = "Wireless Device Monitor";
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

    let config = config::load_or_default(&platform::paths::config_path());
    tracing::info!(
        poll_interval_secs = config.poll_interval_secs,
        low_battery_threshold = config.low_battery_threshold,
        retention_days = config.history_retention_days,
        close_to_tray = config.close_to_tray,
        start_with_windows = config.start_with_windows,
        "configuration loaded"
    );
    if config.start_with_windows
        && let Err(error) = platform::autostart::set_enabled(true)
    {
        tracing::warn!(%error, "failed to refresh the autostart registry value");
    }

    let storage = storage::Storage::open(platform::paths::db_path(), config.history_retention_days)
        .context("failed to open the database")?;
    tracing::info!(
        path = %storage.path().display(),
        read_only = storage.is_read_only(),
        devices = storage.devices().context("failed to read devices")?.len(),
        "storage ready"
    );

    let initial_devices =
        core::discovery::load_initial_devices(&storage).context("failed to load devices")?;
    let discovery = core::discovery::spawn(
        storage,
        initial_devices.clone(),
        std::time::Duration::from_secs(config.poll_interval_secs),
    )
    .context("failed to start device discovery")?;

    let theme = match config.theme {
        config::ThemePreference::System => platform::system_theme(),
        config::ThemePreference::Light => platform::ThemeMode::Light,
        config::ThemePreference::Dark => platform::ThemeMode::Dark,
    };
    let accent_rgb = platform::system_accent().unwrap_or([0, 120, 215]);
    let accent = eframe::egui::Color32::from_rgb(accent_rgb[0], accent_rgb[1], accent_rgb[2]);
    let high_contrast = platform::high_contrast();
    tracing::info!(
        ?theme,
        ?accent_rgb,
        high_contrast,
        preference = ?config.theme,
        "system theme and accent detected"
    );

    let config_path = platform::paths::config_path();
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
            ui::theme::apply(&creation_context.egui_ctx, theme, accent, high_contrast);
            let tray = tray::Tray::start(creation_context.egui_ctx.clone());
            if tray.is_none() {
                tracing::warn!("tray icon could not be created");
            }
            Ok(Box::new(app::WdmApp::new(
                config,
                config_path,
                theme,
                accent,
                high_contrast,
                initial_devices,
                discovery,
                tray,
            )))
        }),
    )
    .map_err(|error| anyhow::anyhow!("failed to run the application: {error}"))
}
