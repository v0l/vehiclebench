#[cfg(windows)]
pub fn beep() -> bool {
    unsafe { windows_sys::Win32::System::Diagnostics::Debug::Beep(1200, 150) != 0 }
}

#[cfg(not(windows))]
pub fn beep() -> bool {
    use std::io::Write;
    let mut out = std::io::stdout();
    out.write_all(b"\x07").and_then(|_| out.flush()).is_ok()
}
