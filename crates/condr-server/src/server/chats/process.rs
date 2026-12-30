//! One Chat's process (ADR 0115): its lines both ways, its end, and nothing of what they
//! mean. A thread each writes its input, reads its output and its errors, and waits for it.

use super::adapter::parse_line;
use crate::poison::OrAbort;
use condr_core::{AgentKind, ProcessIdentity, ProcessTree, end_left_behind};
use serde_json::Value;
use std::io::{self, BufRead, BufReader, Read, Write as _};
use std::process::{ChildStderr, Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

/// How long it has to end by itself: after SIGTERM, or on Windows, which has none, after
/// its input closed.
pub(super) const GRACE: Duration = Duration::from_secs(if cfg!(windows) { 3 } else { 5 });
/// How often one whose output stays open is asked whether it still runs: a command it left
/// running may hold that.
const POLL: Duration = Duration::from_millis(500);
/// No line of either protocol comes near it: an image in one is 16 MiB.
const MAX_LINE_BYTES: u64 = 64 * 1024 * 1024;
/// Lines read together are one step for the Chat.
const MAX_BATCH: usize = 256;
/// The last of what it says on stderr, which is why it ended.
const KEPT_ERROR_BYTES: usize = 8 * 1024;

/// The end of what a process says on stderr, read so that it never waits to say more.
pub(super) struct LastErrors(Arc<Mutex<Vec<u8>>>);

impl LastErrors {
    /// `open` is dropped once there is no more.
    pub(super) fn of(mut errors: ChildStderr, open: mpsc::Sender<()>) -> io::Result<Self> {
        let last = Self(Arc::default());
        let kept = Arc::clone(&last.0);
        thread::Builder::new()
            .name("condr-chat-errors".into())
            .spawn(move || {
                let _open = open;
                let mut chunk = [0; 4096];
                while let Ok(read @ 1..) = errors.read(&mut chunk) {
                    let mut kept = kept.lock().or_abort();
                    kept.extend_from_slice(&chunk[..read]);
                    let over = kept.len().saturating_sub(KEPT_ERROR_BYTES);
                    kept.drain(..over);
                }
            })?;
        Ok(last)
    }

    pub(super) fn said(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().or_abort()).into_owned()
    }
}

pub(in crate::server) struct ChatProcess {
    state: Mutex<State>,
    input: Mutex<Option<mpsc::Sender<String>>>,
    /// The conversation it writes to, once that has an ID.
    conversation: Mutex<Option<(AgentKind, String)>>,
}

enum State {
    Runs(ProcessTree),
    /// An earlier Server's.
    LeftBehind(ProcessIdentity),
    /// Ended, or what of it could not be.
    Ended(Result<(), String>),
}

impl ChatProcess {
    /// Starts `command`, whose lines [`Self::listen`] then gives.
    pub(super) fn spawn(command: &mut Command) -> io::Result<Arc<Self>> {
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut tree = ProcessTree::spawn_apart(command)?;
        let mut stdin = tree.child().stdin.take().expect("it was piped");
        let (input, lines) = mpsc::channel::<String>();
        thread::Builder::new()
            .name("condr-chat-writer".into())
            .spawn(move || {
                for mut line in lines {
                    line.push('\n');
                    // It has ended, which the one waiting for it says.
                    if stdin.write_all(line.as_bytes()).is_err() || stdin.flush().is_err() {
                        return;
                    }
                }
            })?;
        Ok(Arc::new(Self {
            state: Mutex::new(State::Runs(tree)),
            input: Mutex::new(Some(input)),
            conversation: Mutex::default(),
        }))
    }

    pub(super) fn left_behind(process: ProcessIdentity) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(State::LeftBehind(process)),
            input: Mutex::new(None),
            conversation: Mutex::default(),
        })
    }

    pub(super) fn identity(&self) -> Option<ProcessIdentity> {
        match &*self.state.lock().or_abort() {
            State::Runs(tree) => tree.identity(),
            State::LeftBehind(process) => Some(*process),
            State::Ended(_) => None,
        }
    }

    pub(super) fn writes_to(&self, agent: AgentKind, session_id: &str) {
        *self.conversation.lock().or_abort() = Some((agent, session_id.to_owned()));
    }

    pub(super) fn is_writer_of(&self, agent: AgentKind, session_id: &str) -> bool {
        let conversation = self.conversation.lock().or_abort();
        matches!(&*conversation, Some((kind, id)) if *kind == agent && id == session_id)
    }

    /// Gives `hear` what it writes, a step at a time, and calls `exited` with the last of
    /// its errors once it has ended by itself.
    pub(super) fn listen(
        self: &Arc<Self>,
        mut hear: impl FnMut(Vec<Value>) + Send + 'static,
        exited: impl FnOnce(&str) + Send + 'static,
    ) -> io::Result<()> {
        let (stdout, mut stderr) = match &mut *self.state.lock().or_abort() {
            State::Runs(tree) => (tree.child().stdout.take(), tree.child().stderr.take()),
            _ => (None, None),
        };
        let (Some(stdout), Some(errors)) = (stdout, stderr.take()) else {
            return Ok(());
        };
        // Dropped when the output ends, or its reader panics.
        let (open, closed) = mpsc::channel::<()>();
        let last = LastErrors::of(errors, open.clone())?;
        thread::Builder::new()
            .name("condr-chat-reader".into())
            .spawn(move || {
                let _open = open;
                read_lines(stdout, &mut hear);
            })?;
        let process = Arc::clone(self);
        thread::Builder::new()
            .name("condr-chat-waiter".into())
            .spawn(move || {
                if process.wait(&closed) {
                    exited(&last.said());
                }
            })?;
        Ok(())
    }

    /// Waits until it has ended. Says whether it did so by itself.
    fn wait(&self, closed: &mpsc::Receiver<()>) -> bool {
        loop {
            let silent = closed.recv_timeout(POLL) != Err(RecvTimeoutError::Timeout);
            let ended = match &mut *self.state.lock().or_abort() {
                State::Runs(tree) => !matches!(tree.child().try_wait(), Ok(None)),
                _ => return false,
            };
            if silent || ended {
                // Its last words, which something it left running may keep open.
                let _ = closed.recv_timeout(POLL);
                let _ = self.end();
                return true;
            }
        }
    }

    pub(super) fn write(&self, lines: Vec<String>) {
        if let Some(input) = &*self.input.lock().or_abort() {
            for line in lines {
                let _ = input.send(line);
            }
        }
    }

    /// It says from now on that it does not end.
    #[cfg(all(test, unix))]
    pub(super) fn never_ends(&self) {
        *self.state.lock().or_abort() = State::Ended(Err("claude (1) still runs".into()));
    }

    /// Ends it and all it started, and says what still runs. A second call waits for the
    /// first and answers the same.
    pub(in crate::server) fn end(&self) -> Result<(), String> {
        let input = self.input.lock().or_abort().take();
        if cfg!(windows) {
            // Closed once what was written has gone, which is what asks it to end there.
            drop(input);
        }
        let mut state = self.state.lock().or_abort();
        let ended = match &mut *state {
            State::Runs(tree) => tree.end(GRACE),
            State::LeftBehind(process) => end_left_behind(*process, GRACE),
            State::Ended(ended) => return ended.clone(),
        }
        .map_err(|error| error.to_string());
        if let Err(error) = &ended {
            tracing::warn!("a Chat's process did not end: {error}");
        }
        *state = State::Ended(ended.clone());
        ended
    }
}

/// Reads one JSON value a line, those that came together as one step.
pub(super) fn read_lines(output: impl Read, hear: &mut impl FnMut(Vec<Value>)) {
    let mut output = BufReader::with_capacity(64 * 1024, output);
    let mut line = Vec::new();
    let mut batch = Vec::new();
    loop {
        line.clear();
        let limit = MAX_LINE_BYTES;
        let read = (&mut output).take(limit).read_until(b'\n', &mut line);
        if !matches!(read, Ok(1..)) {
            break;
        }
        if line.last() != Some(&b'\n') && line.len() as u64 == limit {
            tracing::warn!("skipped a line of over {MAX_LINE_BYTES} bytes from an agent CLI");
            if output.skip_until(b'\n').is_err() {
                break;
            }
        } else {
            match parse_line(&line) {
                Ok(value) => batch.push(value),
                // Never what it says: that may hold a secret.
                Err(error) if !line.trim_ascii().is_empty() => {
                    tracing::debug!("an agent CLI wrote a line that is no JSON: {error}");
                }
                Err(_) => {}
            }
        }
        let more = output.buffer().contains(&b'\n') && batch.len() < MAX_BATCH;
        if !more && !batch.is_empty() {
            hear(std::mem::take(&mut batch));
        }
    }
    if !batch.is_empty() {
        hear(batch);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn lines_that_came_together_are_one_step_and_what_is_no_json_is_passed_over() {
        let mut steps = Vec::new();
        let output = b"{\"a\":1}\nnot json\n\n{\"b\":2}\n{\"c\"" as &[u8];
        read_lines(output, &mut |step| steps.push(step));
        assert_eq!(steps, [vec![json!({"a": 1}), json!({"b": 2})]]);
    }

    #[cfg(unix)]
    fn shell(script: &str) -> (Arc<ChatProcess>, mpsc::Receiver<Result<Vec<Value>, String>>) {
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        let process = ChatProcess::spawn(&mut command).unwrap();
        let (heard, events) = mpsc::channel();
        let exited = heard.clone();
        process
            .listen(
                move |lines| heard.send(Ok(lines)).unwrap(),
                move |errors| exited.send(Err(errors.to_owned())).unwrap(),
            )
            .unwrap();
        (process, events)
    }

    #[cfg(unix)]
    const PATIENCE: Duration = Duration::from_secs(20);

    #[cfg(unix)]
    #[test]
    fn what_it_wrote_last_comes_before_its_end_and_its_errors_say_why() {
        // The command it leaves running keeps its output open.
        let (process, events) =
            shell("read -r line; echo \"$line\"; sleep 60 & echo 'no more quota' >&2; exit 3");
        process.write(vec!["{\"a\":1}".into()]);
        let mut lines = Vec::new();
        let errors = loop {
            match events.recv_timeout(PATIENCE).unwrap() {
                Ok(step) => lines.extend(step),
                Err(errors) => break errors,
            }
        };
        assert_eq!(lines, [json!({"a": 1})]);
        assert_eq!(errors.trim(), "no more quota");
    }

    #[cfg(unix)]
    #[test]
    fn one_that_is_ended_says_nothing_of_it_and_is_gone() {
        let (process, events) = shell("echo '{}'; while :; do sleep 1; done");
        events.recv_timeout(PATIENCE).unwrap().unwrap();
        let identity = process.identity().unwrap();
        process.end().unwrap();
        process.end().unwrap();
        assert_ne!(ProcessIdentity::of(identity.pid), Some(identity));
        // The one waiting for it lets go without a word.
        assert!(events.recv_timeout(PATIENCE).is_err());
    }
}
