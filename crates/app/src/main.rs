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
#[cfg(windows)]
mod install;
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
    let mut arguments = std::env::args_os().skip(1);
    match arguments.next().as_deref().and_then(|first| first.to_str()) {
        None => install::start(),
        Some("--uninstall") => install::remove(),
        Some("--explain") => match arguments.next() {
            Some(path) => hover::explain(path.into()),
            None => Ok(()),
        },
        Some(_) => hover::run(None),
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Exeplain runs on Windows 11.");
}
