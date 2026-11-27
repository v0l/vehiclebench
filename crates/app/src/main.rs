#[cfg(not(target_os = "android"))]
fn main() -> eframe::Result<()> {
    diagbench_app::desktop::run()
}

#[cfg(target_os = "android")]
fn main() {}
