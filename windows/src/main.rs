#![windows_subsystem = "windows"]
// Running the portable tests doesn't need a Windows desktop.
#[cfg(windows)]
mod audio;
#[cfg(any(windows, test))]
mod bgra;
#[cfg(windows)]
mod capture;
#[cfg(windows)]
mod desktop;
#[cfg(any(windows, test))]
mod display_access;
#[cfg(windows)]
mod download;
#[cfg(windows)]
mod gpu;
#[cfg(windows)]
mod hardware;
#[cfg(windows)]
mod hotkeys;
#[cfg(windows)]
mod preview;
#[cfg(windows)]
mod samples;
#[cfg(windows)]
mod scaler;
#[cfg(windows)]
mod screen;
#[cfg(windows)]
mod secrets;
#[cfg(windows)]
mod thermal;
#[cfg(windows)]
mod upgrade;
#[cfg(windows)]
mod video;
#[cfg(any(windows, test))]
mod visual_stack;
#[cfg(windows)]
mod watch;
#[cfg(windows)]
fn main() -> windows::core::Result<()> {
    desktop::run()
}
#[cfg(not(windows))]
fn main() {
    eprintln!("Capture Studio runs on Windows. Use cargo run --example preview -- DIR for a layout check.");
}
