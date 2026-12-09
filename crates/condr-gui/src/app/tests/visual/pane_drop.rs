use super::*;
use crate::app::pane_drop::shell_path_text;
use crate::app::transfers::TransferState;
use gpui_kit::{ExternalPaths, FileDropEvent};

/// The text each `Paste` sent to `pane_id` carried, oldest first.
fn pastes(received: &std::sync::mpsc::Receiver<ClientMessage>, pane_id: PaneId) -> Vec<String> {
    received
        .try_iter()
        .filter_map(|message| match message {
            ClientMessage::Terminal {
                pane_id: target,
                command: TerminalCommand::Paste(text),
                ..
            } if target == pane_id => Some(text),
            _ => None,
        })
        .collect()
}

/// Sends the GUI's messages to the returned receiver instead of the Server.
fn capture_outgoing(
    window: &mut VisualTestContext,
    view: &Entity<Condr>,
) -> std::sync::mpsc::Receiver<ClientMessage> {
    let (outgoing, received) = std::sync::mpsc::channel();
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.connection_mut(1).unwrap().io = Some(ClientIo {
                outgoing,
                _incoming_task: Task::ready(()),
            });
        });
    });
    received
}

/// On a local Pane, files from the system's file manager go in as their own paths, quoted
/// where a shell would split them, and a Files row dragged there as the entry's path on the
/// Device, both through GPUI's own drag and drop (ADR 0096).
#[test]
fn local_panes_take_dropped_files_and_dragged_rows_as_paths() {
    let _serial_guard = acquire_visual_test_lock();
    let directory = TestDirectory::new("pane-drop");
    let workspace_root = directory.0.join("workspace");
    std::fs::create_dir_all(workspace_root.join("docs")).unwrap();
    std::fs::write(workspace_root.join("README.md"), "# Drop\n").unwrap();
    let outside = directory.0.join("My Notes.md");
    std::fs::write(&outside, "notes").unwrap();
    let mut session = Session::new();
    let workspace_id = session.create_workspace(workspace_root.clone()).unwrap();
    let snapshot_path = directory.0.join("session.snapshot");
    std::fs::write(&snapshot_path, session.snapshot().to_bytes().unwrap()).unwrap();
    let endpoint = Endpoint::local(directory.0.join("server.sock"));
    let server = start_server_with_config(
        ServerConfig::ephemeral(endpoint.as_local_path().unwrap())
            .with_snapshot_path(snapshot_path),
    );
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr_with(&mut cx, server, endpoint);
    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.select_workspace(1, workspace_id, window, cx);
            this.toggle_right_sidebar(cx);
        });
    });
    settle_sidebars(window, &view);
    assert!(
        wait_until(window, |window| {
            window.update(|window, cx| _ = window.draw(cx));
            window.debug_bounds("file-README.md").is_some()
                && window.read(|app| view.read(app).terminal_input.target.is_some())
        }),
        "the Workspace's Pane and its Files view show"
    );
    let pane_id = window.read(|app| view.read(app).terminal_input.target.unwrap().1);
    let root = window.read(|app| {
        view.read(app)
            .active_session()
            .unwrap()
            .workspace(workspace_id)
            .unwrap()
            .root_directory()
            .to_path_buf()
    });
    let received = capture_outgoing(window, &view);
    let body = window
        .debug_bounds(terminal_selector(pane_id))
        .expect("the Pane renders");
    let over = body.center();

    // From the file manager: a drop is Entered, then Pending as it moves, then Submit.
    let readme = root.join("README.md");
    let paths = ExternalPaths(vec![outside.clone(), readme.clone()].into());
    window.simulate_event(FileDropEvent::Entered {
        position: over,
        paths,
    });
    window.simulate_event(FileDropEvent::Pending { position: over });
    window.update(|window, cx| _ = window.draw(cx));
    window.simulate_event(FileDropEvent::Submit { position: over });
    window.run_until_parked();
    assert_eq!(
        pastes(&received, pane_id),
        vec![format!(
            "{}{}",
            shell_path_text(&outside.to_string_lossy()),
            shell_path_text(&readme.to_string_lossy())
        )]
    );

    // From the Files view: the first move starts the drag, the next reaches the Pane.
    let row = window.debug_bounds("file-dir-docs").unwrap();
    window.simulate_mouse_down(row.center(), MouseButton::Left, Modifiers::default());
    window.simulate_mouse_move(over, MouseButton::Left, Modifiers::default());
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    window.simulate_mouse_move(over, MouseButton::Left, Modifiers::default());
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    window.simulate_mouse_up(over, MouseButton::Left, Modifiers::default());
    window.run_until_parked();
    assert_eq!(
        pastes(&received, pane_id),
        vec![shell_path_text(&root.join("docs").to_string_lossy())]
    );
}

/// On a TCP Device's Pane, dropped files are uploaded into the Workspace's drops directory,
/// which keeps itself out of Git, a taken name moves on to a numbered one, a folder is
/// refused, and the paths go into the Pane in one paste once every file is there.
#[test]
fn files_dropped_on_a_remote_pane_land_in_its_drops_directory_then_go_in() {
    let _serial_guard = acquire_visual_test_lock();
    let directory = TestDirectory::new("remote-drop");
    let workspace_root = directory.0.join("workspace");
    let local = directory.0.join("local");
    std::fs::create_dir_all(&workspace_root).unwrap();
    std::fs::create_dir_all(local.join("assets")).unwrap();
    let shot: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
    std::fs::write(local.join("Screenshot 1.png"), &shot).unwrap();
    std::fs::write(local.join("notes.txt"), "notes").unwrap();

    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (server, endpoint) = start_tcp_server();
    let mut admin = ClientConnection::connect_overview(&endpoint, "admin").unwrap();
    let condr_core::protocol::LayoutResult::WorkspaceCreated { workspace_id, .. } = admin
        .layout(LayoutCommand::CreateWorkspace {
            root_directory: workspace_root.clone(),
            name: None,
        })
        .unwrap()
        .unwrap()
    else {
        panic!("expected a Workspace");
    };
    let (view, window, _server) = connected_condr_with(&mut cx, server, endpoint);
    assert!(wait_until(window, |window| {
        window.read(|app| {
            view.read(app)
                .active_session()
                .is_some_and(|session| session.workspace(workspace_id).is_some())
        })
    }));
    let (pane_id, root) = window.read(|app| {
        let workspace = view
            .read(app)
            .active_session()
            .unwrap()
            .workspace(workspace_id)
            .unwrap();
        (
            workspace.tabs()[0].panes()[0].id(),
            workspace.root_directory().to_path_buf(),
        )
    });
    // The paste goes to the captured channel; the uploads ride the Stream connection.
    let received = capture_outgoing(window, &view);
    let drop = |window: &mut VisualTestContext, paths: Vec<std::path::PathBuf>| {
        window.update(|_, cx| {
            view.update(cx, |this, cx| {
                this.drop_files_on_pane(1, pane_id, paths, cx)
            })
        });
        assert!(
            wait_until(window, |window| {
                window.read(|app| {
                    view.read(app)
                        .transfer_states(1)
                        .iter()
                        .all(|state| *state == TransferState::Done)
                })
            }),
            "the drops did not finish: {:?}",
            window.read(|app| view.read(app).transfer_states(1))
        );
        window.run_until_parked();
    };

    drop(
        window,
        vec![
            local.join("Screenshot 1.png"),
            local.join("assets"),
            local.join("notes.txt"),
        ],
    );
    assert_eq!(
        window.read(|app| view.read(app).transfer_states(1)).len(),
        2,
        "the folder is refused, not sent"
    );
    assert!(
        window
            .read(|app| view.read(app).last_error.clone())
            .is_some_and(|error| error.contains("“assets” is a folder")),
        "the folder's refusal is said"
    );
    let drops = workspace_root.join(".condr/drops");
    assert_eq!(std::fs::read(drops.join("Screenshot 1.png")).unwrap(), shot);
    assert_eq!(
        std::fs::read_to_string(drops.join(".gitignore")).unwrap(),
        "*\n"
    );
    let landed = root.join(".condr").join("drops");
    assert_eq!(
        pastes(&received, pane_id),
        vec![format!(
            "{}{}",
            shell_path_text(&landed.join("Screenshot 1.png").to_string_lossy()),
            shell_path_text(&landed.join("notes.txt").to_string_lossy())
        )]
    );

    drop(window, vec![local.join("notes.txt")]);
    assert_eq!(
        std::fs::read_to_string(drops.join("notes-2.txt")).unwrap(),
        "notes"
    );
    assert_eq!(
        pastes(&received, pane_id),
        vec![shell_path_text(
            &landed.join("notes-2.txt").to_string_lossy()
        )]
    );

    // A connection resyncing when the last file lands aborts the drop: nothing is typed.
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            this.drop_files_on_pane(1, pane_id, vec![local.join("notes.txt")], cx);
            this.connection_mut(1).unwrap().subscribed = false;
        })
    });
    assert!(wait_until(window, |window| {
        window.read(|app| {
            view.read(app)
                .transfer_states(1)
                .iter()
                .all(|state| *state == TransferState::Done)
        })
    }));
    window.run_until_parked();
    assert!(drops.join("notes-3.txt").exists());
    assert!(pastes(&received, pane_id).is_empty());
    assert_eq!(
        window
            .read(|app| view.read(app).last_error.clone())
            .as_deref(),
        Some("File transfer aborted")
    );
}
