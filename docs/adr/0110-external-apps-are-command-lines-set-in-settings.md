# External Apps Are Command Lines Set in Settings

Status: accepted 2026-12-24. Amends ADR 0045: the reveal action and "Open in"'s file manager entry use the person's commands when there are any, and on Windows the shell's API rather than `explorer.exe`.

"Open in" and the reveal actions always went to File Explorer, Finder or `xdg-open`, and `[[client.editors]]` could only be edited by hand, where few found it (#69).

**The system first, commands over it.** `[client.file_manager]` holds two optional commands: `open` shows a folder's contents and `reveal` shows an entry selected in its folder. An empty one leaves that to the system. With `open` alone, revealing opens the entry's folder with it, since going back to the file manager the person replaced would be worse than losing the selection. With `reveal` alone, folders still open in the system's. A dangling link reveals its folder, as before.

**A command is one line.** It is split as the shell setting is (ADR 0109), by the GUI, on whose machine it runs. The path takes the place of each `{path}`, inside quotes or not, and always stays in one argument; without one it goes last. On Windows a word such as `/select,{path}` becomes `/select,"C:\a b"`, quoted around the path alone, because programs there parse the line themselves and Explorer and Total Commander do not take the switch inside the quotes. A batch file is left to std's escaping, or a folder named `%CMDCMDLINE%&calc` would run `calc`. A name without an extension finds `code.cmd`, which `std::process::Command` alone does not.

`[[client.editors]] command` was an array. It still loads, marked `compat(0.3.5)`, and the first change made in Settings writes the list back as lines. Comments between its entries are lost then.

**Windows asks the shell, not `explorer.exe`.** `explorer.exe` is always File Explorer, whatever file manager the person made the default. A folder now opens through `ShellExecuteW` without a verb, which uses the default one. A file manager may take `open` over, as Files does now, or add a verb of its own and make it the default, as Files did with `openinfiles`; GPUI's `open_with_system` names `open` and would miss the second. An entry is revealed through `SHOpenFolderAndSelectItems`, which hands the selection to a file manager that registers its window with the shell, as Files' launcher does. In one that does not, the folder opens and Windows gives up on the selection with `E_ABORT`, which is no failure to show; the person sets `reveal` to have the file selected there. Both are in `condr-host`'s `desktop_shell`, on a thread of their own with the apartment the shell needs, and a failure is a toast. GPUI's `reveal_path` calls the same API but only logs a failure.

**Settings › External apps** lists the editors found on this machine, which cannot be changed, then the person's own with Edit and Remove, and has a field for each of the file manager's commands. A change applies at once. A name that is empty or taken, a program that is not found and an open quote are refused under their field and nothing is saved. `config.toml` edited by hand is not checked: the launch fails and says why. Renaming an editor carries over the projects that open in it. A list that does not parse is shown as the error it is and cannot be changed from Settings, which would drop the entries it could not read.

With a command of the person's own, the menus say "file manager" rather than the name of the one it replaced.

**Declined:**

- A name for the file manager. The menus need one word, and "File Manager" is it.
- Presets for more editors or file managers, hiding a detected editor, and ordering. Nobody has asked.
- Selecting the entry on Linux through `org.freedesktop.FileManager1`. `reveal = 'dolphin --select {path}'` now does it for whoever wants it.

Tests: both config forms, and the list on disk edited rather than the one read at startup; where `{path}` goes, and on Windows its quoting beside a switch and not for a batch file; what each combination of the two commands runs; the labels; adding, refusing, renaming and removing an editor in Settings, and a list that did not load; a file manager's command refused, saved and emptied.
