//! The shell integration on Windows (ADR 0080), in real PowerShells and Git Bash started
//! the way `spawn_shell` starts them, without the startup files of the machine the test
//! runs on.

use super::*;
use crate::terminal::shell::{is_msys_bash, prompt_reports_cwd};
use crate::terminal::shell_integration::apply;

const POWERSHELLS: [&str; 2] = ["pwsh.exe", "powershell.exe"];

/// What a test types and waits for in one shell.
struct Shell {
    runtime: TerminalRuntime,
    root: PathBuf,
    /// Part of the shell's prompt.
    prompt: &'static str,
    /// A line that prints 40 lines and then `<marker>`, without `<marker>` in the line.
    print_lines: fn(&str) -> String,
    /// A line that sets a steady block cursor and prints `shaped-ok`.
    set_block: &'static str,
}

impl Drop for Shell {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn scratch(name: &str) -> PathBuf {
    let root =
        std::env::temp_dir().join(format!("condr-windows-shell-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    root
}

fn spawn(mut command: CommandBuilder, program: &str, root: &Path) -> TerminalRuntime {
    let integration = install_shell_integration(&root.join("data")).unwrap();
    command.cwd(root);
    let announces = apply(&mut command, program, &[], &integration);
    assert!(announces, "{program}");
    let mut runtime = TerminalRuntime::spawn(command, TerminalSize::new(24, 120)).unwrap();
    runtime.announces = announces;
    runtime.prompt_reports_cwd = prompt_reports_cwd(program, &[]);
    runtime
}

/// `program` with Condr's prompt hook and integration, or `None` when it is not installed.
fn integrated_powershell(program: &str, name: &str) -> Option<Shell> {
    let program = find_on_path(program)?.display().to_string();
    let root = scratch(name);
    let mut command = shell_command(&program, &[]);
    command.get_argv_mut().insert(1, "-NoProfile".into());
    Some(Shell {
        runtime: spawn(command, &program, &root),
        root,
        prompt: "PS ",
        print_lines: |marker| {
            let (head, tail) = marker.split_at(1);
            format!("1..40; '{head}' + '{tail}'\r")
        },
        set_block: "[Console]::Write(\"$([char]27)[2 q\"); 'shaped' + '-ok'\r",
    })
}

/// Git for Windows' or MSYS2's bash on PATH, in a home of its own, or `None`.
fn integrated_bash(name: &str) -> Option<Shell> {
    let program = std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|directory| directory.join("bash.exe"))
        // Git's `cmd`, the one folder its installer puts on PATH, has none.
        .filter(|path| path.is_file())
        .map(|path| path.display().to_string())
        .find(|path| is_msys_bash(path))?;
    let root = scratch(name);
    std::fs::write(
        root.join(".bashrc"),
        "PS1='user$ '\nFROM_BASHRC=rc\nSEEN=${CONDR_BASH_INTEGRATION-unset}\n",
    )
    .unwrap();
    let mut command = shell_command(&program, &[]);
    command.env("HOME", &root);
    Some(Shell {
        runtime: spawn(command, &program, &root),
        root,
        prompt: "user$",
        print_lines: |marker| {
            let (head, tail) = marker.split_at(1);
            // Builtins: a bash that is not a login shell may have no /usr/bin on PATH.
            format!("printf '%s\\n' {{1..40}}; echo {head}''{tail}\r")
        },
        set_block: "printf '\\e[2 q'; echo shaped-''ok\r",
    })
}

fn find_on_path(program: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|directory| directory.join(program))
        .find(|path| path.is_file())
}

/// Every Windows shell with integration that this machine has.
fn shells(name: &str) -> Vec<Shell> {
    POWERSHELLS
        .iter()
        .filter_map(|program| integrated_powershell(program, &format!("{name}-{program}")))
        .chain(integrated_bash(&format!("{name}-bash")))
        .collect()
}

fn wait_until(what: &str, runtime: &TerminalRuntime, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(
            Instant::now() < deadline,
            "{what}: {}",
            runtime.visible_text()
        );
        thread::sleep(Duration::from_millis(20));
    }
}

fn wait_for(runtime: &TerminalRuntime, needle: &str) {
    wait_until(&format!("never showed {needle:?}"), runtime, || {
        runtime.visible_text().contains(needle)
    });
}

fn wait_for_prompt_after(shell: &Shell, marker: &str) {
    wait_until(
        &format!("no prompt after {marker:?}"),
        &shell.runtime,
        || {
            shell
                .runtime
                .visible_text()
                .split_once(marker)
                .is_some_and(|(_, after)| after.contains(shell.prompt))
        },
    );
}

#[test]
fn powershell_announces_itself_and_keeps_condrs_variable_from_its_commands() {
    for program in POWERSHELLS {
        let Some(shell) = integrated_powershell(program, &format!("ready-{program}")) else {
            continue;
        };
        let runtime = &shell.runtime;
        wait_until("never ready", runtime, || {
            runtime.launch_probe().readiness()
                == ShellReadiness::Ready(program.trim_end_matches(".exe").to_owned())
        });
        assert!(runtime.launch_probe().commands_ended().2, "{program}");
        runtime
            .write(b"\"i=[$env:CONDR_POWERSHELL_INTEGRATION]\"\r".to_vec())
            .unwrap();
        wait_for(runtime, "i=[]");
    }
}

/// After an OSC it does not know, the console behind ConPTY asks the terminal where the
/// cursor is, and an answer that comes late puts the cursor back at the prompt's start;
/// PowerShell's integration sends none, so only ConPTY's own question at start remains.
/// Its prompt starts a fresh line the console knows of, so what is typed next lands
/// after the prompt.
#[test]
fn powershell_never_has_conpty_ask_where_the_cursor_is() {
    use condr_ghostty_vt::Event;
    use std::io::{Read, Write};
    for program in POWERSHELLS {
        let Some(path) = find_on_path(program) else {
            continue;
        };
        let path = path.display().to_string();
        let root = scratch(&format!("ask-{program}"));
        let integration = install_shell_integration(&root.join("data")).unwrap();
        let mut command = shell_command(&path, &[]);
        command.get_argv_mut().insert(1, "-NoProfile".into());
        command.cwd(&root);
        assert!(apply(&mut command, &path, &[], &integration));
        let size = TerminalSize::new(24, 120);
        let pair = portable_pty::native_pty_system()
            .openpty(size.into())
            .unwrap();
        let mut child = pair.slave.spawn_command(command).unwrap();
        drop(pair.slave);
        let mut reader = pair.master.try_clone_reader().unwrap();
        let mut writer = pair.master.take_writer().unwrap();
        let (sender, chunks) = mpsc::channel();
        thread::spawn(move || {
            let mut bytes = [0; 8192];
            while let Ok(read @ 1..) = reader.read(&mut bytes) {
                if sender.send(bytes[..read].to_vec()).is_err() {
                    break;
                }
            }
        });
        let mut vt = Terminal::new(size).unwrap();
        let (mut asked, mut prompts) = (0, 0);
        let deadline = Instant::now() + Duration::from_secs(20);
        let typed = |vt: &mut Terminal| vt.visible_text(size).contains("> z");
        while !typed(&mut vt) {
            assert!(
                Instant::now() < deadline,
                "{program}: {}",
                vt.visible_text(size)
            );
            let Ok(chunk) = chunks.recv_timeout(Duration::from_millis(20)) else {
                continue;
            };
            asked += chunk.windows(4).filter(|w| w == b"\x1b[6n").count();
            for event in vt.write(&chunk) {
                match event {
                    Event::WritePty(reply) => writer.write_all(&reply).unwrap(),
                    Event::PromptStart => {
                        prompts += 1;
                        // Output with no newline of its own, then a key at the next prompt.
                        let line: &[u8] = match prompts {
                            1 => b"[Console]::Write('abc')\r",
                            2 => b"z",
                            _ => b"",
                        };
                        writer.write_all(line).unwrap();
                    }
                    _ => {}
                }
            }
        }
        let _ = child.kill();
        let text = vt.visible_text(size);
        assert!(asked <= 1, "{program}: ConPTY asked {asked} times");
        assert!(
            text.lines().any(|line| line.trim_end() == "abc"),
            "{program}: the prompt starts its own line\n{text}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[test]
fn git_bash_reads_the_users_bashrc_and_announces_itself() {
    let Some(shell) = integrated_bash("ready-bash") else {
        return;
    };
    let runtime = &shell.runtime;
    // Waited for: a bash slower to start than the announcement's grace is ready by the
    // process probe first.
    wait_until("never announced", runtime, || {
        runtime.notices.lock().unwrap().shell_announced
    });
    wait_until("never ready", runtime, || {
        runtime.launch_probe().readiness() == ShellReadiness::Ready("bash".into())
    });
    wait_for(runtime, "user$");
    runtime
        .write(b"echo \"r=$FROM_BASHRC s=$SEEN m=$(declare -F __condr_prompt_mark)\"\r".to_vec())
        .unwrap();
    wait_for(runtime, "r=rc s=unset m=__condr_prompt_mark");
}

/// Only the bash of Git for Windows and MSYS2 gets Condr's rc file: WSL's would skip the
/// person's `~/.bashrc` looking for it.
#[test]
fn only_msys_bash_starts_with_condrs_rc_file() {
    let root = scratch("msys-layout");
    for file in [
        r"usr\bin\bash.exe",
        r"usr\bin\msys-2.0.dll",
        r"bin\bash.exe",
    ] {
        let path = root.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "").unwrap();
    }
    let wsl = scratch("wsl-layout");
    std::fs::write(wsl.join("bash.exe"), "").unwrap();
    let integration = install_shell_integration(&root.join("data")).unwrap();
    for (program, msys) in [
        (root.join(r"usr\bin\bash.exe"), true),
        (root.join(r"bin\bash.exe"), true),
        (wsl.join("bash.exe"), false),
    ] {
        let program = program.display().to_string();
        let mut command = shell_command(&program, &[]);
        assert_eq!(
            apply(&mut command, &program, &[], &integration),
            msys,
            "{program}"
        );
        assert_eq!(command.get_argv().len() > 1, msys, "{program}");
    }
    let _ = std::fs::remove_dir_all(root);
    let _ = std::fs::remove_dir_all(wsl);
}

/// A failure reports its exit code and success 0; in PowerShell a native program's code,
/// and a cmdlet's 1 whatever `$LASTEXITCODE` still holds.
#[test]
fn each_command_ends_with_its_exit_code() {
    let powershell = [
        ("cmd /c exit 3", 3),
        (r"Get-Item C:\condr-missing-item", 1),
        ("$null = 1", 0),
    ];
    let bash = [("(exit 3)", 3), ("true", 0)];
    for shell in shells("exit") {
        let runtime = &shell.runtime;
        wait_for(runtime, shell.prompt);
        let (lines, sleep): (&[_], _) = if shell.prompt == "PS " {
            (&powershell, "Start-Sleep -Milliseconds 500")
        } else {
            (&bash, "sleep 0.5")
        };
        for (line, code) in lines {
            runtime
                .write(format!("{sleep}; {line}\r").into_bytes())
                .unwrap();
            wait_until(&format!("{line} never started"), runtime, || {
                runtime.notices.lock().unwrap().command.is_some()
            });
            // Long enough to report, as `notices` tests age one.
            if let Some(command) = runtime.notices.lock().unwrap().command.as_mut() {
                command.started = Instant::now().checked_sub(LONG_COMMAND).unwrap();
            }
            wait_until(&format!("{line} never ended"), runtime, || {
                !runtime.notices.lock().unwrap().finished_commands.is_empty()
            });
            let finished = std::mem::take(&mut runtime.notices.lock().unwrap().finished_commands);
            assert_eq!(finished.len(), 1, "{line}");
            assert_eq!(finished[0].exit_code, Some(*code), "{line}");
        }
    }
}

/// The prompt sets the bar back whatever the last command left, and Ctrl+Up and
/// Ctrl+Down move the viewport by prompts.
#[test]
fn prompts_set_the_cursor_and_can_be_jumped_between() {
    for shell in shells("jump") {
        let runtime = &shell.runtime;
        wait_for(runtime, shell.prompt);
        runtime.write(shell.set_block.as_bytes().to_vec()).unwrap();
        wait_for_prompt_after(&shell, "shaped-ok");
        wait_until("the prompt kept the block", runtime, || {
            runtime
                .view()
                .cursor
                .is_some_and(|cursor| cursor.shape == TerminalCursorShape::Beam && cursor.blinking)
        });
        for round in ["first-done", "second-done"] {
            runtime
                .write((shell.print_lines)(round).into_bytes())
                .unwrap();
            wait_for_prompt_after(&shell, round);
        }
        let key = |key| TerminalCommand::Key {
            key,
            modifiers: TerminalModifiers {
                control: true,
                ..TerminalModifiers::default()
            },
            kind: TerminalKeyEventKind::Press,
        };
        runtime.execute(key(TerminalKey::Up)).unwrap();
        let up = runtime.view().display_offset;
        assert!(up > 0, "{}: Ctrl+Up left the bottom", shell.prompt);
        runtime.execute(key(TerminalKey::Up)).unwrap();
        assert!(runtime.view().display_offset > up, "one more up");
        runtime.execute(key(TerminalKey::Down)).unwrap();
        assert_eq!(runtime.view().display_offset, up, "and back");
    }
}

/// Git Bash reports an MSYS path; the shell's own directory still reaches the Server.
#[test]
fn git_bash_directory_is_known() {
    let Some(shell) = integrated_bash("cwd-bash") else {
        return;
    };
    let runtime = &shell.runtime;
    wait_for(runtime, "user$");
    runtime.write(b"cd /c/Windows\r".to_vec()).unwrap();
    wait_until("the directory stayed", runtime, || {
        runtime
            .cwd_probe()
            .cwd()
            .is_some_and(|cwd| cwd.as_os_str().eq_ignore_ascii_case(r"C:\Windows"))
    });
}

/// ADR 0109: Cmder's `cmd /k init.bat`, in a directory with a space, which `cmd` only finds
/// with its quotes kept.
#[test]
fn cmd_runs_the_script_its_arguments_name() {
    let root = scratch("cmd-arguments");
    let directory = root.join("a b");
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join("init.bat"), "@echo init-%~1-ran\r\n").unwrap();
    let shell = format!("cmd /k \"{}\"", directory.join("init.bat").display());
    let runtime =
        TerminalRuntime::spawn_shell(&root, TerminalSize::new(24, 120), Some(&shell), None)
            .unwrap();
    wait_for(&runtime, "init--ran");
    drop(runtime);
    let _ = std::fs::remove_dir_all(root);
}
