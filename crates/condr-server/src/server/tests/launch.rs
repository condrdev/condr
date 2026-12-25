//! A real Server with its data directory and stand-ins for the Agents on its PATH, for
//! the requests that start an Agent in a new Pane: a Task's Start (ADR 0068) and a Team
//! run's Start and AddMember (ADR 0082). Each Agent is a script that writes the arguments
//! it was started with.

use super::tasks::{hinted, start_with, tasks_server, temp};
use super::*;
use condr_core::AgentKind;
use condr_core::agent_discovery::AgentInstallation;

pub(super) struct Fixture {
    pub(super) root: PathBuf,
    pub(super) handle: ServerHandle,
    pub(super) endpoint: Endpoint,
    pub(super) thread: Option<thread::JoinHandle<io::Result<()>>>,
}

impl Fixture {
    pub(super) fn new(name: &str) -> Self {
        Self::in_data(name, "data")
    }

    pub(super) fn in_data(name: &str, data: &str) -> Self {
        let root = temp(name);
        let (handle, endpoint, thread) = tasks_server(&root.join(data));
        Self {
            root,
            handle,
            endpoint,
            thread: Some(thread),
        }
    }

    /// One whose shells mark each command's end, which a worktree's setup waits on (ADR
    /// 0084): zsh on macOS, whose bash 3.2 marks none, bash elsewhere.
    pub(super) fn marking_commands(name: &str) -> Self {
        let root = temp(name);
        let config = root.join("config.toml");
        let shell = if cfg!(target_os = "macos") {
            "/bin/zsh"
        } else {
            "/bin/bash"
        };
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(&config, format!("[server.terminal]\nshell = '{shell}'\n")).unwrap();
        let (handle, endpoint, thread) = start_with(
            ServerConfig::ephemeral(test_endpoint().as_local_path().unwrap())
                .with_data_directory(root.join("data"))
                .with_config_path(config),
        );
        Self {
            root,
            handle,
            endpoint,
            thread: Some(thread),
        }
    }

    pub(super) fn connect(&self) -> ClientConnection {
        ClientConnection::connect(&self.endpoint, hinted()).unwrap()
    }

    /// Adds `kind` as a script that writes its arguments to `args`, one per line.
    pub(super) fn agent(&self, kind: AgentKind, executable: &str) -> PathBuf {
        let bin = self.root.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let args = self.root.join(format!("{executable}.args"));
        let script = bin.join(executable);
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\n[ \"$1\" = --version ] && echo 0.0.1 && exit\nprintf '%s\\n' \"$@\" > '{}'\n",
                args.display()
            ),
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        self.handle
            .state
            .lock()
            .unwrap()
            .launch_hooks
            .agents
            .get_or_insert_with(Vec::new)
            .push(AgentInstallation {
                kind,
                executable: script,
            });
        args
    }

    pub(super) fn agents(&self, agents: Vec<AgentInstallation>) {
        self.handle.state.lock().unwrap().launch_hooks.agents = Some(agents);
    }

    pub(super) fn session(&self) -> Session {
        Session::restore(self.handle.snapshot()).unwrap()
    }

    /// A repository with one commit, and a Workspace open on it.
    pub(super) fn repository(&self, connection: &mut ClientConnection) -> (PathBuf, WorkspaceId) {
        let repository = self.root.join("api");
        std::fs::create_dir_all(&repository).unwrap();
        run_git(&repository, &["init", "-q", "-b", "main"]);
        run_git(&repository, &["config", "user.name", "Condr Tests"]);
        run_git(
            &repository,
            &["config", "user.email", "condr@example.invalid"],
        );
        run_git(&repository, &["config", "commit.gpgsign", "false"]);
        std::fs::write(repository.join("README.md"), "api\n").unwrap();
        run_git(&repository, &["add", "README.md"]);
        run_git(&repository, &["commit", "-q", "-m", "initial"]);
        let workspace = self.workspace(connection, &repository);
        (repository, workspace)
    }

    pub(super) fn workspace(
        &self,
        connection: &mut ClientConnection,
        root: &std::path::Path,
    ) -> WorkspaceId {
        match connection
            .layout(LayoutCommand::CreateWorkspace {
                root_directory: root.to_path_buf(),
                name: None,
            })
            .unwrap()
        {
            Ok(LayoutResult::WorkspaceCreated { workspace_id, .. }) => workspace_id,
            other => panic!("{other:?}"),
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.handle.stop();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// What the Agent was started with, once its shell ran it.
pub(super) fn agent_args(args: &std::path::Path) -> Vec<String> {
    for _ in 0..600 {
        if let Ok(text) = std::fs::read_to_string(args)
            && text.ends_with('\n')
        {
            return text.lines().map(str::to_owned).collect();
        }
        thread::sleep(Duration::from_millis(50));
    }
    panic!("the Agent never started");
}

/// Waits until `done` holds of the Session.
pub(super) fn wait_for_session(fixture: &Fixture, done: impl Fn(&Session) -> bool) {
    for _ in 0..400 {
        if done(&fixture.session()) {
            return;
        }
        thread::sleep(Duration::from_millis(50));
    }
    panic!("the Session never got there");
}
