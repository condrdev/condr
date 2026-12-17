//! libghostty-vt's own log reaches `tracing` (ADR 0019). A test binary of its own: tracing
//! caches each callsite's interest process-wide, and another test's Terminal logging on its
//! own thread while this one installs its subscriber can cache the callsite as unwanted.

use condr_ghostty_vt::{Colors, Options, Rgb, Terminal};
use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Captured {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn the_librarys_log_reaches_tracing() {
    let captured = Captured::default();
    let writer = captured.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    tracing::subscriber::with_default(subscriber, || {
        let mut terminal = Terminal::new(Options {
            cols: 20,
            rows: 5,
            cell_width: 8,
            cell_height: 16,
            scrollback_bytes: 1 << 20,
            version: "Condr test".into(),
            terminfo_name: "xterm-256color".into(),
            resize_pulls_scrollback: true,
            colors: Colors {
                foreground: Rgb::from_u32(0xc9d1d9),
                background: Rgb::from_u32(0x0d1117),
                cursor: Rgb::from_u32(0xf0f6fc),
                palette: std::array::from_fn(|index| Rgb::from_u32(index as u32 * 0x010101)),
            },
            image_storage_bytes: 0,
            image_temp_dir: String::new(),
        })
        .unwrap();
        terminal.write(b"\x1b[999;999z\x1b]9999;nothing\x07");
    });
    let log = String::from_utf8(captured.0.lock().unwrap().clone()).unwrap();
    assert!(log.contains("libghostty"), "{log}");
}
