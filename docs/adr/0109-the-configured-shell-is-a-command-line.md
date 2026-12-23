# The Configured Shell Is a Command Line

Status: accepted 2026-12-23. Amends ADR 0055 and ADR 0080: bash, and PowerShell on Windows, get no integration when the setting gives them arguments.

`[server.terminal] shell` was a program's path, and the whole string was taken as its name. Many shells need arguments: Cmder's `cmd /k <init.bat>`, `zsh -l`, `wsl -d Ubuntu`. Someone who typed such a command got new Panes that failed to start (#62).

**One string, split by the Server.** The setting is a command line in `config.toml`, in the protocol and in the Shell field, as Windows Terminal's "Command line" is. The protocol does not change, and an installed GUI or phone needs nothing. The Server splits it by its own platform's rules, since the shell runs there:

- **Windows**: words are split at spaces, only double quotes group, and a backslash is only ever a path's. `%NAME%` expands.
- **Unix**: words are split as a POSIX shell splits them. `$NAME`, `${NAME}` and a leading `~` expand.

A variable that is not set stays as written, which leaves `$1` and `$(…)` alone. Quotes do not stop expansion. Words expand after the split, so a value with spaces stays one argument. That is why Condr expands `%OneDrive%` although `cmd` would do it itself: a business account's folder is `OneDrive - <company>`, and `cmd` would cut the path at its first space.

**Which words are the program.** A string that is a program as it stands, by path or on `PATH`, is that program without arguments, so every setting that worked still does, spaces and all. Otherwise the shortest run of words from the start that names a program is it and the rest are arguments, as `CreateProcess` reads an unquoted path. `PATH` is the one a Pane's shell starts with.

**A shell with arguments starts as written.** Condr hooks bash and PowerShell with arguments of its own (`--rcfile`, `-Command`), which `--login` or `-File` would clash with, so either gets only the person's, and no integration: no prompt jumps or long-command notifications, a worktree's setup is left to run by hand, and on Windows PowerShell's directory is not followed. zsh and fish take the integration through the environment and keep it. VS Code injects beside a few arguments it knows, such as `--login`; that list was declined until someone misses it.

**A shell that cannot start is not saved.** `SetServerSetting` is refused with `not_found`, its `program` detail naming what is missing, or `unclosed_quote`. The GUI says which beside the field in its own language and keeps the draft unsaved; "Saved" now waits for the Server's answer. An older GUI shows the Server's message as a toast. The arguments are not checked. A `config.toml` edited by hand is not checked either: a new Pane then fails and says why, rather than start another shell than the one asked for.

**Left as they are:**

- `cmd` drops the quotes around a path that holds both a space and a character special to it, such as the parentheses of `C:\Program Files (x86)`. `cmd /k call "…"` works, and the docs say so.
- When the Server restarts, a Pane whose shell cannot start is still pruned from the restored layout.

**Considered:** an array beside the string, as `[[client.editors]]` has for `command`, which the issue proposed, and a separate `shell_args` with its own field. Both need new protocol fields. The array has no form in a text field without a command line's quoting, and two ways to write one setting are one too many.

Tests: both platforms' splitting, expansion and program lookup, on any machine; `sh` with quoted arguments and, on Windows, `cmd /k` with a script in a directory with a space, in a real Pane; zsh and fish keep the integration beside arguments and bash does not; the Server refuses a missing program and an open quote and stores a command line; the Shell field shows each refusal, keeps the draft and says "Saved" only once answered; no setting stays in flight to a 0.3.3 Server, which never answers one.
