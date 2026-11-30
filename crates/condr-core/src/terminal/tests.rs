mod images;
mod input;
#[cfg(windows)]
mod job;
mod notices;
mod osc;
mod process;
mod replay;
mod resize;
#[cfg(unix)]
mod shell_integration;
mod view;
#[cfg(windows)]
mod windows_shell_integration;

use super::*;
use crate::agent::AgentEventKind;
use smol_str::SmolStr;

struct RecordingWriter(Arc<Mutex<Vec<u8>>>);

impl Write for RecordingWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct BlockingRecordingWriter {
    writer: RecordingWriter,
    started: Option<mpsc::Sender<()>>,
    release: mpsc::Receiver<()>,
}

impl Write for BlockingRecordingWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if let Some(started) = self.started.take() {
            started.send(()).unwrap();
            self.release.recv().unwrap();
        }
        self.writer.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.writer.flush()
    }
}

struct FailingWriter;

struct ObservedWriter(mpsc::Sender<(Vec<u8>, Instant)>);

impl Write for ObservedWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.send((bytes.to_vec(), Instant::now())).unwrap();
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Write for FailingWriter {
    fn write(&mut self, _bytes: &[u8]) -> io::Result<usize> {
        Err(io::Error::new(io::ErrorKind::BrokenPipe, "write failed"))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
