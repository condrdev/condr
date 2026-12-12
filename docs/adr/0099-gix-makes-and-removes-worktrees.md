# gix Makes and Removes Worktrees

Status: accepted 2026-12-12. Changes how ADR 0083 makes and prunes a worktree, and what ADR 0085 leaves after a removal stopped half way. ADR 0083 and 0085 carry notes pointing here.

gix had no `git worktree add` or `remove`, so Condr wrote git's `worktrees/<id>` layout itself, checked the tree out with gix's primitives and deleted the folder in an order of its own. gix 0.91 has both, and they handle more than Condr's code did: `core.sharedRepository`, `worktree.useRelativePaths`, `extensions.worktreeConfig`, sparse checkout, the new `HEAD`'s reflog, a branch that a bisect or rebase holds, and a destination that another worktree already names.

## Decision

**Creation is `Repository::add_worktree`.** Condr still makes the branch, writes its upstream, and refuses a branch that is checked out elsewhere, with its own message, before gix runs. gix registers the worktree locked, checks it out, unlocks it, and undoes all of it when the checkout fails. A failure after that removes the worktree and, as before, the branch Condr made. When the person set no git identity, the new `HEAD`'s reflog takes gix's generic committer, as a branch Condr makes does; Condr opens the repository with it, so the worktree gix opens from it has it too.

**Removal is gix's `Proxy::remove`.** Remove Worktree is `Force::Never`, which refuses uncommitted or untracked files, as Condr's own check did, and also an initialized submodule, which status does not show. Condr counts each initialized submodule as a change, as gix finds them, so the dialog lists it and offers Remove anyway, and a plain removal is refused before its teardown runs rather than after. Remove anyway is `Force::DiscardChanges`. A locked worktree stays either way. gix removes the registration even when a file that another program holds open keeps part of the checkout, so a removal stopped half way frees the branch and leaves an ordinary folder for the person to delete. Under ADR 0085, the same failure left a worktree that a second removal could finish. A forced removal therefore still checks, before its teardown, that the Workspace is a linked worktree of its repository: the repository found above such a folder is not the one to tear down.

**Pruning is gix's `is_prunable`.** A registration whose `gitdir` cannot be read is pruned too, as `git worktree prune` prunes it; ADR 0083 kept it.

A Git error that Condr shows carries gix's causes, joined after its outermost step; a gix error's own message names only that step.

## Tests

In `condr-core`, git reads a created worktree back as its own: listed, clean, on its branch. A checkout that fails takes back its registration, its folder and the branch made for it. A destination inside a file fails with the cause and leaves nothing behind. Removing a worktree with an untracked file, or with an initialized submodule, is refused unless forced. The test repositories set no git identity, so creating a worktree in them takes the generic committer wherever no global identity is set, as in CI. A removal stopped half way frees the branch and keeps the file that was held.
