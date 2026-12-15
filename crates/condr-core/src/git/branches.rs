//! What Create Worktree picks from and the one fetch Condr runs (ADR 0083).

use std::io::Read as _;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use super::changes::{GitBranches, LinkedWorktree};
use super::repository::{GitError, GitRepository, git_error};
use gix::bstr::ByteSlice as _;

/// How long a fetch may take before it is stopped and the last fetch's refs stand.
const FETCH_TIMEOUT: Duration = Duration::from_secs(30);

impl GitRepository {
    /// Every local and remote-tracking branch and every linked worktree whose folder exists,
    /// once the registrations of those deleted by hand are pruned.
    pub fn branches(&self) -> Result<GitBranches, GitError> {
        let repo = self.open()?;
        super::repository::prune_worktrees(&repo);
        let mut branches = GitBranches::default();
        let platform = repo.references().map_err(git_error)?;
        for reference in platform.all().map_err(git_error)? {
            let reference = reference.map_err(git_error)?;
            let name = reference.name().as_bstr().to_str_lossy().into_owned();
            if let Some(local) = name.strip_prefix("refs/heads/") {
                branches.local.push(local.to_owned());
            } else if let Some(remote) = name.strip_prefix("refs/remotes/")
                && !remote.ends_with("/HEAD")
            {
                branches.remote.push(remote.to_owned());
            }
        }
        branches.local.sort();
        branches.remote.sort();
        for proxy in repo.worktrees().map_err(git_error)? {
            // A folder deleted without `git worktree remove` is what `git worktree prune` drops.
            let Ok(root) = proxy.base() else { continue };
            if !root.is_dir() {
                continue;
            }
            // As discovery spells it: git writes `/` on Windows too, and its real path, which
            // is reached here through the link this repository was.
            let root = gix::path::realpath(&root).unwrap_or(root);
            let root = super::repository::spelled_like(&root, &self.root);
            // The protocol names a path in UTF-8 (ADR 0028), so a folder named otherwise,
            // which Linux allows, is one no Client could open.
            if root.to_str().is_none() {
                continue;
            }
            let branch = proxy
                .into_repo_with_possibly_inaccessible_worktree()
                .ok()
                .and_then(|worktree| worktree.head_name().ok().flatten())
                .map(|name| name.shorten().to_str_lossy().into_owned());
            branches.worktrees.push(LinkedWorktree { root, branch });
        }
        branches.worktrees.sort_by(|a, b| a.root.cmp(&b.root));
        Ok(branches)
    }

    /// The person's own `git fetch` of the remote `start` names, `origin/main`, else of the
    /// default remote: the only one, else `origin`. Their credentials, proxy and ssh
    /// configuration apply, which gix cannot reach. Nothing may prompt, since no one sees
    /// the Server's terminal; a repository without a remote has nothing to fetch.
    pub fn fetch(&self, start: Option<&str>) -> Result<(), GitError> {
        let repo = self.open()?;
        let remotes: Vec<String> = repo
            .remote_names()
            .into_iter()
            .map(|name| name.to_string())
            .collect();
        let named = start.and_then(|start| {
            remotes
                .iter()
                .filter(|remote| start.starts_with(&format!("{remote}/")))
                .max_by_key(|remote| remote.len())
                .cloned()
        });
        let Some(remote) = named.or_else(|| {
            repo.remote_default_name(gix::remote::Direction::Fetch)
                .map(|name| name.to_string())
        }) else {
            return Ok(());
        };
        let ssh_configured = std::env::var_os("GIT_SSH_COMMAND").is_some()
            || std::env::var_os("GIT_SSH").is_some()
            || repo.config_snapshot().string("core.sshCommand").is_some();
        run_fetch(&self.root, &remote, !ssh_configured)
    }
}

fn run_fetch(root: &Path, remote: &str, batch_ssh: bool) -> Result<(), GitError> {
    let mut command = Command::new("git");
    command
        .arg("-C")
        .arg(root)
        // `--`: a remote name is never an option.
        .args(["fetch", "--quiet", "--", remote])
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    if batch_ssh {
        // A passphrase or host-key prompt would wait on a terminal no one sees.
        command.env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes");
    }
    // The Server runs without a console; a console child would pop up a window.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    // The tree: a fetch stopped at its deadline takes its `ssh` or `git-remote-https` along.
    let mut tree = crate::ProcessTree::spawn(&mut command).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            GitError("git is not installed".into())
        } else {
            GitError(format!("cannot run git fetch: {error}"))
        }
    })?;
    let child = tree.child();
    let mut stderr = child.stderr.take().expect("piped");
    let reader = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = stderr.read_to_string(&mut text);
        text
    });
    let deadline = Instant::now() + FETCH_TIMEOUT;
    let status = loop {
        match tree.child().try_wait().map_err(git_error)? {
            Some(status) => break status,
            None if Instant::now() >= deadline => {
                tree.kill();
                return Err(GitError(format!(
                    "git fetch {remote} took longer than {} s",
                    FETCH_TIMEOUT.as_secs()
                )));
            }
            None => std::thread::sleep(Duration::from_millis(50)),
        }
    };
    let stderr = reader.join().unwrap_or_default();
    if status.success() {
        return Ok(());
    }
    let reason = stderr
        .lines()
        .map(str::trim)
        .rfind(|line| !line.is_empty())
        .map_or_else(|| status.to_string(), str::to_owned);
    Err(GitError(format!("git fetch {remote} failed: {reason}")))
}
