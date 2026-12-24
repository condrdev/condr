# Quitting Can Stop This Machine's Server

Status: accepted 2026-12-24. Amends ADR 0003, under which closing the GUI never stopped the Server.

Closing the GUI leaves the Server, its terminals and its Agents running, which is what Condr is for. Someone who uses one machine and wants nothing left behind had to run `condr server stop` in a terminal after quitting. Paseo has a setting for this, "Keep daemon running after quit", off by default since its 0.2.3.

**The setting.** This machine's Settings › General › Startup has the switch "Keep terminals and Agents running after quit" below "Start Condr at login". It is on by default. Off, quitting the GUI stops the Server. It is the GUI's own preference, `[client] keep_running_after_quit`, so the protocol does not change.

**Only this machine's Server.** Another Device's may be in use by other people or a phone, and a paired Device may not stop it, since it could not start it again (`StopServer` is refused). SSH could, and was left out for the first reason. Another Device's General page has no such row.

**Whoever started it.** Paseo stops only a daemon its own session launched. Condr has one Server per machine (ADR 0013), and the GUI mostly finds one already running, from the last time it was open or from Autostart (ADR 0057), so that rule would leave the first quit after turning the switch off without effect. The two switches are independent: with both set to it, Condr starts at login and stops when the GUI quits.

**On by default**, unlike Paseo. Agents that outlast the window are Condr's promise, and the Companion reaches this machine only through its Server.

**What counts as quitting.** Closing the main window, Cmd+Q, the menu, and Install in the update dialog, all of which run the same quit hook. A GUI that crashes stops nothing.

**Asking first.** When the Server is to stop and this machine has Agents that are `Working` or `Blocked`, quitting asks once, with how many it interrupts. It asks after running transfers and before unsaved files, whose answer may already have saved or dropped something. Other Agents resume their conversations at the next start (ADR 0005). Programs in plain shells and connected phones are not named: the switch's title already says that terminals end. On Windows, Install asks about the same Agents because the installer stops the Server (ADR 0097); it leaves the question to quitting when quitting asks it.

**The GUI does not wait for the Server to end.** It asks with `StopServer` over a connection of its own, waits up to two seconds for the answer, and quits whatever came of it, logging a failure. The Server ends its Panes and writes its Snapshot by itself. Paseo shows a "Quitting" dialog until its daemon has stopped.

**Reopening at once.** A Server that is shutting down answers nothing and holds its bind lock, so one started meanwhile lost the bind and exited, and whoever started it reported a failure after a second and a half. Finding this machine's Server now waits up to ten seconds for the lock to be free before it starts one, for the GUI, `condr server start` and the SSH bridge alike. `stop_server` and the lock move from `condr-server` to `condr-host`, since a Client now needs both (ADR 0100).

Known gap: a Server that crashed less than a second before the quit is between restarts and cannot be asked; its Supervisor starts it again (ADR 0058). `condr server stop` covers that by waiting, which a quitting GUI does not.

Tests: a quit leaves the Server running by default and ends it with the switch off; closing the main window asks for a `Working` and a `Blocked` Agent and not for an `Idle` one, nor for any while the switch is on; Settings has the row for this machine and not for an SSH Device; the preference defaults on and round-trips; `condr server start` succeeds while the bind lock is held for longer than a start used to wait.
