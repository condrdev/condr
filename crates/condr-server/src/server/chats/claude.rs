//! Claude Code's `stream-json`, the protocol its Agent SDK speaks to it, and the files it
//! keeps of a conversation (ADR 0115). The protocol has no specification: what a version of
//! the CLI adds is passed over and named in the log, and what it asks that Condr does not
//! know is refused at once.

mod config;
mod content;
mod live;
mod past;
mod record;
mod requests;
#[cfg(test)]
mod tests;
mod tools;

use super::adapter::{Adapter, Event, Past, Protocol, RecordRead, Settings, Start};
use condr_core::ChatSpec;
use condr_core::chat::{EntryId, Until};
use config::Home;
use content::Tasks;
use std::io;
use std::path::Path;
use std::sync::LazyLock;

pub(super) static CLAUDE: LazyLock<Claude> = LazyLock::new(Claude::default);

#[derive(Default)]
pub(super) struct Claude {
    /// A test's own; `None` is where the environment says.
    home: Option<Home>,
    tasks: Tasks,
    past: past::Past,
}

impl Claude {
    fn home(&self) -> io::Result<Home> {
        self.home.clone().map_or_else(Home::from_environment, Ok)
    }
}

impl Protocol for Claude {
    fn trusted(&self, directory: &Path) -> io::Result<Option<bool>> {
        self.home()?.trusted(directory).map(Some)
    }

    fn trust(&self, directory: &Path) -> io::Result<()> {
        self.home()?.trust(directory)
    }

    fn holder(&self, session_id: &str) -> Option<u32> {
        self.home().ok()?.holder(session_id)
    }

    fn record(
        &self,
        directory: &Path,
        session_id: &str,
        part: Option<&Until>,
        each: &mut dyn FnMut(Event),
    ) -> RecordRead {
        match self.home() {
            Ok(home) => record::read(&home, directory, session_id, part, &self.tasks, each),
            Err(error) => RecordRead::Unreadable(error.to_string()),
        }
    }

    fn conversations(&self, folder: Option<&Path>) -> Result<Vec<Past>, String> {
        self.home()
            .and_then(|home| self.past.list(&home.folder.join("projects"), folder))
            .map_err(|error| error.to_string())
    }

    fn image(
        &self,
        _directory: &Path,
        session_id: &str,
        entry: &EntryId,
        index: usize,
    ) -> io::Result<Option<(String, Vec<u8>)>> {
        record::image(&self.home()?, session_id, entry.as_str(), index)
    }

    fn adapter(&self, chat: &ChatSpec, start: Start) -> io::Result<Box<dyn Adapter>> {
        let place = match &start.until {
            Some(until) => {
                record::place(&self.home()?, &start.directory, &start.conversation, until)?
            }
            None => None,
        };
        let live = live::Live::new(chat, start, place, self.tasks.clone());
        Ok(Box::new(live))
    }

    fn in_terminal(&self, settings: &Settings) -> Vec<String> {
        let flags = [
            ("--permission-mode", &settings.mode),
            ("--model", &settings.model),
            ("--effort", &settings.effort),
        ];
        let set = flags
            .iter()
            .filter_map(|(flag, value)| Some([flag, value.as_deref()?]));
        let mut arguments: Vec<_> = set.flatten().map(str::to_owned).collect();
        // shortcut: a `claude.cmd` on Windows takes no quotes, so the resume fails there and
        // says why; write them to a file should that turn out to be common.
        if let Some(flags) = live::flags(settings) {
            arguments.extend(["--settings".to_owned(), flags.to_string()]);
        }
        arguments
    }
}
