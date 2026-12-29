mod common;

use std::path::{Path, PathBuf};

use common::*;

use relative_path::RelativePathBuf;

use condr_core::{
    PaneDirection, PaneLayout, Session, SessionSnapshot, SnapshotError, SplitDirection, Viewer,
    ViewerKind, WorkspaceId,
};

#[test]
fn creating_workspace_commits_a_complete_initial_tree() {
    let mut session = Session::new();
    assert!(session.is_empty());

    let root_directory = PathBuf::from("projects/condr");
    let workspace_id = session
        .create_workspace(root_directory.clone())
        .expect("Workspace capacity");

    assert!(!session.is_empty());
    assert_eq!(session.workspaces().len(), 1);

    let workspace = session.workspaces().first().expect("workspace is active");
    assert_eq!(workspace.id(), workspace_id);
    assert_eq!(workspace.name(), "condr");
    assert_eq!(workspace.root_directory(), root_directory.as_path());
    assert_eq!(workspace.tabs().len(), 1);

    let tab = workspace.tabs().first().unwrap();
    assert_eq!(tab.name(), "");
    assert_eq!(tab.panes().len(), 1);

    let pane = tab.focused_pane().unwrap();
    assert_eq!(pane.cwd(), Some(root_directory.as_path()));
}

#[test]
fn new_tab_follows_focused_pane_cwd_without_changing_workspace_root() {
    let mut session = Session::new();
    let root_directory = PathBuf::from("projects/condr");
    let workspace_id = session
        .create_workspace(root_directory.clone())
        .expect("Workspace capacity");
    let first_pane_id = session.workspaces()[0].tabs()[0]
        .focused_pane()
        .unwrap()
        .id();
    let pane_cwd = PathBuf::from("projects/condr/crates/condr-core");

    assert!(session.set_pane_cwd(first_pane_id, Some(pane_cwd.clone())));
    let tab_id = session
        .create_tab(workspace_id, Some(first_pane_id))
        .expect("workspace exists");

    let workspace = session.workspaces().first().expect("workspace exists");
    assert_eq!(workspace.root_directory(), root_directory.as_path());
    assert_eq!(workspace.tabs()[1].id(), tab_id);
    assert_eq!(workspace.tabs()[1].name(), "");
    assert_eq!(
        workspace.tab(tab_id).unwrap().focused_pane().unwrap().cwd(),
        Some(pane_cwd.as_path())
    );
}

#[test]
fn splitting_a_pane_records_layout_cwd_and_focus_history() {
    let mut session = Session::new();
    session
        .create_workspace(PathBuf::from("projects/condr"))
        .expect("Workspace capacity");
    let first_pane_id = session.workspaces()[0].tabs()[0]
        .focused_pane()
        .unwrap()
        .id();
    let pane_cwd = PathBuf::from("projects/condr/crates/condr");
    session.set_pane_cwd(first_pane_id, Some(pane_cwd.clone()));

    let second_pane_id = session
        .split_pane(first_pane_id, SplitDirection::Horizontal, 0.75)
        .expect("pane exists");

    let tab = &session.workspaces()[0].tabs()[0];
    assert_eq!(tab.panes().len(), 2);
    assert_eq!(tab.focused_pane().unwrap().id(), second_pane_id);
    assert_eq!(tab.focus_history(), &[first_pane_id]);
    assert_eq!(tab.focused_pane().unwrap().cwd(), Some(pane_cwd.as_path()));
    match tab.layout().unwrap() {
        PaneLayout::Split {
            direction,
            ratio,
            first,
            second,
        } => {
            assert_eq!(*direction, SplitDirection::Horizontal);
            assert_eq!(*ratio, 0.75);
            assert_eq!(**first, PaneLayout::Pane(first_pane_id));
            assert_eq!(**second, PaneLayout::Pane(second_pane_id));
        }
        PaneLayout::Pane(_) => panic!("split creates a split node"),
    }
}

#[test]
fn closing_panes_uses_focus_history_and_cascades_to_an_empty_session() {
    let mut session = Session::new();
    let workspace_id = session
        .create_workspace(PathBuf::from("projects/condr"))
        .expect("Workspace capacity");
    let tab_id = session.workspaces()[0].tabs()[0].id();
    let first_pane_id = session.workspaces()[0].tabs()[0]
        .focused_pane()
        .unwrap()
        .id();
    let second_pane_id = session
        .split_pane(first_pane_id, SplitDirection::Horizontal, 0.5)
        .expect("pane exists");
    assert!(session.focus_pane(first_pane_id));
    let third_pane_id = session
        .split_pane(first_pane_id, SplitDirection::Vertical, 0.5)
        .expect("pane exists");

    let closed = session.close_pane(third_pane_id).expect("pane exists");
    assert_eq!(closed.panes(), &[third_pane_id]);
    assert!(closed.tabs().is_empty());
    assert!(closed.workspaces().is_empty());
    assert_eq!(
        session.workspaces()[0].tabs()[0]
            .focused_pane()
            .unwrap()
            .id(),
        first_pane_id
    );

    session.close_pane(first_pane_id).expect("pane exists");
    assert_eq!(
        session.workspaces()[0].tabs()[0]
            .focused_pane()
            .unwrap()
            .id(),
        second_pane_id
    );

    let closed = session.close_pane(second_pane_id).expect("pane exists");
    assert_eq!(closed.panes(), &[second_pane_id]);
    assert_eq!(closed.tabs(), &[tab_id]);
    assert_eq!(closed.workspaces(), &[workspace_id]);
    assert!(session.is_empty());
}

#[test]
fn reordering_workspaces_and_tabs_keeps_their_identities() {
    let mut session = Session::new();
    let first_workspace_id = session
        .create_workspace(PathBuf::from("projects/first"))
        .expect("Workspace capacity");
    let second_workspace_id = session
        .create_workspace(PathBuf::from("projects/second"))
        .expect("Workspace capacity");
    let first_tab_id = session.workspace(second_workspace_id).unwrap().tabs()[0].id();
    let second_tab_id = session
        .create_tab(second_workspace_id, None)
        .expect("workspace exists");

    assert!(session.move_workspace(second_workspace_id, 0, None));
    assert!(session.move_tab(second_tab_id, 0));

    assert_eq!(
        session
            .workspaces()
            .iter()
            .map(|workspace| workspace.id())
            .collect::<Vec<_>>(),
        [second_workspace_id, first_workspace_id]
    );
    let workspace = session.workspaces().first().expect("workspace remains");
    assert_eq!(
        workspace
            .tabs()
            .iter()
            .map(|tab| tab.id())
            .collect::<Vec<_>>(),
        [second_tab_id, first_tab_id]
    );
}

#[test]
fn pinned_workspaces_come_first_and_keep_their_own_order() {
    let mut session = Session::new();
    let ids = ["a", "b", "c", "d"].map(|name| {
        session
            .create_workspace(PathBuf::from(format!("projects/{name}")))
            .expect("Workspace capacity")
    });
    let [a, b, c, d] = ids;
    let order = |session: &Session| -> Vec<WorkspaceId> {
        session.workspaces().iter().map(|w| w.id()).collect()
    };

    // Pinning puts each last among the pinned.
    assert!(session.pin_workspace(c, true));
    assert!(session.pin_workspace(a, true));
    assert_eq!(order(&session), [c, a, b, d]);
    assert!(session.workspace(c).unwrap().pinned());

    // A move stays within its part of the list.
    assert!(session.move_workspace(d, 0, None));
    assert_eq!(order(&session), [c, a, d, b]);
    assert!(session.move_workspace(c, 3, None));
    assert_eq!(order(&session), [a, c, d, b]);

    // A drag across the edge pins or unpins it where it lands.
    assert!(session.move_workspace(b, 1, Some(true)));
    assert_eq!(order(&session), [a, b, c, d]);
    assert!(session.move_workspace(a, 2, Some(false)));
    assert_eq!(order(&session), [b, c, a, d]);
    assert!(!session.workspace(a).unwrap().pinned());

    // Unpinning puts it first among the rest; pinning what is pinned changes nothing.
    assert!(session.pin_workspace(b, false));
    assert_eq!(order(&session), [c, b, a, d]);
    assert!(session.pin_workspace(c, true));
    assert_eq!(order(&session), [c, b, a, d]);

    let pane = session.workspace(d).unwrap().tabs()[0].panes()[0].id();
    assert!(session.pin_pane(pane, true));
    assert!(session.rename_pane(pane, " review "));
    let restored = Session::restore(
        SessionSnapshot::from_bytes(&session.snapshot().to_bytes().unwrap()).unwrap(),
    )
    .expect("snapshot is valid");
    assert_eq!(order(&restored), [c, b, a, d]);
    assert!(restored.workspace(c).unwrap().pinned());
    assert!(restored.pane(pane).unwrap().pinned());
    assert!(!session.pin_workspace(WorkspaceId::from_u64(u64::MAX), true));

    // A Pane's name outlives a restart as its pin does, until it is cleared (ADR 0118).
    assert_eq!(restored.pane(pane).unwrap().name(), Some("review"));
    assert!(session.rename_pane(pane, " "));
    assert_eq!(session.pane(pane).unwrap().name(), None);
    assert!(!session.rename_pane(condr_core::PaneId::from_u64(u64::MAX), "review"));
}

#[test]
fn snapshot_round_trip_preserves_structural_domain_state() {
    let mut session = Session::new();
    let root_directory = PathBuf::from("projects/condr");
    let first_workspace_id = session
        .create_workspace(root_directory.clone())
        .expect("Workspace capacity");
    let first_tab_id = session.workspaces()[0].tabs()[0].id();
    let second_tab_id = session
        .create_tab(first_workspace_id, None)
        .expect("workspace exists");
    assert!(session.rename_workspace(first_workspace_id, "Condr Core"));
    assert!(session.rename_tab(first_tab_id, "Overview"));
    assert!(session.rename_tab(second_tab_id, "Runtime"));
    assert!(session.move_tab(second_tab_id, 0));
    let second_tab_root = session
        .tab(second_tab_id)
        .unwrap()
        .focused_pane()
        .unwrap()
        .id();
    let pane_cwd = PathBuf::from("projects/condr/crates/condr-core");
    session.set_pane_cwd(second_tab_root, Some(pane_cwd.clone()));
    let split_pane_id = session
        .split_pane(second_tab_root, SplitDirection::Vertical, 0.65)
        .expect("pane exists");
    session.focus_pane(second_tab_root);

    let second_workspace_id = session
        .create_workspace(PathBuf::from("projects/other"))
        .expect("Workspace capacity");
    assert!(session.rename_workspace(second_workspace_id, "Managed Worktree"));
    assert!(session.associate_worktree(
        second_workspace_id,
        first_workspace_id,
        root_directory.clone(),
        true,
        None,
    ));
    session.move_workspace(second_workspace_id, 0, None);

    let snapshot = session.snapshot();
    let bytes = snapshot.to_bytes().expect("snapshot encodes");
    let decoded = SessionSnapshot::from_bytes(&bytes).expect("snapshot decodes");
    let restored = Session::restore(decoded).expect("snapshot is valid");

    assert_eq!(restored.workspaces()[0].tabs()[0].name(), "");
    assert_eq!(
        restored
            .workspaces()
            .iter()
            .map(|workspace| workspace.id())
            .collect::<Vec<_>>(),
        [second_workspace_id, first_workspace_id]
    );

    let workspace = restored
        .workspace(first_workspace_id)
        .expect("first workspace restores");
    assert_eq!(workspace.name(), "Condr Core");
    assert_eq!(workspace.root_directory(), root_directory.as_path());
    assert_eq!(
        workspace
            .tabs()
            .iter()
            .map(|tab| tab.id())
            .collect::<Vec<_>>(),
        [second_tab_id, first_tab_id]
    );
    let tab = workspace.tabs().first().unwrap();
    assert_eq!(tab.id(), second_tab_id);
    assert_eq!(tab.name(), "Runtime");
    assert_eq!(tab.focused_pane().unwrap().id(), second_tab_root);
    assert_eq!(tab.focus_history(), &[split_pane_id]);
    assert_eq!(tab.focused_pane().unwrap().cwd(), Some(pane_cwd.as_path()));
    match tab.layout().unwrap() {
        PaneLayout::Split {
            direction,
            ratio,
            first,
            second,
        } => {
            assert_eq!(*direction, SplitDirection::Vertical);
            assert_eq!(*ratio, 0.65);
            assert_eq!(**first, PaneLayout::Pane(second_tab_root));
            assert_eq!(**second, PaneLayout::Pane(split_pane_id));
        }
        PaneLayout::Pane(_) => panic!("split layout restores"),
    }
    let worktree = restored
        .workspace(second_workspace_id)
        .and_then(|workspace| workspace.worktree())
        .expect("managed worktree association restores");
    assert_eq!(worktree.parent_workspace_id(), first_workspace_id);
    assert_eq!(worktree.parent_root_directory(), root_directory.as_path());
    assert!(worktree.is_managed());
    assert_eq!(restored.snapshot(), snapshot);
}

#[test]
fn focusing_a_pane_moves_only_its_tabs_focus() {
    let mut session = Session::new();
    let first_workspace_id = session
        .create_workspace(PathBuf::from("projects/first"))
        .expect("Workspace capacity");
    let first_tab_id = session.workspaces()[0].tabs()[0].id();
    let first_pane_id = session.workspaces()[0].tabs()[0]
        .focused_pane()
        .unwrap()
        .id();
    let second_pane_id = session
        .split_pane(first_pane_id, SplitDirection::Horizontal, 0.5)
        .expect("pane exists");
    let second_tab_id = session
        .create_tab(first_workspace_id, None)
        .expect("workspace exists");
    let before = session.snapshot();

    assert!(session.focus_pane(first_pane_id));
    assert_eq!(
        session
            .tab(first_tab_id)
            .unwrap()
            .focused_pane()
            .unwrap()
            .id(),
        first_pane_id
    );
    assert_ne!(session.snapshot(), before, "focus is Session structure");
    assert_eq!(
        session
            .tab(second_tab_id)
            .unwrap()
            .focused_pane()
            .unwrap()
            .id(),
        session.tab(second_tab_id).unwrap().panes()[0].id(),
        "another Tab's focus is untouched"
    );
    assert!(!session.focus_pane(condr_core::PaneId::from_u64(second_pane_id.as_u64() + 1000)));
}

#[test]
fn closing_tabs_and_workspaces_reports_every_removed_domain_object() {
    let mut session = Session::new();
    let first_workspace_id = session
        .create_workspace(PathBuf::from("projects/first"))
        .expect("Workspace capacity");
    let first_tab_id = session.workspaces()[0].tabs()[0].id();
    let second_tab_id = session
        .create_tab(first_workspace_id, None)
        .expect("workspace exists");
    let second_tab_pane_id = session
        .tab(second_tab_id)
        .unwrap()
        .focused_pane()
        .unwrap()
        .id();
    let second_workspace_id = session
        .create_workspace(PathBuf::from("projects/second"))
        .expect("Workspace capacity");
    let second_workspace_tab_id = session.workspace(second_workspace_id).unwrap().tabs()[0].id();
    let second_workspace_pane_id = session
        .tab(second_workspace_tab_id)
        .unwrap()
        .focused_pane()
        .unwrap()
        .id();

    let closed = session.close_tab(second_tab_id).expect("tab exists");
    assert_eq!(closed.panes(), &[second_tab_pane_id]);
    assert_eq!(closed.tabs(), &[second_tab_id]);
    assert!(closed.workspaces().is_empty());
    assert_eq!(
        session
            .workspace(first_workspace_id)
            .expect("workspace remains")
            .tabs()
            .first()
            .unwrap()
            .id(),
        first_tab_id
    );

    let closed = session
        .close_workspace(second_workspace_id)
        .expect("workspace exists");
    assert_eq!(closed.panes(), &[second_workspace_pane_id]);
    assert_eq!(closed.tabs(), &[second_workspace_tab_id]);
    assert_eq!(closed.workspaces(), &[second_workspace_id]);
    assert_eq!(session.workspaces().len(), 1);
}

#[test]
fn creating_a_tab_inherits_the_named_panes_cwd_or_the_workspace_root() {
    let mut session = Session::new();
    let first_workspace_id = session
        .create_workspace(PathBuf::from("projects/first"))
        .expect("Workspace capacity");
    let first_pane_id = session.workspaces()[0].tabs()[0]
        .focused_pane()
        .unwrap()
        .id();
    assert!(session.set_pane_cwd(first_pane_id, Some(PathBuf::from("projects/first/src"))));
    let second_workspace_id = session
        .create_workspace(PathBuf::from("projects/second"))
        .expect("Workspace capacity");

    let cwd_of = |session: &Session, tab_id| {
        session
            .tab(tab_id)
            .unwrap()
            .focused_pane()
            .unwrap()
            .cwd()
            .unwrap()
            .to_path_buf()
    };
    let from_pane = session
        .create_tab(first_workspace_id, Some(first_pane_id))
        .expect("workspace exists");
    assert_eq!(
        cwd_of(&session, from_pane),
        PathBuf::from("projects/first/src")
    );
    let from_root = session
        .create_tab(first_workspace_id, None)
        .expect("workspace exists");
    assert_eq!(cwd_of(&session, from_root), PathBuf::from("projects/first"));
    // A Pane of another Workspace is not a directory to inherit.
    let foreign = session
        .create_tab(second_workspace_id, Some(first_pane_id))
        .expect("workspace exists");
    assert_eq!(cwd_of(&session, foreign), PathBuf::from("projects/second"));
}

#[test]
fn splitting_a_pane_focuses_the_new_pane() {
    let mut session = Session::new();
    let first_workspace_id = session
        .create_workspace(PathBuf::from("projects/first"))
        .expect("Workspace capacity");
    let first_pane_id = session.workspaces()[0].tabs()[0]
        .focused_pane()
        .unwrap()
        .id();
    session
        .create_workspace(PathBuf::from("projects/second"))
        .expect("Workspace capacity");

    let split_pane_id = session
        .split_pane(first_pane_id, SplitDirection::Horizontal, 0.5)
        .expect("pane exists");

    assert_eq!(session.workspaces()[0].id(), first_workspace_id);
    assert_eq!(
        session.workspaces()[0].tabs()[0]
            .focused_pane()
            .unwrap()
            .id(),
        split_pane_id
    );
}

#[test]
fn unknown_pane_cwd_falls_back_to_the_stable_workspace_root() {
    let mut session = Session::new();
    let root_directory = PathBuf::from("projects/condr");
    let workspace_id = session
        .create_workspace(root_directory.clone())
        .expect("Workspace capacity");
    let first_pane_id = session.workspaces()[0].tabs()[0]
        .focused_pane()
        .unwrap()
        .id();
    session.set_pane_cwd(first_pane_id, None);

    let tab_id = session
        .create_tab(workspace_id, Some(first_pane_id))
        .expect("workspace exists");
    let tab_root = session.tab(tab_id).unwrap().focused_pane().unwrap().id();
    assert_eq!(
        session.tab(tab_id).unwrap().focused_pane().unwrap().cwd(),
        Some(root_directory.as_path())
    );

    session.set_pane_cwd(tab_root, None);
    let split_pane_id = session
        .split_pane(tab_root, SplitDirection::Horizontal, 0.5)
        .expect("pane exists");
    let split_pane = session.pane(split_pane_id).expect("split Pane exists");
    assert_eq!(split_pane.cwd(), Some(root_directory.as_path()));
}

#[test]
fn pane_layout_commands_preserve_focus_and_keep_zoom_runtime_only() {
    let mut session = Session::new();
    session
        .create_workspace(PathBuf::from("projects/condr"))
        .expect("Workspace capacity");
    let first = session.workspaces()[0].tabs()[0]
        .focused_pane()
        .unwrap()
        .id();
    let tab_id = session.workspaces()[0].tabs()[0].id();
    let second = session
        .split_pane(first, SplitDirection::Horizontal, 0.5)
        .unwrap();
    let third = session
        .split_pane(second, SplitDirection::Vertical, 0.5)
        .unwrap();

    assert!(session.focus_pane(first));
    assert!(session.focus_pane_in_direction(first, PaneDirection::Right));
    assert_eq!(
        session.workspaces()[0].tabs()[0]
            .focused_pane()
            .unwrap()
            .id(),
        second
    );
    assert!(session.resize_pane(second, PaneDirection::Left, 0.1));

    // H(first, V(second, third)) -> H(V(first, third), second): move reshapes the tree.
    assert!(!session.move_pane(third, third, PaneDirection::Down));
    assert!(session.move_pane(third, first, PaneDirection::Down));
    let layout = session.tab(tab_id).unwrap().layout().unwrap().clone();
    let PaneLayout::Split {
        direction: SplitDirection::Horizontal,
        first: left,
        second: right,
        ..
    } = layout
    else {
        panic!("expected a horizontal root, got {layout:?}");
    };
    assert_eq!(*right, PaneLayout::Pane(second));
    assert_eq!(
        *left,
        PaneLayout::Split {
            direction: SplitDirection::Vertical,
            ratio: 0.5,
            first: Box::new(PaneLayout::Pane(first)),
            second: Box::new(PaneLayout::Pane(third)),
        }
    );
    // Up places the moved Pane first; the tree goes back to H(first, V(third, second)).
    // The surviving root split keeps the ratio the resize above left it with.
    assert!(session.move_pane(third, second, PaneDirection::Up));
    assert_eq!(
        *session.tab(tab_id).unwrap().layout().unwrap(),
        PaneLayout::Split {
            direction: SplitDirection::Horizontal,
            ratio: 0.4,
            first: Box::new(PaneLayout::Pane(first)),
            second: Box::new(PaneLayout::Split {
                direction: SplitDirection::Vertical,
                ratio: 0.5,
                first: Box::new(PaneLayout::Pane(third)),
                second: Box::new(PaneLayout::Pane(second)),
            }),
        }
    );
    assert!(session.move_pane(third, second, PaneDirection::Down));

    assert!(session.swap_pane(second, PaneDirection::Down));
    assert_eq!(
        session.workspaces()[0].tabs()[0]
            .focused_pane()
            .unwrap()
            .id(),
        second
    );
    // Swapping two arbitrary Panes exchanges their leaves and leaves the splits alone.
    let before = session.tab(tab_id).unwrap().layout().unwrap().clone();
    assert!(!session.swap_panes(first, first));
    assert!(session.swap_panes(first, third));
    assert_ne!(*session.tab(tab_id).unwrap().layout().unwrap(), before);
    assert!(session.swap_panes(third, first));
    assert_eq!(*session.tab(tab_id).unwrap().layout().unwrap(), before);

    assert!(session.toggle_pane_zoom(third));
    let tab = &session.workspaces()[0].tabs()[0];
    assert_eq!(tab.focused_pane().unwrap().id(), third);
    assert_eq!(tab.zoomed_pane_id(), Some(third));

    assert!(session.set_tab_split_ratios(tab_id, &[0.7, 0.3]));
    let restored = Session::restore(session.snapshot()).unwrap();
    assert_eq!(restored.workspaces()[0].tabs()[0].zoomed_pane_id(), None);
}

#[test]
fn snapshot_decode_rejects_trailing_bytes() {
    let mut bytes = Session::new().snapshot().to_bytes().unwrap();
    bytes.extend_from_slice(b"trailing corruption");

    assert!(SessionSnapshot::from_bytes(&bytes).is_err());
}

#[test]
fn snapshot_codec_enforces_the_eight_mebibyte_limit_in_both_directions() {
    const LIMIT: usize = 8 * 1024 * 1024;

    assert!(SessionSnapshot::from_bytes(&vec![0; LIMIT + 1]).is_err());

    let mut session = Session::new();
    session
        .create_workspace(PathBuf::from("projects/condr"))
        .expect("Workspace capacity");
    let pane_id = session.workspaces()[0].tabs()[0]
        .focused_pane()
        .unwrap()
        .id();
    assert!(session.set_pane_cwd(pane_id, Some(PathBuf::from("x".repeat(LIMIT)))));
    assert!(session.snapshot().to_bytes().is_err());
}

#[test]
fn restore_rejects_exhausted_stable_ids() {
    let bytes = encode_session(vec![encoded_workspace(
        u64::MAX - 2,
        vec![encoded_tab(11, vec![12], EncodedLayout::pane(12))],
    )]);
    let snapshot = SessionSnapshot::from_bytes(&bytes).expect("schema decodes");
    assert_eq!(
        Session::restore(snapshot).expect_err("stable ID is exhausted"),
        SnapshotError::Invalid("invalid stable ID")
    );
}

#[test]
fn restore_rejects_invalid_historical_worktree_parent_ids() {
    for parent_workspace_id in [0, u64::MAX / 2 + 1] {
        let mut workspace =
            encoded_workspace(10, vec![encoded_tab(11, vec![12], EncodedLayout::pane(12))]);
        workspace.worktree = Some(EncodedWorktree {
            parent_workspace_id,
            parent_root_directory: PathBuf::from("projects/parent"),
            managed: true,
        });
        let snapshot = SessionSnapshot::from_bytes(&encode_session(vec![workspace])).unwrap();

        assert_eq!(
            Session::restore(snapshot).expect_err("historical parent ID is invalid"),
            SnapshotError::Invalid("invalid stable ID")
        );
    }
}

#[test]
fn live_mutations_enforce_workspace_and_tab_limits() {
    let mut workspaces = Session::new();
    for index in 0..64 {
        workspaces
            .create_workspace(PathBuf::from(format!("projects/workspace-{index}")))
            .expect("the first 64 Workspaces fit");
    }
    let before = workspaces.snapshot();
    assert_eq!(
        workspaces.create_workspace(PathBuf::from("projects/overflow")),
        None
    );
    assert_eq!(workspaces.snapshot(), before);
    Session::restore(before).expect("the Workspace boundary restores");

    let mut tabs = Session::new();
    let workspace_id = tabs
        .create_workspace(PathBuf::from("projects/tabs"))
        .expect("Workspace capacity");
    for _ in 1..256 {
        tabs.create_tab(workspace_id, None)
            .expect("the first 256 Tabs fit");
    }
    let before = tabs.snapshot();
    assert_eq!(tabs.create_tab(workspace_id, None), None);
    assert_eq!(
        tabs.create_workspace(PathBuf::from("projects/tab-overflow")),
        None
    );
    assert_eq!(tabs.snapshot(), before);
    Session::restore(before).expect("the Tab boundary restores");
}

#[test]
fn live_mutations_enforce_the_total_pane_limit() {
    let mut session = Session::new();
    session
        .create_workspace(PathBuf::from("projects/panes"))
        .expect("Workspace capacity");
    let first_pane = session.workspaces()[0].tabs()[0]
        .focused_pane()
        .unwrap()
        .id();
    let mut leaves = vec![first_pane];
    for _ in 0..10 {
        let current = leaves.clone();
        for pane_id in current {
            leaves.push(
                session
                    .split_pane(pane_id, SplitDirection::Horizontal, 0.5)
                    .expect("the first 1,024 Panes fit"),
            );
        }
    }

    assert_eq!(leaves.len(), 1_024);
    let before = session.snapshot();
    assert_eq!(
        session.split_pane(first_pane, SplitDirection::Horizontal, 0.5),
        None
    );
    assert_eq!(session.create_tab(session.workspaces()[0].id(), None), None);
    assert_eq!(
        session.create_workspace(PathBuf::from("projects/pane-overflow")),
        None
    );
    assert_eq!(session.snapshot(), before);
    Session::restore(before).expect("the Pane boundary restores");
}

#[test]
fn live_split_refuses_to_exceed_the_restore_depth() {
    let mut session = Session::new();
    session
        .create_workspace(PathBuf::from("projects/depth"))
        .expect("Workspace capacity");
    let mut deepest = session.workspaces()[0].tabs()[0]
        .focused_pane()
        .unwrap()
        .id();
    for _ in 1..64 {
        deepest = session
            .split_pane(deepest, SplitDirection::Vertical, 0.5)
            .expect("a depth of 64 fits");
    }

    let before = session.snapshot();
    assert_eq!(
        session.split_pane(deepest, SplitDirection::Vertical, 0.5),
        None
    );
    assert_eq!(session.snapshot(), before);
    Session::restore(before).expect("the depth boundary restores");
}

#[test]
fn snapshot_decode_rejects_more_than_64_workspaces() {
    let workspaces = (0..65)
        .map(|index| {
            let base = 100 + index * 3;
            encoded_workspace(
                base,
                vec![encoded_tab(
                    base + 1,
                    vec![base + 2],
                    EncodedLayout::pane(base + 2),
                )],
            )
        })
        .collect();
    let bytes = encode_session(workspaces);

    assert!(SessionSnapshot::from_bytes(&bytes).is_err());
}

#[test]
fn snapshot_decode_rejects_more_than_2047_layout_nodes() {
    let layout = EncodedLayout {
        root: 0,
        nodes: (0..2_048).map(|_| EncodedLayoutNode::Pane(12)).collect(),
    };
    let bytes = encode_session(vec![encoded_workspace(
        10,
        vec![encoded_tab(11, vec![12], layout)],
    )]);

    assert!(SessionSnapshot::from_bytes(&bytes).is_err());
}

#[test]
fn restore_rejects_more_than_256_total_tabs() {
    let mut next_tab_id = 1_000;
    let mut next_pane_id = 10_000;
    let workspaces = [128, 129]
        .into_iter()
        .enumerate()
        .map(|(workspace_index, count)| {
            let tabs = (0..count)
                .map(|_| {
                    let tab_id = next_tab_id;
                    let pane_id = next_pane_id;
                    next_tab_id += 1;
                    next_pane_id += 1;
                    encoded_tab(tab_id, vec![pane_id], EncodedLayout::pane(pane_id))
                })
                .collect();
            encoded_workspace(100 + workspace_index as u64, tabs)
        })
        .collect();
    let snapshot = SessionSnapshot::from_bytes(&encode_session(workspaces)).unwrap();

    assert_eq!(
        Session::restore(snapshot).expect_err("total Tab count is bounded"),
        SnapshotError::Invalid("too many Tabs")
    );
}

#[test]
fn restore_rejects_more_than_1024_total_panes() {
    let first_panes = (10_000..10_512).collect::<Vec<_>>();
    let second_panes = (20_000..20_513).collect::<Vec<_>>();
    let workspaces = vec![encoded_workspace(
        100,
        vec![
            encoded_tab(
                1_000,
                first_panes.clone(),
                EncodedLayout::pane(first_panes[0]),
            ),
            encoded_tab(
                1_001,
                second_panes.clone(),
                EncodedLayout::pane(second_panes[0]),
            ),
        ],
    )];
    let snapshot = SessionSnapshot::from_bytes(&encode_session(workspaces)).unwrap();

    assert_eq!(
        Session::restore(snapshot).expect_err("total Pane count is bounded"),
        SnapshotError::Invalid("too many Panes")
    );
}

#[test]
fn restore_rejects_cycles_out_of_bounds_duplicates_and_unreachable_nodes() {
    let invalid_layouts = [
        (
            EncodedLayout {
                root: 0,
                nodes: vec![
                    EncodedLayoutNode::split(0, 1),
                    EncodedLayoutNode::Pane(11),
                    EncodedLayoutNode::Pane(12),
                ],
            },
            "cycle in layout",
        ),
        (
            EncodedLayout {
                root: 0,
                nodes: vec![
                    EncodedLayoutNode::split(99, 1),
                    EncodedLayoutNode::Pane(11),
                    EncodedLayoutNode::Pane(12),
                ],
            },
            "layout node is out of bounds",
        ),
        (
            EncodedLayout {
                root: 0,
                nodes: vec![
                    EncodedLayoutNode::split(1, 1),
                    EncodedLayoutNode::Pane(11),
                    EncodedLayoutNode::Pane(12),
                ],
            },
            "duplicate layout node reference",
        ),
        (
            EncodedLayout {
                root: 0,
                nodes: vec![
                    EncodedLayoutNode::split(1, 2),
                    EncodedLayoutNode::Pane(11),
                    EncodedLayoutNode::Pane(12),
                    EncodedLayoutNode::Pane(13),
                    EncodedLayoutNode::Pane(14),
                ],
            },
            "unreachable layout node",
        ),
    ];

    for (layout, reason) in invalid_layouts {
        let pane_ids = match reason {
            "unreachable layout node" => vec![11, 12, 13],
            _ => vec![11, 12],
        };
        let session = vec![encoded_workspace(1, vec![encoded_tab(2, pane_ids, layout)])];
        let snapshot = SessionSnapshot::from_bytes(&encode_session(session)).unwrap();
        assert_eq!(
            Session::restore(snapshot).expect_err("layout graph is invalid"),
            SnapshotError::Invalid(reason)
        );
    }
}

#[test]
fn restore_enforces_a_64_level_layout_depth_limit() {
    let (pane_ids, accepted_layout) = encoded_chain_layout(64, 1_000);
    let accepted = vec![encoded_workspace(
        1,
        vec![encoded_tab(2, pane_ids, accepted_layout)],
    )];
    let snapshot = SessionSnapshot::from_bytes(&encode_session(accepted)).unwrap();
    assert!(Session::restore(snapshot).is_ok());

    let (pane_ids, rejected_layout) = encoded_chain_layout(65, 2_000);
    let rejected = vec![encoded_workspace(
        3,
        vec![encoded_tab(4, pane_ids, rejected_layout)],
    )];
    let snapshot = SessionSnapshot::from_bytes(&encode_session(rejected)).unwrap();
    assert_eq!(
        Session::restore(snapshot).expect_err("layout is too deep"),
        SnapshotError::Invalid("layout exceeds maximum depth")
    );
}

fn encode_session(workspaces: Vec<EncodedWorkspace>) -> Vec<u8> {
    encode(&EncodedSession { workspaces })
}

fn encoded_workspace(id: u64, tabs: Vec<EncodedTab>) -> EncodedWorkspace {
    EncodedWorkspace {
        id,
        name: format!("Workspace {id}"),
        root_directory: PathBuf::from(format!("projects/{id}")),
        worktree: None,
        tabs,
    }
}

fn encoded_tab(id: u64, pane_ids: Vec<u64>, layout: EncodedLayout) -> EncodedTab {
    EncodedTab {
        id,
        name: format!("Tab {id}"),
        content: EncodedTabContent::Terminals {
            focused_pane: pane_ids[0],
            panes: pane_ids
                .into_iter()
                .map(|id| EncodedPane { id, cwd: None })
                .collect(),
            focus_history: Vec::new(),
            layout,
        },
    }
}

fn encoded_chain_layout(depth: usize, first_pane_id: u64) -> (Vec<u64>, EncodedLayout) {
    assert!(depth > 0);
    let split_count = depth - 1;
    let pane_ids = (0..depth)
        .map(|offset| first_pane_id + offset as u64)
        .collect::<Vec<_>>();
    let mut nodes = Vec::with_capacity(depth * 2 - 1);
    for split in 0..split_count {
        let first = if split + 1 < split_count {
            split + 1
        } else {
            split_count
        };
        nodes.push(EncodedLayoutNode::split(
            first as u32,
            (split_count + 1 + split) as u32,
        ));
    }
    nodes.extend(pane_ids.iter().copied().map(EncodedLayoutNode::Pane));
    (pane_ids, EncodedLayout { root: 0, nodes })
}

fn only_split_ratio(session: &Session) -> f32 {
    match session.workspaces()[0].tabs()[0].layout().unwrap() {
        PaneLayout::Split { ratio, .. } => *ratio,
        PaneLayout::Pane(_) => panic!("the tab should hold one split"),
    }
}

#[test]
fn resizing_moves_the_divider_in_the_key_direction_from_either_side() {
    let mut session = Session::new();
    session
        .create_workspace(PathBuf::from("projects/condr"))
        .unwrap();
    let left = session.workspaces()[0].tabs()[0]
        .focused_pane()
        .unwrap()
        .id();
    let right = session
        .split_pane(left, SplitDirection::Horizontal, 0.5)
        .expect("Pane capacity");

    // The left pane's right edge moves left: it shrinks.
    assert!(session.resize_pane(left, PaneDirection::Left, 0.1));
    assert!((only_split_ratio(&session) - 0.4).abs() < 1e-6);
    // The same key from the right pane moves the same divider the same way.
    assert!(session.resize_pane(right, PaneDirection::Left, 0.1));
    assert!((only_split_ratio(&session) - 0.3).abs() < 1e-6);
    // And Right brings it back from either side.
    assert!(session.resize_pane(right, PaneDirection::Right, 0.1));
    assert!(session.resize_pane(left, PaneDirection::Right, 0.1));
    assert!((only_split_ratio(&session) - 0.5).abs() < 1e-6);
    // Nothing to move across the other axis.
    assert!(!session.resize_pane(left, PaneDirection::Up, 0.1));
    assert!(!session.resize_pane(left, PaneDirection::Down, 0.1));

    let mut session = Session::new();
    session
        .create_workspace(PathBuf::from("projects/condr"))
        .unwrap();
    let top = session.workspaces()[0].tabs()[0]
        .focused_pane()
        .unwrap()
        .id();
    let bottom = session
        .split_pane(top, SplitDirection::Vertical, 0.5)
        .expect("Pane capacity");
    assert!(session.resize_pane(top, PaneDirection::Up, 0.1));
    assert!((only_split_ratio(&session) - 0.4).abs() < 1e-6);
    assert!(session.resize_pane(bottom, PaneDirection::Down, 0.1));
    assert!((only_split_ratio(&session) - 0.5).abs() < 1e-6);
}

#[test]
fn a_viewer_opens_in_a_tab_of_its_own_and_retargets_in_place() {
    let mut session = Session::new();
    let workspace_id = session
        .create_workspace(PathBuf::from("projects/viewers"))
        .unwrap();
    let terminal_tab = session.workspaces()[0].tabs()[0].id();
    for path in ["../escape.rs", ""] {
        assert_eq!(
            session.show_viewer(
                workspace_id,
                Viewer::Diff {
                    path: RelativePathBuf::from(path)
                }
            ),
            None,
            "a path outside the Workspace root is refused"
        );
    }

    let diff = |path: &str| Viewer::Diff {
        path: RelativePathBuf::from(path),
    };
    let (diff_tab, diff_pane) = session
        .show_viewer(workspace_id, diff("src/lib.rs"))
        .unwrap();
    assert_ne!(diff_tab, terminal_tab);
    let tab = session.tab(diff_tab).unwrap();
    assert_eq!(
        tab.name(),
        "",
        "a viewer's Tab is named after it, not by it"
    );
    assert_eq!(tab.panes().len(), 1);
    let pane = tab.focused_pane().unwrap();
    assert_eq!(pane.id(), diff_pane);
    assert!(!pane.is_terminal());
    assert_eq!(pane.cwd(), None);
    assert_eq!(pane.viewer(), Some(&diff("src/lib.rs")));

    // A second file retargets the same Pane; nothing accumulates.
    assert_eq!(
        session.show_viewer(workspace_id, diff("README.md")),
        Some((diff_tab, diff_pane))
    );
    assert_eq!(session.workspaces()[0].tabs().len(), 2);
    // The Preview is a kind of its own, in a Tab of its own.
    let (file_tab, file_pane) = session
        .show_viewer(
            workspace_id,
            Viewer::File {
                path: RelativePathBuf::from("src/main.rs"),
            },
        )
        .unwrap();
    assert_ne!(file_tab, diff_tab);
    assert_eq!(
        session
            .viewer_pane(workspace_id, ViewerKind::Diff)
            .map(|(tab, pane)| (tab.id(), pane.id())),
        Some((diff_tab, diff_pane))
    );

    // Splitting a viewer starts a terminal in the root.
    let terminal = session
        .split_pane(file_pane, SplitDirection::Horizontal, 0.5)
        .unwrap();
    let terminal = session.pane(terminal).unwrap();
    assert!(terminal.is_terminal());
    assert_eq!(terminal.cwd(), Some(Path::new("projects/viewers")));

    let restored = Session::restore(session.snapshot()).unwrap();
    assert_eq!(
        restored.pane(diff_pane).unwrap().viewer(),
        Some(&diff("README.md"))
    );
    assert_eq!(restored.tab(file_tab).unwrap().panes().len(), 2);

    // Closing the Diff's Tab ends its Pane, which runs nothing.
    let outcome = session.close_tab(diff_tab).unwrap();
    assert_eq!(outcome.panes(), &[diff_pane]);
    assert!(
        session
            .viewer_pane(workspace_id, ViewerKind::Diff)
            .is_none()
    );
}

#[test]
fn panes_move_across_tabs_and_tabs_merge_into_each_other() {
    let mut session = Session::new();
    let workspace_id = session
        .create_workspace(PathBuf::from("projects/moves"))
        .unwrap();
    let terminal = session.workspaces()[0].tabs()[0].panes()[0].id();
    let (diff_tab, diff_pane) = session
        .show_viewer(
            workspace_id,
            Viewer::Diff {
                path: RelativePathBuf::from("a.rs"),
            },
        )
        .unwrap();

    // The Diff's Pane joins the terminal's Tab, and its own Tab closes.
    assert!(session.move_pane(diff_pane, terminal, PaneDirection::Right));
    assert!(session.tab(diff_tab).is_none());
    let tabs = session.workspaces()[0].tabs();
    assert_eq!(tabs.len(), 1);
    assert_eq!(tabs[0].panes().len(), 2);
    assert_eq!(tabs[0].focused_pane().unwrap().id(), diff_pane);
    let terminal_tab = tabs[0].id();
    // Retargeting finds it where it went.
    assert_eq!(
        session.show_viewer(
            workspace_id,
            Viewer::Diff {
                path: RelativePathBuf::from("b.rs"),
            },
        ),
        Some((terminal_tab, diff_pane))
    );

    // Moved out again, it is a Tab of its own; a Tab's only Pane cannot leave it so.
    let alone = session.move_pane_to_new_tab(diff_pane).unwrap();
    assert_eq!(session.workspaces()[0].tabs()[1].id(), alone);
    assert_eq!(session.move_pane_to_new_tab(diff_pane), None);

    // A Tab of two Panes merges whole, as one side beside the target.
    let graph = session
        .show_viewer(workspace_id, Viewer::GitGraph)
        .unwrap()
        .1;
    assert!(session.move_pane(graph, diff_pane, PaneDirection::Down));
    assert!(session.move_tab_into(alone, terminal, PaneDirection::Left));
    let tabs = session.workspaces()[0].tabs();
    assert_eq!(tabs.len(), 1);
    let rects = tabs[0].pane_rects();
    let rect = |id| *rects.iter().find(|rect| rect.id == id).unwrap();
    assert!(rect(diff_pane).right <= rect(terminal).left + 1e-6);
    assert!(rect(diff_pane).bottom <= rect(graph).top + 1e-6);
    let only = tabs[0].id();
    assert!(!session.move_tab_into(only, terminal, PaneDirection::Left));
    assert!(!session.move_tab_beside(only, only, PaneDirection::Right));

    // A Tab beside another goes beside all of it, whatever its splits.
    let beside = session.move_pane_to_new_tab(graph).unwrap();
    assert!(session.move_tab_beside(beside, only, PaneDirection::Right));
    let tabs = session.workspaces()[0].tabs();
    assert_eq!(tabs.len(), 1);
    assert_eq!(tabs[0].focused_pane().unwrap().id(), graph);
    let rects = tabs[0].pane_rects();
    let rect = |id| *rects.iter().find(|rect| rect.id == id).unwrap();
    for pane in [diff_pane, terminal] {
        assert!(rect(pane).right <= rect(graph).left + 1e-6);
    }
    assert!((rect(graph).top, rect(graph).bottom) == (0., 1.));
    assert!(Session::restore(session.snapshot()).is_ok());
}

#[test]
fn a_0_2_diff_tab_is_dropped_and_its_terminal_tab_loads() {
    let one_diff = encode(&EncodedSession {
        workspaces: vec![EncodedWorkspace {
            id: 1,
            name: "Workspace".into(),
            root_directory: PathBuf::from("projects/1"),
            worktree: None,
            tabs: vec![
                encoded_tab(
                    2,
                    vec![3],
                    EncodedLayout {
                        root: 0,
                        nodes: vec![EncodedLayoutNode::Pane(3)],
                    },
                ),
                EncodedTab {
                    id: 4,
                    name: "Diff".into(),
                    content: EncodedTabContent::Diff {
                        path: PathBuf::from("src/main.rs"),
                    },
                },
            ],
        }],
    });
    let restored = Session::restore(SessionSnapshot::from_bytes(&one_diff).unwrap()).unwrap();
    let tabs = restored.workspaces()[0].tabs();
    assert_eq!(tabs.len(), 1);
    assert!(tabs[0].panes()[0].is_terminal());
    assert!(
        restored
            .viewer_pane(WorkspaceId::from_u64(1), ViewerKind::Diff)
            .is_none()
    );
}
