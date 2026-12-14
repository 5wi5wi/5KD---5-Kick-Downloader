#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(not(target_os = "android"))]
fn main() -> eframe::Result<()> {
    five_kd::run()
}

#[cfg(target_os = "android")]
fn main() {}
