#![windows_subsystem = "windows"]

#[cfg(windows)]
mod checks;
#[cfg(windows)]
mod danger;
#[cfg(windows)]
mod dialog;
#[cfg(windows)]
mod downloads;
#[cfg(windows)]
mod explorer;
#[cfg(windows)]
mod hover;
#[cfg_attr(not(windows), allow(dead_code))]
mod place;
#[cfg(windows)]
mod popup;
#[cfg(windows)]
mod reading;
#[cfg(windows)]
mod settings;
#[cfg(windows)]
mod theme;
#[cfg(windows)]
mod tray;

#[cfg(windows)]
fn main() -> windows::core::Result<()> {
    hover::run()
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Exeplain runs on Windows 11.");
}
