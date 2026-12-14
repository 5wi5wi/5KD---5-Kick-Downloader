pub mod channels;
pub mod config;
pub mod deps;
pub mod extract;
pub mod hls;
pub mod hls_download;
pub mod integrity;
pub mod model;
pub mod probe;
pub mod process;
pub mod queue;
pub mod session;

#[cfg(not(target_os = "android"))]
pub mod ui;
#[cfg(not(target_os = "android"))]
pub mod updater;

#[cfg(target_os = "android")]
pub mod jni_bridge;

/// Desktop entry point. Lives here so the `5KD` binary stays a thin shim and the
/// module graph is compiled exactly once.
#[cfg(not(target_os = "android"))]
pub fn run() -> eframe::Result<()> {
    use eframe::egui;

    #[cfg(target_os = "windows")]
    if updater::maybe_run_windows_update_helper() {
        return Ok(());
    }

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("5KD - 5wi's Kick Downloader")
            .with_inner_size([980.0, 640.0])
            .with_min_inner_size([760.0, 480.0])
            .with_icon(ui::widgets::load_window_icon()),
        ..Default::default()
    };

    eframe::run_native(
        "5KD - 5wi's Kick Downloader",
        options,
        Box::new(|cc| Ok(Box::new(ui::FiveKdApp::new(cc)))),
    )
}
