// A Windows-subsystem binary so double-clicking never opens a console. Not for the test
// harness: a windowless test process has no console, so every console child it starts
// (git in the test helpers) would flash its own window.
#![cfg_attr(all(target_os = "windows", not(test)), windows_subsystem = "windows")]

mod apca;
mod app;
mod assets;
mod color_scheme;
mod fonts;
mod http_client;
mod i18n;
mod interface_colors;
mod terminal_element;
mod widgets;

pub(crate) use app::{Condr, ConnectionKey};

// Every message in `locales/*.yml`, English when a key has no translation (ADR 0066).
rust_i18n::i18n!("locales", fallback = "en");

fn main() {
    // The one flag the GUI answers on the command line, so a package can be asked
    // which build it holds without a display.
    if std::env::args().nth(1).as_deref() == Some("--version") {
        println!("condr-gui {}", condr_core::version_text());
        return;
    }
    // Offscreen screenshots, for macOS builds with `test-support` only; see
    // `app::screenshots`.
    #[cfg(all(feature = "test-support", target_os = "macos"))]
    if let Some(directory) = std::env::var_os("CONDR_GUI_SCREENSHOTS") {
        app::screenshots::run(directory.into());
        return;
    }
    #[cfg(all(feature = "test-support", target_os = "macos"))]
    if let Some(directory) = std::env::var_os("CONDR_GUI_WEBSITE_SCREENSHOTS") {
        app::screenshots::website(directory.into());
        return;
    }
    app::run();
}
