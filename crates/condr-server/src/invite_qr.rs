//! The Invite's QR code in a terminal (ADR 0098), for `condr server invite`: two modules
//! per character cell in half blocks, black on white whatever the terminal's colours, so a
//! dark theme does not invert it.

use std::io::IsTerminal as _;

/// White modules around the code, which scanners need to find its edges.
const QUIET: usize = 2;

/// The lines that draw `text` as a QR code on standard output, or none when standard
/// output is not a terminal or the terminal is narrower than the code.
pub fn lines(text: &str) -> Option<Vec<String>> {
    let columns = std::io::stdout().is_terminal().then(columns).flatten();
    fitting(text, columns)
}

fn fitting(text: &str, columns: Option<usize>) -> Option<Vec<String>> {
    let code = qrcode::QrCode::new(text.as_bytes()).ok()?;
    let width = code.width();
    let side = width + 2 * QUIET;
    if columns? < side {
        return None;
    }
    let colors = code.to_colors();
    let dark = |x: usize, y: usize| {
        (QUIET..width + QUIET).contains(&x)
            && (QUIET..width + QUIET).contains(&y)
            && colors[(y - QUIET) * width + x - QUIET] == qrcode::Color::Dark
    };
    // 256-colour black and white, which every terminal Condr runs in draws as such.
    let color = |dark: bool| if dark { 16 } else { 231 };
    Some(
        (0..side)
            .step_by(2)
            .map(|y| {
                let mut line: String = (0..side)
                    .map(|x| {
                        format!(
                            "\x1b[38;5;{};48;5;{}m\u{2580}",
                            color(dark(x, y)),
                            color(dark(x, y + 1))
                        )
                    })
                    .collect();
                line.push_str("\x1b[0m");
                line
            })
            .collect(),
    )
}

/// The width of the terminal standard output writes to.
#[cfg(unix)]
#[allow(unsafe_code)] // TIOCGWINSZ has no safe wrapper among this crate's dependencies.
fn columns() -> Option<usize> {
    use nix::libc;
    // SAFETY: an all-zero `winsize` is valid, and TIOCGWINSZ writes one into it, which
    // outlives the call.
    let mut size: libc::winsize = unsafe { std::mem::zeroed() };
    let result = unsafe { libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, &mut size) };
    (result == 0 && size.ws_col > 0).then_some(usize::from(size.ws_col))
}

/// The width of the console window standard output writes to.
#[cfg(windows)]
#[allow(unsafe_code)] // The console API has no safe wrapper.
fn columns() -> Option<usize> {
    use windows_sys::Win32::System::Console::{
        CONSOLE_SCREEN_BUFFER_INFO, GetConsoleScreenBufferInfo, GetStdHandle, STD_OUTPUT_HANDLE,
    };
    // SAFETY: the handle is the process's own; an all-zero info is valid and the call
    // writes into it, which outlives the call.
    unsafe {
        let mut info: CONSOLE_SCREEN_BUFFER_INFO = std::mem::zeroed();
        (GetConsoleScreenBufferInfo(GetStdHandle(STD_OUTPUT_HANDLE), &mut info) != 0)
            .then(|| usize::try_from(info.srWindow.Right - info.srWindow.Left + 1).ok())
            .flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_code_is_drawn_only_to_a_terminal_wide_enough() {
        let link = format!("p2p://{}.{}", "a".repeat(43), "b".repeat(43));
        assert_eq!(fitting(&link, None), None, "not a terminal");
        let side = qrcode::QrCode::new(link.as_bytes()).unwrap().width() + 2 * QUIET;
        assert_eq!(fitting(&link, Some(side - 1)), None, "too narrow");
        let lines = fitting(&link, Some(side)).unwrap();
        assert_eq!(lines.len(), side.div_ceil(2));
        assert!(
            lines
                .iter()
                .all(|line| line.matches('\u{2580}').count() == side)
        );
        assert!(
            lines[0].starts_with("\x1b[38;5;231;48;5;231m"),
            "a white border"
        );
        assert!(lines.iter().all(|line| line.ends_with("\x1b[0m")));
    }
}
