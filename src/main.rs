#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod channels;
mod config;
mod deps;
mod extract;
mod hls;
mod model;
mod probe;
mod process;
mod queue;
mod session;
mod ui;
mod updater;

use eframe::egui;

fn main() -> eframe::Result<()> {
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
