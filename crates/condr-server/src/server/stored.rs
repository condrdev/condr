//! The Server's database, opened once as the Server starts for the Tasks (ADR 0068), the
//! approved repository commands (ADR 0084), the Teams (ADR 0082), their group chats (ADR 0120)
//! and what it needs of the Chats across a restart (ADR 0115).

use super::chats::stored::StoredChat;
use super::groups::StoredGroup;
use condr_core::{PaneId, Task, Team};
use std::collections::BTreeMap;

/// What the database held when the Server started, and the writer that keeps it.
#[derive(Default)]
pub(super) struct Stored {
    #[cfg(feature = "store")]
    pub(super) store: Option<std::sync::Arc<crate::store_writer::StoreWriter>>,
    pub(super) tasks: Vec<Task>,
    pub(super) approvals: std::collections::HashSet<String>,
    pub(super) teams: Vec<Team>,
    pub(super) groups: BTreeMap<PaneId, StoredGroup>,
    pub(super) chats: BTreeMap<PaneId, StoredChat>,
}

/// What the database in `data_directory` keeps; empty, kept in memory, for a Server
/// without one or whose database will not open; `None` for a build without the store,
/// which keeps neither Tasks nor Teams.
pub(super) fn open(data_directory: Option<&std::path::Path>) -> Option<Stored> {
    #[cfg(not(feature = "store"))]
    {
        let _ = data_directory;
        None
    }
    #[cfg(feature = "store")]
    {
        let Some(directory) = data_directory else {
            return Some(Stored::default());
        };
        let path = directory.join(crate::store::FILE_NAME);
        Some(match crate::store_writer::StoreWriter::open(&path) {
            Ok(opened) => Stored {
                store: Some(std::sync::Arc::new(opened.store)),
                tasks: opened.tasks,
                approvals: opened.approvals,
                teams: opened.teams,
                groups: opened.groups,
                chats: opened.chats,
            },
            Err(error) => {
                tracing::error!(
                    "cannot open the Server database {}: {error}; Tasks, Teams and queued \
                     messages are kept in memory until the Server restarts",
                    path.display()
                );
                Stored::default()
            }
        })
    }
}
