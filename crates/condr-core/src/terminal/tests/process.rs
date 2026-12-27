use super::*;

#[test]
fn cleanup_errors_do_not_hide_the_primary_shutdown_failure() {
    let error = combine_cleanup_results::<()>(
        Err(io::Error::other("process cleanup failed")),
        Err(io::Error::other("I/O cleanup failed")),
        "stop terminal I/O",
    )
    .unwrap_err();

    let message = error.to_string();
    assert!(message.contains("process cleanup failed"), "{message}");
    assert!(message.contains("I/O cleanup failed"), "{message}");
}

#[cfg(unix)]
#[test]
fn unix_pty_probe_uses_the_child_as_the_expected_session_leader() {
    let probe = ProcessProbe::new(Some(12_345));
    assert_eq!(probe.session_id, Some(12_345));
}

#[cfg(unix)]
#[test]
fn process_exit_checks_reject_a_reused_pid_identity() {
    let system = System::new_all();
    let pid = Pid::from_u32(std::process::id());
    let started_at = system.process(pid).unwrap().start_time();
    assert!(!process_tree_exited(
        &system,
        &[OwnedProcess { pid, started_at }],
        None,
        false,
        false
    ));
    assert!(process_tree_exited(
        &system,
        &[OwnedProcess {
            pid,
            started_at: started_at.saturating_add(1),
        }],
        None,
        false,
        false
    ));
}

#[cfg(unix)]
#[test]
fn process_refresh_keeps_retained_identity_after_shell_disappears() {
    let system = System::new_all();
    let pid = Pid::from_u32(std::process::id());
    let identity = OwnedProcess {
        pid,
        started_at: system.process(pid).unwrap().start_time(),
    };
    let mut owned = vec![identity];

    let system = refresh_owned_processes(&ProcessProbe::new(None), &mut owned, false);

    assert_eq!(owned, [identity]);
    assert!(!process_tree_exited(&system, &owned, None, false, false));
}

#[test]
fn cwd_probe_rejects_a_reused_shell_pid_identity() {
    let probe = ProcessProbe::new(Some(std::process::id()));
    let started_at = probe
        .shell_started_at
        .expect("the current process has a birth identity");
    assert!(probe.cwd().is_some());

    let reused = ProcessProbe {
        shell_started_at: Some(started_at.wrapping_add(1)),
        ..probe
    };
    assert_eq!(reused.cwd(), None);
}

#[test]
fn cwd_probe_keeps_the_last_successful_observation_when_sources_disappear() {
    let directory = std::env::temp_dir().join(format!(
        "condr-terminal-cwd-cache-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    let initial = directory.join("initial");
    let observed = directory.join("observed");
    std::fs::create_dir_all(&initial).unwrap();
    std::fs::create_dir_all(&observed).unwrap();
    let reported = Arc::new(Mutex::new(ReportedCwd {
        cwd: Some(observed.clone()),
        generation: 7,
    }));
    let probe = TerminalCwdProbe {
        #[cfg(unix)]
        master: None,
        process: ProcessProbe::new(None),
        last_known_cwd: Arc::new(Mutex::new(Some(initial))),
        reported_cwd: Arc::clone(&reported),
    };

    assert_eq!(probe.observe(), (Some(observed.clone()), 7));
    reported.lock().unwrap().cwd = None;
    assert_eq!(probe.observe(), (Some(observed), 7));

    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn windows_agent_selection_requires_one_candidate_to_own_the_tree() {
    let is_ancestor = |ancestor, mut descendant| {
        while ancestor != descendant {
            descendant = match descendant {
                3 => 2,
                2 => 1,
                _ => return false,
            };
        }
        true
    };
    assert_eq!(
        root_agent(
            &[(2, AgentKind::Claude), (3, AgentKind::Codex)],
            is_ancestor
        ),
        Some(AgentKind::Claude)
    );
    assert_eq!(
        root_agent(
            &[(2, AgentKind::Claude), (4, AgentKind::Codex)],
            is_ancestor
        ),
        None
    );
}

#[test]
fn an_orphan_older_than_a_reused_parent_pid_is_not_a_descendant() {
    // pid -> (parent, started at): 1 is the shell, 2 and 4 its tree; 3 is an orphan whose
    // dead parent's PID the shell now carries.
    let table = std::collections::HashMap::from([
        (1, (None, 100)),
        (2, (Some(1), 100)),
        (3, (Some(1), 90)),
        (4, (Some(2), 105)),
        (5, (Some(3), 95)),
    ]);
    let process = |pid| table.get(&pid).copied();
    assert_eq!(descendant_depth_by(1, 1, process), Some(0));
    assert_eq!(descendant_depth_by(4, 1, process), Some(2));
    assert_eq!(descendant_depth_by(3, 1, process), None);
    assert_eq!(descendant_depth_by(5, 1, process), None);
}

/// A Pane's process is there before its shell is: until `exec` it still runs this program,
/// which is a shell still starting and not one Condr cannot type into.
#[cfg(unix)]
#[test]
fn a_shell_not_yet_executed_is_still_starting() {
    let runtime =
        TerminalRuntime::spawn(CommandBuilder::new("/bin/sh"), TerminalSize::new(5, 20)).unwrap();
    let mut before_exec = runtime.launch_probe();
    before_exec.process = ProcessProbe::new(Some(std::process::id()));
    assert_eq!(before_exec.readiness(), ShellReadiness::Starting);

    let deadline = Instant::now() + Duration::from_secs(10);
    while !runtime.launch_probe().is_ready() {
        assert!(Instant::now() < deadline, "/bin/sh never became ready");
        thread::sleep(Duration::from_millis(20));
    }
}

/// A shell that runs an agent, which has started a command, and beside it three of the
/// person's own, one of them in a session of its own and one below a fork of the shell.
#[cfg(unix)]
#[test]
fn a_whole_terminal_ends_with_what_left_its_session_and_names_it_before() {
    let directory = std::env::temp_dir().join(format!("condr-whole-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    // Below the Agent, the server its other terminals share, with a command of theirs.
    let claude = r#"perl -MPOSIX -e 'setsid; exec @ARGV' sleep 61 &
perl -MPOSIX -e 'setsid; open F, ">shared.new"; print F $$; close F; rename "shared.new", "shared";
    exec {"/bin/sh"} "codex", "-c", "sleep 62; :", "app-server", "--listen"' &
# To the end of its input, which is what a terminal's writer leaves with.
cat > /dev/null
"#;
    std::fs::write(directory.join("claude"), claude).unwrap();
    let mut command = CommandBuilder::new("/bin/sh");
    command.args([
        "-c",
        "perl -MPOSIX -e 'setsid; exec @ARGV' tail -f /dev/null & cat /dev/zero >/dev/null & (sleep 63; :) & sh ./claude; :",
    ]);
    command.cwd(&directory);
    let mut runtime = TerminalRuntime::spawn(command, TerminalSize::new(5, 20)).unwrap();
    let probe = runtime.launch_probe();
    let deadline = Instant::now() + Duration::from_secs(10);
    let running = || {
        let mut owned = Vec::new();
        refresh_owned_processes(&probe.process, &mut owned, true);
        owned
    };
    let besides_claude = || probe.shell_runs(Some(AgentKind::Claude));
    let expected = ShellRuns {
        directory: Some(directory.canonicalize().unwrap()),
        others: vec!["cat".into(), "sleep".into(), "tail".into()],
    };
    let shared = || {
        let pid = std::fs::read_to_string(directory.join("shared")).ok()?;
        let pid = pid.parse::<u32>().unwrap();
        let ours = running().iter().any(|process| process.pid.as_u32() == pid);
        (!ours).then_some(UnixPid::from_raw(pid.cast_signed()))
    };
    while besides_claude().as_ref() != Some(&expected) || running().len() < 8 || shared().is_none()
    {
        assert!(Instant::now() < deadline, "{:?}", besides_claude());
        thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(probe.shell_runs(Some(AgentKind::Codex)), None);
    let all = probe.shell_runs(None).unwrap().others;
    assert!(all.contains(&"sleep".into()), "{all:?}");

    let shared = shared().unwrap();
    let all = running();
    runtime.end_whole().unwrap();
    let table = process_table();
    assert!(!all.iter().any(|process| runs(&table, *process)));
    nix::sys::signal::killpg(shared, nix::sys::signal::Signal::SIGKILL).expect("it goes on");
    std::fs::remove_dir_all(directory).unwrap();
}

/// Windows itself says it with one.
#[test]
fn a_processes_directory_ends_without_a_separator() {
    let directory = process_cwd(Pid::from_u32(std::process::id())).unwrap();
    let own = std::env::current_dir().unwrap();
    assert_eq!(directory.as_os_str(), own.as_os_str());
}
