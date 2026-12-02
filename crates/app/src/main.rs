#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

#[cfg(not(target_os = "android"))]
fn main() -> eframe::Result<()> {
    vehiclebench_app::desktop::run()
}

#[cfg(target_os = "android")]
fn main() {}
