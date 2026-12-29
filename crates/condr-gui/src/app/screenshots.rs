//! Offscreen screenshots of the GUI, for looking at a change without a display (built on
//! macOS with `test-support` only, since GPUI renders offscreen there alone). macOS renders
//! the window through Metal without showing it, which needs the main thread, so this runs
//! from `main` rather than the test harness:
//!
//! ```sh
//! CONDR_GUI_SCREENSHOTS=/tmp/condr-shots cargo run -p condr-gui --features test-support
//! ```
//!
//! It starts a TCP Server with one Workspace, opens Condr against it, and saves one PNG
//! per state: the Workspace, a Pane's find bar, Search's pages, Connect Remote Device's chooser, Connect
//! over SSH listing the configured hosts and filtered by what is typed, Pair a Device, Tasks mode with Tasks and with an
//! Agent in every column and with columns folded, the same Agents in the sidebar's Agents
//! section by Workspace, by state and in the tree's order, an Agent's menu with its Rename and Close dialogs, the Ports page empty, with forwards, for one Device, the right
//! sidebar's transfer strip, Git Graph on a repository with branches in dark and light and
//! with a commit's Diff Pane beside it, Changes, Git History's commit files and a located
//! file in Files, a Chat in each of its states (`chat`), the
//! left sidebar with its Device folded and with a Device's card, Settings over the main window on a repository, on
//! Appearance, on Sidebar, on External apps, with a shell refused and asking before it is left, in dark and light, First-run setup's
//! steps, the sidebar
//! without the rows Settings hides, the menus and Past conversations a Chat starts from, and a finished download's toast. The website's screenshots come from the same window, in `website`.

mod chat;
mod chat_start;
mod website;

pub(crate) use website::run as website;

use super::left_sidebar::SidebarEntries;
use super::open_in::{CustomEditor, OpenCommand, OpenTarget, OpenTargetIcon};
use super::ports::PortsScope;
use super::server_management::AddDeviceWay;
use super::settings::{SettingPlace, SettingsPageId, SettingsTarget};
use super::*;
use crate::assets::CondrAssets;
use condr_core::protocol::{
    DiskStatus, GpuStatus, LayoutCommand, LayoutResult, MachineStatus, PeerRoute, RelativePathBuf,
    UsedOf,
};
use condr_server::{BoundServer, ServerConfig};
use image::RgbaImage;
use std::cell::RefCell;
use std::io::{Read as _, Write as _};
use std::rc::Rc;
use std::sync::Arc;

const WAIT: Duration = Duration::from_secs(20);

/// Marks the screenshots' app: the system never activates their offscreen windows, and
/// they show a window in use, its focused terminal's cursor filled and blinking.
pub(crate) struct ShownInUse;

impl Global for ShownInUse {}

pub(crate) fn run(directory: PathBuf) {
    std::fs::create_dir_all(&directory).expect("the screenshot directory can be made");
    let platform = gpui_kit::platform::current_platform(false);
    let mut cx = VisualTestAppContext::with_asset_source(platform, Arc::new(CondrAssets::new()));
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_global(ShownInUse);
    });

    let root = std::env::temp_dir().join(format!("condr-shots-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let workspace_root = root.join("dyson-web-monorepo");
    let local = root.join("local");
    for directory in [
        workspace_root.join("src"),
        workspace_root.join("public"),
        local.clone(),
    ] {
        std::fs::create_dir_all(directory).unwrap();
    }
    std::fs::write(workspace_root.join("package.json"), "{}\n").unwrap();
    std::fs::write(workspace_root.join("src/main.ts"), "export {}\n").unwrap();
    std::fs::write(workspace_root.join("README.md"), "# demo\n").unwrap();
    std::fs::write(local.join("hero.png"), vec![7; 900_000]).unwrap();
    std::fs::write(local.join("notes.txt"), "notes").unwrap();

    // A dev server on this machine's loopback, the forward's target; it also holds the
    // same local port, so the forward takes the next one and says so.
    let service = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let service_port = service.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut socket in service.incoming().flatten() {
            let mut request = [0; 512];
            let _ = socket.read(&mut request);
            let _ = socket.write_all(b"HTTP/1.0 200 OK\r\n\r\nhello");
        }
    });

    let server =
        BoundServer::bind(ServerConfig::ephemeral_tcp("127.0.0.1:0".parse().unwrap()).unwrap())
            .unwrap();
    let endpoint = server.endpoint().clone();
    let handle = server.handle();
    let server_thread = std::thread::spawn(move || server.run());
    let mut admin = ClientConnection::connect_overview(&endpoint, "screenshots").unwrap();
    let LayoutResult::WorkspaceCreated {
        workspace_id,
        pane_id,
        ..
    } = admin
        .layout(LayoutCommand::CreateWorkspace {
            root_directory: workspace_root.clone(),
            name: None,
        })
        .unwrap()
        .unwrap()
    else {
        panic!("expected a Workspace");
    };
    let initial =
        ClientConnection::connect(&endpoint, super::startup::gui_hello("condr-screenshots"));

    let holder: Rc<RefCell<Option<Entity<Condr>>>> = Rc::default();
    let window = {
        let holder = Rc::clone(&holder);
        cx.open_offscreen_window(size(px(1280.), px(800.)), move |window, cx| {
            let view = cx.new(|cx| {
                Condr::new(
                    endpoint,
                    Some(initial.map_err(|error| error.to_string())),
                    config::LoadedConfig::read(None),
                    gui_state::LoadedState::default(),
                    window,
                    cx,
                )
            });
            holder.borrow_mut().replace(view.clone());
            cx.new(|cx| Root::new(view, window, cx))
        })
        .expect("an offscreen window opens")
    };
    let window: AnyWindowHandle = window.into();
    let view = holder.borrow_mut().take().expect("Condr was built");

    wait(&mut cx, "the GUI synchronized", |app| {
        view.read(app)
            .connection(1)
            .is_some_and(ServerConnection::is_synchronized)
            && view
                .read(app)
                .connection(1)
                .and_then(ServerConnection::session)
                .is_some_and(|session| !session.workspaces().is_empty())
    });
    shot(&mut cx, window, &directory, "01-workspace");

    // A file from the file manager held over the Pane, not dropped yet: the Pane outlines
    // itself (ADR 0096).
    let over = point(px(700.), px(400.));
    cx.simulate_event(
        window,
        FileDropEvent::Entered {
            position: over,
            paths: ExternalPaths(vec![local.join("notes.txt")].into()),
        },
    );
    cx.simulate_event(window, FileDropEvent::Pending { position: over });
    shot(&mut cx, window, &directory, "01m-pane-drop");
    let appearance = cx.read(|app| view.read(app).appearance);
    cx.update(|cx| apply_appearance(Appearance::Light, None, cx));
    shot(&mut cx, window, &directory, "01m-pane-drop-light");
    cx.update(|cx| apply_appearance(appearance, None, cx));
    cx.simulate_event(window, FileDropEvent::Exited);

    // A kitty graphics image the shell prints from a file (ADR 0065), fetched over the
    // Device's Stream and drawn at the window's cells.
    let picture = local_path(&root, "kitty.png");
    RgbaImage::from_fn(96, 64, |x, y| {
        image::Rgba([(x * 255 / 95) as u8, (y * 255 / 63) as u8, 200, 255])
    })
    .save(&picture)
    .unwrap();
    let command = format!(
        "printf '\\033_Ga=T,f=100,t=f,q=2;%s\\033\\\\' \"$(printf %s '{}' | base64)\"; echo\r",
        picture.display()
    );
    admin
        .send_input(pane_id, vec![condr_core::TerminalCommand::Text(command)])
        .unwrap()
        .unwrap();
    wait(&mut cx, "the image drew", |app| {
        let Some(terminal) = view
            .read(app)
            .connection(1)
            .and_then(|connection| connection.model.terminals().get(&pane_id))
        else {
            return false;
        };
        terminal.view.images.first().is_some_and(|placement| {
            app.try_global::<crate::terminal_element::TerminalImages>()
                .is_some_and(|images| images.ready(&placement.image))
        })
    });
    shot(&mut cx, window, &directory, "01g-terminal-image");

    // A search of the Pane's history from its find bar, scrolled to the third match
    // (ADR 0077); the bar follows a needle another Client set.
    admin
        .send_input(
            pane_id,
            vec![condr_core::TerminalCommand::Text(
                "seq 1 120 | sed 's/7$/7 error[E0308]: mismatched types/'\r".into(),
            )],
        )
        .unwrap()
        .unwrap();
    let search = |app: &App| {
        view.read(app)
            .connection(1)
            .and_then(|connection| connection.model.terminals().get(&pane_id))
            .map(|terminal| terminal.view.search.clone())
            .unwrap_or_default()
    };
    wait(&mut cx, "the history printed", |app| {
        view.read(app)
            .connection(1)
            .and_then(|connection| connection.model.terminals().get(&pane_id))
            .is_some_and(|terminal| terminal.view.history_rows > 60)
    });
    admin
        .send_input(
            pane_id,
            vec![condr_core::TerminalCommand::Search("error".into())],
        )
        .unwrap()
        .unwrap();
    wait(&mut cx, "the search caught up", |app| search(app).complete);
    for _ in 0..3 {
        admin
            .send_input(
                pane_id,
                vec![condr_core::TerminalCommand::SearchStep(
                    condr_core::TerminalSearchStep::Older,
                )],
            )
            .unwrap()
            .unwrap();
    }
    wait(&mut cx, "the third match is selected", |app| {
        search(app).selected == Some(2) && search(app).selected_match.is_some()
    });
    shot(&mut cx, window, &directory, "01h-terminal-find");
    admin
        .send_input(
            pane_id,
            vec![condr_core::TerminalCommand::Search(String::new())],
        )
        .unwrap()
        .unwrap();
    admin
        .send_input(
            pane_id,
            vec![condr_core::TerminalCommand::Scroll(
                condr_core::TerminalScroll::Bottom,
            )],
        )
        .unwrap()
        .unwrap();
    wait(&mut cx, "the search ended", |app| !search(app).is_active());
    update(&mut cx, window, &view, |this, _, cx| {
        this.connection_mut(1).unwrap().folded = true;
        cx.notify();
    });
    shot(&mut cx, window, &directory, "01b-device-folded");
    update(&mut cx, window, &view, |this, _, cx| {
        this.connection_mut(1).unwrap().folded = false;
        cx.notify();
    });
    device_card(&mut cx, window, &view, &directory);

    // Search (ADR 0064): each page as it opens, and All with a query.
    use super::search::{OpenSearch, Page};
    for (page, name, query) in [
        (Page::All, "01c-search-all", None),
        (Page::All, "01d-search-query", Some("split")),
        (Page::Actions, "01e-search-actions", None),
        (Page::GoTo, "01f-search-go-to", None),
    ] {
        update(&mut cx, window, &view, |this, window, cx| {
            this.action_open_search(&OpenSearch { page }, window, cx)
        });
        if let Some(query) = query {
            cx.simulate_input(window, query);
        }
        shot(&mut cx, window, &directory, name);
        update(&mut cx, window, &view, |_, window, cx| {
            window.close_dialog(cx)
        });
        settle(&mut cx, window);
    }

    // Connect over SSH: the hosts `~/.ssh/config` names, listed as the dialog opens.
    let home = root.join("home");
    std::fs::create_dir_all(home.join(".ssh")).unwrap();
    std::fs::write(
        home.join(".ssh").join("config"),
        "Host build-box\n  User deploy\n  HostName 10.0.4.12\nHost gpu-01 gpu-02\n  User rocky\n\
         Host nas\n  HostName nas.lan\n  Port 2222\nHost github.com\n  User git\n",
    )
    .unwrap();
    update(&mut cx, window, &view, |this, window, cx| {
        this.ssh_config_home = Some(home);
        this.open_add_device(None, window, cx)
    });
    shot(&mut cx, window, &directory, "01i-connect-remote-device");
    cx.simulate_keystrokes(window, "enter");
    shot(&mut cx, window, &directory, "01j-connect-over-ssh");
    cx.simulate_input(window, "gpu");
    shot(&mut cx, window, &directory, "01k-connect-over-ssh-typed");
    close_dialog(&mut cx, window);
    update(&mut cx, window, &view, |this, window, cx| {
        this.open_add_device(Some(AddDeviceWay::Direct), window, cx)
    });
    // Connect with nothing typed: each field says what it needs.
    cx.simulate_keystrokes(window, "enter");
    shot(&mut cx, window, &directory, "01l-connect-over-direct");
    close_dialog(&mut cx, window);
    update(&mut cx, window, &view, |this, window, cx| {
        this.open_add_device(Some(AddDeviceWay::PeerToPeer), window, cx)
    });
    cx.simulate_input(window, "k7qf2m9x");
    shot(&mut cx, window, &directory, "01l-connect-over-peer-to-peer");
    update(&mut cx, window, &view, |this, window, cx| {
        this.switch_pair_mode(window, cx)
    });
    shot(&mut cx, window, &directory, "01l-connect-with-a-link");
    close_dialog(&mut cx, window);

    first_run(&mut cx, window, &view, &directory);

    tasks(&mut cx, window, &view, &mut admin, workspace_id, &directory);

    experts(&mut cx, window, &view, &mut admin, workspace_id, &directory);

    update(&mut cx, window, &view, |this, window, cx| {
        this.open_ports(PortsScope::All, window, cx)
    });
    shot(&mut cx, window, &directory, "02-ports-empty");

    for (expected, port) in [(1, service_port.to_string()), (2, "3000".to_owned())] {
        update(&mut cx, window, &view, |this, window, cx| {
            this.open_forward_dialog(PortsScope::Device(1), window, cx);
        });
        update(&mut cx, window, &view, |this, window, cx| {
            this.fill_ports_form(&port, "", window, cx);
        });
        update(&mut cx, window, &view, |this, window, cx| {
            this.submit_forward(window, cx)
        });
        wait(&mut cx, "the forward started", |app| {
            view.read(app).forward_local_ports(1).len() == expected
        });
    }
    // One connection through the first forward, so its card counts and answers.
    let local = cx.read(|app| view.read(app).forward_local_ports(1))[0];
    let mut browser = std::net::TcpStream::connect(("127.0.0.1", local)).unwrap();
    browser.write_all(b"GET / HTTP/1.0\r\n\r\n").unwrap();
    let mut answer = String::new();
    let _ = browser.read_to_string(&mut answer);
    shot(&mut cx, window, &directory, "03-ports-forwards");

    update(&mut cx, window, &view, |this, window, cx| {
        this.open_ports(PortsScope::Device(1), window, cx)
    });
    shot(&mut cx, window, &directory, "04-ports-one-device");

    update(&mut cx, window, &view, |this, window, cx| {
        this.close_ports(window, cx);
        this.toggle_right_sidebar(cx);
    });
    let files = vec![
        local_path(&root, "hero.png"),
        local_path(&root, "notes.txt"),
    ];
    update(&mut cx, window, &view, move |this, window, cx| {
        this.upload_files(
            1,
            workspace_id,
            RelativePathBuf::new(),
            files.clone(),
            window,
            cx,
        );
    });
    wait(&mut cx, "the uploads finished", |app| {
        let states = view.read(app).transfer_states(1);
        states.len() == 2
            && states
                .iter()
                .all(|state| *state == super::transfers::TransferState::Done)
    });
    update(&mut cx, window, &view, |this, _, cx| {
        this.transfer_strip_open = true;
        cx.notify();
    });
    shot(&mut cx, window, &directory, "05-transfer-strip");

    // Transfers in flight, drawn in the states the dispatcher would run past: a download
    // under way, an upload waiting its turn, one cancelled and one failed.
    update(&mut cx, window, &view, move |this, _, cx| {
        use super::transfers::TransferState;
        this.show_transfer(
            1,
            workspace_id,
            "dist/bundle.js",
            false,
            (31 << 20, Some(48 << 20)),
            TransferState::Running,
        );
        this.show_transfer(
            1,
            workspace_id,
            "dataset.bin",
            true,
            (0, Some(4 << 30)),
            TransferState::Queued,
        );
        this.show_transfer(
            1,
            workspace_id,
            "logs.tar",
            false,
            (2 << 20, Some(9 << 20)),
            TransferState::Cancelled,
        );
        this.show_transfer(
            1,
            workspace_id,
            "build.zip",
            true,
            (0, None),
            TransferState::Failed("disk full".into()),
        );
        cx.notify();
    });
    shot(&mut cx, window, &directory, "06-transfers-in-flight");
    update(&mut cx, window, &view, |this, _, cx| {
        this.transfer_strip_open = false;
        cx.notify();
    });
    shot(&mut cx, window, &directory, "07-transfer-strip-folded");

    chat::chats(
        &mut cx,
        window,
        &view,
        &mut admin,
        pane_id,
        &workspace_root,
        &directory,
    );

    git_graph(&mut cx, window, &view, &mut admin, &root, &directory);

    // Before the Device drops, which leaves nothing to add Workspaces to.
    agents(
        &mut cx, window, &view, &mut admin, pane_id, &root, &directory,
    );

    chat_start::run(&mut cx, window, &view, &directory);

    // The Device drops: its forwards wait, dimmed, on the Ports page.
    update(&mut cx, window, &view, |this, window, cx| {
        let _ = this.mark_disconnected(1, 0, "the network dropped".into());
        this.open_ports(PortsScope::All, window, cx);
    });
    shot(&mut cx, window, &directory, "08-ports-device-lost");

    // A finished download's toast, with its reveal action.
    let downloaded = local_path(&root, "notes.txt");
    update(&mut cx, window, &view, move |this, _, cx| {
        this.report_downloaded("biome.json", downloaded, cx)
    });
    settle(&mut cx, window);
    shot(&mut cx, window, &directory, "09-download-toast");

    drop(browser);
    let _ = cx.update_window(window, |_, window, _| window.remove_window());
    handle.stop();
    let _ = server_thread.join();
    let _ = std::fs::remove_dir_all(&root);
    eprintln!("screenshots saved in {}", directory.display());
}

/// Tasks mode with Tasks (ADR 0068): To do, a To do Task's form with Start, a new Task's
/// form, and a started Task whose Workspace has no Agent.
/// The Experts page's cards, a Team read-only in dark, light and Chinese, and a Team run's
/// log beside its Leader (ADR 0082).
fn experts(
    cx: &mut VisualTestAppContext,
    window: AnyWindowHandle,
    view: &Entity<Condr>,
    admin: &mut ClientConnection,
    workspace_id: WorkspaceId,
    directory: &std::path::Path,
) {
    use condr_core::{
        AgentState, Delivery, DeliveryState, MemberStatus, Role, Team, TeamLogEntry, TeamLogEvent,
        TeamLogUpdate, TeamMessage, TeamRunId, TeamRunStatus,
    };
    let role = |name: &str, agent, description: &str, prompt: &str, leader| Role {
        name: name.into(),
        agent,
        description: description.into(),
        prompt: prompt.into(),
        leader,
    };
    let team = Team {
        id: None,
        name: "全栈小队".into(),
        description: "A lead who splits the work, hands for each part, and a reviewer".into(),
        max_members: 6,
        roles: vec![
            role(
                "lead",
                AgentKind::Claude,
                "Splits the task and merges the results",
                "You lead. Plan the work, bring in a dev per part, then ask review to check \
                 the diff before you report back.",
                true,
            ),
            role(
                "dev",
                AgentKind::Codex,
                "Implements one clearly bounded change",
                "Change only the files your assignment names. Report what you changed.",
                false,
            ),
            role(
                "review",
                AgentKind::Claude,
                "Reviews a diff without editing",
                "Read the diff and list problems by file and line. Do not edit.",
                false,
            ),
        ],
    };
    let Ok(Ok(_)) = admin.team(condr_core::protocol::TeamRequest::SetTeam(team)) else {
        panic!("the Server keeps Teams");
    };
    update(cx, window, view, |this, window, cx| {
        this.open_experts(window, cx)
    });
    wait(cx, "the Teams listed", |app| {
        view.read(app)
            .connection(1)
            .and_then(|connection| connection.device_teams.listed.as_ref())
            .is_some_and(|teams| !teams.is_empty())
    });
    shot(cx, window, directory, "02e-experts");
    update(cx, window, view, |this, window, cx| {
        this.toggle_sidebar(window, cx)
    });
    shot(cx, window, directory, "02j-experts-sidebar-collapsed");
    update(cx, window, view, |this, window, cx| {
        this.toggle_sidebar(window, cx)
    });
    update(cx, window, view, |this, window, cx| {
        this.show_experts(Some(experts::Shown::Team("全栈小队".into())), window, cx)
    });
    wait(cx, "the Team", |app| view.read(app).experts.team.is_some());
    shot(cx, window, directory, "02l-experts-team");
    let appearance = cx.read(|app| view.read(app).appearance);
    cx.update(|cx| apply_appearance(Appearance::Light, None, cx));
    shot(cx, window, directory, "02f-experts-light");
    cx.update(|cx| apply_appearance(appearance, None, cx));
    in_chinese(cx, window, view, |cx| {
        shot(cx, window, directory, "02i-experts-zh")
    });
    update(cx, window, view, |this, window, cx| {
        this.edit_team(window, cx)
    });
    shot(cx, window, directory, "02m-experts-edit");
    update(cx, window, view, |this, window, cx| {
        this.cancel_team_form(window, cx)
    });

    // A run's log beside a terminal, as a Team run opens it.
    update(cx, window, view, move |this, window, cx| {
        this.show_page(ContentPage::Workspace, window, cx);
        this.send_layout(LayoutCommand::ShowViewer {
            workspace_id,
            viewer: condr_core::Viewer::TeamLog,
        });
    });
    wait(cx, "the Team log", |app| {
        view.read(app)
            .connection(1)
            .is_some_and(|connection| connection.device_teams.logs.contains_key(&workspace_id))
    });
    // Beside the Workspace's terminal, where a run puts it beside its Leader.
    let beside = |app: &App| {
        view.read(app)
            .connection(1)
            .and_then(ServerConnection::session)
            .and_then(|session| session.viewer_pane(workspace_id, ViewerKind::TeamLog))
            .is_some_and(|(tab, _)| tab.panes().iter().any(|pane| pane.is_terminal()))
    };
    update(cx, window, view, move |this, _, _| {
        let session = this.connection(1).and_then(ServerConnection::session);
        let ids = session.and_then(|session| {
            let (tab, _) = session.viewer_pane(workspace_id, ViewerKind::TeamLog)?;
            let terminal = session
                .workspace(workspace_id)?
                .tabs()
                .iter()
                .flat_map(|tab| tab.panes())
                .find(|pane| pane.is_terminal())?
                .id();
            Some((tab.id(), terminal))
        });
        if let Some((tab_id, target_pane_id)) = ids {
            this.send_layout(LayoutCommand::MoveTabInto {
                tab_id,
                target_pane_id,
                side: condr_core::PaneDirection::Right,
            });
        }
    });
    wait(cx, "the Team log beside the terminal", beside);
    let at = 1_764_570_000_000;
    let member = |name: &str, role: &str, agent, pane, state, queued| MemberStatus {
        name: name.into(),
        role: role.into(),
        agent,
        pane: PaneId::from_u64(pane),
        leader: role == "lead",
        state,
        queued,
    };
    let message = |id, from: &str, to: &str, text: &str, deliveries: Vec<(&str, DeliveryState)>| {
        TeamLogEntry {
            id,
            at: at + id * 60_000,
            event: TeamLogEvent::Message(TeamMessage {
                from: from.into(),
                to: to.into(),
                text: text.into(),
                file: None,
                deliveries: deliveries
                    .into_iter()
                    .map(|(recipient, state)| Delivery {
                        recipient: recipient.into(),
                        state,
                    })
                    .collect(),
            }),
        }
    };
    let delivered = DeliveryState::Delivered { at };
    let update_log = TeamLogUpdate {
        workspace: workspace_id,
        run: Some(TeamRunStatus {
            id: TeamRunId::from_u128(1),
            team: "全栈小队".into(),
            workspace: workspace_id,
            task: None,
            requester: None,
            members: vec![
                member("lead-1", "lead", AgentKind::Claude, 2, AgentState::Idle, 1),
                member("dev-1", "dev", AgentKind::Codex, 3, AgentState::Working, 0),
                member("dev-2", "dev", AgentKind::Codex, 4, AgentState::Done, 0),
                member(
                    "review-1",
                    "review",
                    AgentKind::Claude,
                    5,
                    AgentState::Blocked,
                    0,
                ),
            ],
            ended: false,
        }),
        entries: vec![
            TeamLogEntry {
                id: 1,
                at,
                event: TeamLogEvent::Started {
                    team: "全栈小队".into(),
                },
            },
            message(
                2,
                "lead-1",
                "dev",
                "dev-1: move the session check into auth/session.rs.\ndev-2: add the expiry \
                 test in tests/session.rs. Report back when done.",
                vec![("dev-1", delivered), ("dev-2", delivered)],
            ),
            message(
                3,
                "dev-2",
                "leader",
                "Added tests/session.rs::expired_session_redirects. It fails before dev-1's change \
                 and passes after.",
                vec![("lead-1", DeliveryState::Waiting)],
            ),
            message(
                4,
                "lead-1",
                "review",
                "Please review the diff of auth/session.rs and tests/session.rs.",
                vec![("review-1", delivered)],
            ),
        ],
        reset: true,
    };
    update(cx, window, view, move |this, _, cx| {
        this.team_log_updated(1, update_log);
        cx.notify();
    });
    shot(cx, window, directory, "02g-team-log");
    cx.update(|cx| apply_appearance(Appearance::Light, None, cx));
    // Nothing in the Pane changed, so the window draws the new colours only when asked.
    update(cx, window, view, |_, window, _| window.refresh());
    shot(cx, window, directory, "02h-team-log-light");
    cx.update(|cx| apply_appearance(appearance, None, cx));
    in_chinese(cx, window, view, |cx| {
        shot(cx, window, directory, "02k-team-log-zh")
    });
    // The log's Pane goes, so the shots after see the Workspace as they did.
    update(cx, window, view, move |this, _, _| {
        let pane = this
            .connection(1)
            .and_then(ServerConnection::session)
            .and_then(|session| session.viewer_pane(workspace_id, ViewerKind::TeamLog))
            .map(|(_, pane)| pane.id());
        if let Some(pane_id) = pane {
            this.send_layout(LayoutCommand::ClosePane { pane_id });
        }
    });
    wait(cx, "the Team log closed", |app| {
        view.read(app)
            .connection(1)
            .and_then(ServerConnection::session)
            .is_some_and(|session| {
                session
                    .viewer_pane(workspace_id, ViewerKind::TeamLog)
                    .is_none()
            })
    });
}

/// First-run setup's five steps (ADR 0105) in dark and light, Workspaces with a form open, and
/// Agents in Chinese. The screenshots' Server is reached over TCP, so it opens on that Device.
fn first_run(
    cx: &mut VisualTestAppContext,
    window: AnyWindowHandle,
    view: &Entity<Condr>,
    directory: &std::path::Path,
) {
    use super::first_run::Step;
    use super::new_workspace::NewWorkspaceWay;
    let appearance = cx.read(|app| view.read(app).appearance);
    update(cx, window, view, |this, _, cx| {
        this.open_first_run_on(1, cx)
    });
    wait_for_dialog(cx, window);
    for (index, step) in Step::ALL.into_iter().enumerate() {
        update(cx, window, view, |this, _, cx| this.first_run_go(step, cx));
        if step == Step::Agents {
            wait(cx, "the Agents on PATH are listed", |app| {
                view.read(app)
                    .connection(1)
                    .is_some_and(|connection| connection.agents.on_path.is_some())
            });
            in_chinese(cx, window, view, |cx| {
                shot(cx, window, directory, "01n2-first-run-agents-zh")
            });
        }
        let name = format!("01n{}-first-run-{}", index + 1, step.id());
        shot(cx, window, directory, &name);
        cx.update(|cx| apply_appearance(Appearance::Light, None, cx));
        shot(cx, window, directory, &format!("{name}-light"));
        cx.update(|cx| apply_appearance(appearance, None, cx));
        if step == Step::Workspaces {
            update(cx, window, view, |this, window, cx| {
                if this.begin_new_workspace(1, Some(NewWorkspaceWay::CloneRepository), window, cx) {
                    this.focus_new_workspace(window, cx);
                }
            });
            shot(cx, window, directory, "01n3-first-run-workspaces-clone");
            update(cx, window, view, |this, _, cx| {
                this.new_workspace = None;
                cx.notify();
            });
        }
    }
    // Escape, as a person closes it: `close_dialog` skips `on_close`, which would leave the
    // first run's Settings asking this Server, which cannot pair, for its devices.
    cx.simulate_keystrokes(window, "escape");
    close_dialog(cx, window);
    assert!(cx.read(|app| view.read(app).first_run.is_none()));
    // Its refusal is not what the later shots show.
    cx.update_window(window, |_, window, cx| window.clear_notifications(cx))
        .unwrap();
}

/// Shows connection 1, which is Direct here, as a Peer-to-peer Device on `route` (ADR 0113)
/// and a machine like many people's while `take` runs. Its latency is the one Condr
/// measures.
fn as_peer_to_peer(
    cx: &mut VisualTestAppContext,
    window: AnyWindowHandle,
    view: &Entity<Condr>,
    route: PeerRoute,
    latency: Duration,
    take: impl FnOnce(&mut VisualTestAppContext),
) {
    let device = [7; 32];
    let mut endpoint = Endpoint::P2p(condr_client::P2pEndpoint {
        device: condr_client::PublicKey::from_bytes(device),
        invite: None,
    });
    let mut swap = |cx: &mut VisualTestAppContext| {
        update(cx, window, view, |this, _, cx| {
            let connection = this.connection_mut(1).unwrap();
            std::mem::swap(&mut connection.endpoint, &mut endpoint);
            connection.details.link.latency = Some((latency, Instant::now()));
            this.peer_path_answered(device, Some(route.clone()));
            let index = this.connections.iter().position(|c| c.key == 1).unwrap();
            this.machine_answered(index, Some(example_machine()));
            cx.notify();
        })
    };
    swap(cx);
    take(cx);
    swap(cx);
}

/// Two GPUs and two disks, one of them and the memory nearly full.
fn example_machine() -> MachineStatus {
    let gib = |used: u64, total: u64| UsedOf {
        used: used << 30,
        total: total << 30,
    };
    let disk = |mount: &str, free: u64, total: u64| DiskStatus {
        mount: mount.into(),
        space: UsedOf {
            used: (total - free) * 1_000_000_000,
            total: total * 1_000_000_000,
        },
    };
    MachineStatus {
        os: "Ubuntu 24.04".into(),
        arch: "x86_64".into(),
        cpu_percent: 64,
        memory: gib(30, 32),
        gpus: vec![
            GpuStatus {
                name: "NVIDIA GeForce RTX 4090".into(),
                percent: 38,
                memory: Some(gib(4, 24)),
            },
            GpuStatus {
                name: "AMD".into(),
                percent: 2,
                memory: None,
            },
        ],
        disks: vec![disk("/", 32, 500), disk("/data", 1_240, 2_000)],
    }
}

/// Waits for what the Device says of its machine, which nothing asks again until the
/// test's clock moves.
fn machine_known(cx: &mut VisualTestAppContext, view: &Entity<Condr>) {
    wait(cx, "the Device said what its machine is", |app| {
        let connection = view.read(app).connection(1).unwrap();
        super::device_details::MachineText::of(&connection.details.machine, Instant::now())
            .is_some()
    });
}

/// The card beside a remote Device's heading while the pointer rests on it.
fn device_card(
    cx: &mut VisualTestAppContext,
    window: AnyWindowHandle,
    view: &Entity<Condr>,
    directory: &std::path::Path,
) {
    let heading = point(px(150.), px(210.));
    cx.simulate_mouse_move(window, heading, None, Modifiers::default());
    cx.advance_clock(Duration::from_secs(1));
    let appearance = cx.read(|app| view.read(app).appearance);
    machine_known(cx, view);
    shot(cx, window, directory, "01b2-device-card");
    let direct = PeerRoute::Direct("203.0.113.5:41641".into());
    as_peer_to_peer(cx, window, view, direct, Duration::from_millis(38), |cx| {
        cx.update(|cx| apply_appearance(Appearance::Light, None, cx));
        shot(cx, window, directory, "01b2-device-card-light");
        cx.update(|cx| apply_appearance(appearance, None, cx));
    });
    let relay = PeerRoute::Relay("la.relay.condr.dev".into());
    as_peer_to_peer(cx, window, view, relay, Duration::from_millis(180), |cx| {
        in_chinese(cx, window, view, |cx| {
            shot(cx, window, directory, "01b2-device-card-zh")
        });
    });
    let away = point(px(700.), px(400.));
    cx.simulate_mouse_move(window, away, None, Modifiers::default());
}

/// Takes a shot in the Chinese interface, then goes back to English.
fn in_chinese(
    cx: &mut VisualTestAppContext,
    window: AnyWindowHandle,
    view: &Entity<Condr>,
    take: impl FnOnce(&mut VisualTestAppContext),
) {
    gpui_kit::component::set_locale("zh-CN");
    update(cx, window, view, |_, window, _| window.refresh());
    take(cx);
    gpui_kit::component::set_locale("en");
    update(cx, window, view, |_, window, _| window.refresh());
}

/// Takes a shot in dark and in light, in English and in Chinese, each after `show`.
fn each_look(
    cx: &mut VisualTestAppContext,
    window: AnyWindowHandle,
    view: &Entity<Condr>,
    directory: &std::path::Path,
    name: &str,
    show: &dyn Fn(&mut VisualTestAppContext),
) {
    let before = cx.read(|app| view.read(app).appearance);
    for (suffix, appearance, locale) in [
        ("", Appearance::Dark, "en"),
        ("-light", Appearance::Light, "en"),
        ("-zh", Appearance::Dark, "zh-CN"),
        ("-light-zh", Appearance::Light, "zh-CN"),
    ] {
        cx.update(|cx| apply_appearance(appearance, None, cx));
        gpui_kit::component::set_locale(locale);
        update(cx, window, view, |_, window, _| window.refresh());
        show(cx);
        shot(cx, window, directory, &format!("{name}{suffix}"));
    }
    gpui_kit::component::set_locale("en");
    cx.update(|cx| apply_appearance(before, None, cx));
    update(cx, window, view, |_, window, _| window.refresh());
}

fn tasks(
    cx: &mut VisualTestAppContext,
    window: AnyWindowHandle,
    view: &Entity<Condr>,
    admin: &mut ClientConnection,
    workspace_id: WorkspaceId,
    directory: &std::path::Path,
) {
    let mut created = Vec::new();
    for (title, description) in [
        (
            "Fix the login redirect",
            "Users land on /home after signing in.",
        ),
        ("修复输入法的候选框位置", ""),
    ] {
        let Ok(Ok(condr_core::protocol::TaskResponse::CreateTask(task))) = admin.task(
            condr_core::protocol::TaskRequest::CreateTask(condr_core::protocol::TaskCreate {
                title: title.into(),
                description: description.into(),
                repository: None,
            }),
        ) else {
            panic!("the Server keeps Tasks");
        };
        created.push(task);
    }
    wait(cx, "the Tasks arrived", |app| {
        view.read(app)
            .connection(1)
            .and_then(|connection| connection.model.tasks())
            .is_some_and(|tasks| tasks.len() == 2)
    });
    update(cx, window, view, |this, window, cx| {
        this.toggle_tasks(window, cx)
    });
    shot(cx, window, directory, "10-tasks-todo");
    let first = created[0].id;
    update(cx, window, view, move |this, window, cx| {
        this.open_task_form(1, first, window, cx)
    });
    wait(cx, "the description arrived", |app| {
        view.read(app)
            .tasks
            .form
            .as_ref()
            .and_then(|form| form.saved.as_ref())
            .is_some_and(|saved| saved.description.is_some())
    });
    shot(cx, window, directory, "10b-task-form");
    // Start as a Chat (ADR 0115), which the Agent chosen after it has none of.
    for (agent, name) in [
        (AgentKind::Claude, "10b2-task-start-chat"),
        (AgentKind::Pi, "10b3-task-start-no-chat"),
    ] {
        update(cx, window, view, move |this, _, cx| {
            this.connection_mut(1).unwrap().agents.available = Some(vec![agent]);
            this.tasks.form.as_mut().unwrap().start.opens = new_chat::OpensAs::Chat;
            cx.notify();
        });
        each_look(cx, window, view, directory, name, &|_| {});
    }
    update(cx, window, view, |this, window, cx| {
        this.new_task(window, cx)
    });
    cx.simulate_input(window, "Write the release notes");
    shot(cx, window, directory, "10c-task-new");
    let mut started = created[1].clone();
    started.workspace = Some(workspace_id);
    update(cx, window, view, move |this, window, cx| {
        this.tasks.form = None;
        this.connection_mut(1)
            .unwrap()
            .put_event(SessionEvent::TaskChanged(started))
            .unwrap();
        this.toggle_tasks(window, cx);
        this.toggle_tasks(window, cx);
    });
    shot(cx, window, directory, "10d-task-no-agent");
    update(cx, window, view, |this, window, cx| {
        this.toggle_tasks(window, cx)
    });
}

/// Tasks mode with an Agent in every column (ADR 0068): the Board as Cards and Compact,
/// the List, and a card's terminal in the interaction area. The Agents are put straight
/// into the Client's model; nothing runs them.
fn agents(
    cx: &mut VisualTestAppContext,
    window: AnyWindowHandle,
    view: &Entity<Condr>,
    admin: &mut ClientConnection,
    first_pane: PaneId,
    root: &std::path::Path,
    directory: &std::path::Path,
) {
    use super::tasks::{TasksColumn, TasksDensity, TasksLayout};
    use condr_core::AgentState;
    let mut panes = vec![first_pane];
    for name in ["api-gateway", "condr", "docs-site"] {
        let root_directory = root.join(name);
        std::fs::create_dir_all(&root_directory).unwrap();
        let Ok(Ok(LayoutResult::WorkspaceCreated { pane_id, .. })) =
            admin.layout(LayoutCommand::CreateWorkspace {
                root_directory,
                name: None,
            })
        else {
            panic!("expected a Workspace");
        };
        panes.push(pane_id);
    }
    let blocked = panes[1];
    let done = panes[2];
    let idle = panes[3];
    wait(cx, "the Workspaces arrived", |app| {
        view.read(app).terminal(1, blocked).is_some()
    });
    let agents = [
        (AgentKind::Codex, AgentState::Working, None, false),
        (
            AgentKind::Claude,
            AgentState::Blocked,
            Some("Allow Bash: rm -rf dist?"),
            false,
        ),
        (AgentKind::Claude, AgentState::Done, None, true),
        (AgentKind::OpenCode, AgentState::Idle, None, false),
    ];
    update(cx, window, view, move |this, window, cx| {
        let connection = this.connection_mut(1).unwrap();
        for (pane_id, (kind, state, detail, unseen)) in panes.into_iter().zip(agents) {
            let agent = Some(AgentSnapshot {
                session_id: None,
                kind,
                state,
                detail: detail.map(Into::into),
            });
            for event in [
                SessionEvent::AgentChanged { pane_id, agent },
                SessionEvent::AgentUnseenChanged { pane_id, unseen },
            ] {
                connection.put_event(event).unwrap();
            }
        }
        this.toggle_tasks(window, cx);
    });
    shot(cx, window, directory, "11-tasks-agents");
    update(cx, window, view, |this, _, cx| {
        this.tasks_view_mut().tasks.prefs.density = TasksDensity::Compact;
        cx.notify();
    });
    shot(cx, window, directory, "11b-tasks-compact");
    update(cx, window, view, |this, _, cx| {
        this.tasks_view_mut().tasks.prefs.layout = TasksLayout::List;
        cx.notify();
    });
    shot(cx, window, directory, "11c-tasks-list");
    update(cx, window, view, move |this, window, cx| {
        this.select_task_card(1, blocked, false, window, cx)
    });
    shot(cx, window, directory, "11d-tasks-list-open");
    update(cx, window, view, |this, _, cx| {
        let prefs = &mut this.tasks_view_mut().tasks.prefs;
        prefs.layout = TasksLayout::Board;
        prefs.density = TasksDensity::Cards;
        cx.notify();
    });
    shot(cx, window, directory, "11e-tasks-board-open");
    update(cx, window, view, |this, _, cx| {
        this.tasks_view_mut().tasks.prefs.folded =
            TasksColumn::Done.bit() | TasksColumn::Idle.bit();
        cx.notify();
    });
    shot(cx, window, directory, "11f-tasks-folded");
    update(cx, window, view, |this, window, cx| {
        this.toggle_tasks(window, cx)
    });

    // The same Agents in the sidebar's section (ADR 0067, ADR 0074): by Workspace and
    // urgency, by state, and in the tree's order.
    for (name, by_state, tree_order) in [
        ("12-agents-section", false, false),
        ("12b-agents-by-state", true, false),
        ("12c-agents-tree-order", false, true),
    ] {
        update(cx, window, view, move |this, _, cx| {
            this.main_view_mut().sidebars.agents_order = super::left_sidebar::AgentsOrder {
                by_state,
                tree_order,
            };
            cx.notify();
        });
        shot(cx, window, directory, name);
    }
    update(cx, window, view, |this, _, cx| {
        this.main_view_mut().sidebars.agents_order = Default::default();
        cx.notify();
    });

    // Pinned (ADR 0103): the first Workspace, which keeps its place, and the idle Agent,
    // which heads the section after the Workspace with the Blocked one.
    let first_workspace = cx.read(|app| {
        let session = view.read(app).connection(1).unwrap().session().unwrap();
        session.workspace_for_pane(first_pane).unwrap().id()
    });
    let pin = |admin: &mut ClientConnection, pinned| {
        for command in [
            LayoutCommand::PinWorkspace {
                workspace_id: first_workspace,
                pinned,
            },
            LayoutCommand::PinPane {
                pane_id: idle,
                pinned,
            },
        ] {
            admin.layout(command).unwrap().unwrap();
        }
    };
    pin(admin, true);
    wait(cx, "the pins arrived", |app| {
        let session = view.read(app).connection(1).unwrap().session().unwrap();
        session.pane(idle).is_some_and(|pane| pane.pinned())
            && session.workspace(first_workspace).unwrap().pinned()
    });
    shot(cx, window, directory, "12d-agents-pinned");
    pin(admin, false);
    wait(cx, "the pins left", |app| {
        let session = view.read(app).connection(1).unwrap().session().unwrap();
        !session.workspace(first_workspace).unwrap().pinned()
    });
    agent_menu(cx, window, view, admin, done, directory);
}

/// An Agent row's menu (ADR 0118) on a finished Agent already looked at, then its Rename
/// and Close dialogs, the Agent named and its Workspace holding a second Pane.
fn agent_menu(
    cx: &mut VisualTestAppContext,
    window: AnyWindowHandle,
    view: &Entity<Condr>,
    admin: &mut ClientConnection,
    pane_id: PaneId,
    directory: &std::path::Path,
) {
    let unseen = |cx: &mut VisualTestAppContext, unseen| {
        update(cx, window, view, move |this, _, cx| {
            let connection = this.connection_mut(1).unwrap();
            let event = SessionEvent::AgentUnseenChanged { pane_id, unseen };
            connection.put_event(event).unwrap();
            cx.notify();
        });
        settle(cx, window);
    };
    unseen(cx, false);
    // The Settings shown earlier still asks this Server, which cannot pair, for its devices
    // as the clock moves; its refusal is not the shot.
    let shot = |cx: &mut VisualTestAppContext, name| {
        cx.update_window(window, |_, window, cx| window.clear_notifications(cx))
            .unwrap();
        shot(cx, window, directory, name);
    };
    let appearance = cx.read(|app| view.read(app).appearance);
    for (light, name) in [(false, "12e-agent-menu"), (true, "12e-agent-menu-light")] {
        if light {
            cx.update(|cx| apply_appearance(Appearance::Light, None, cx));
        }
        cx.simulate_event(
            window,
            MouseDownEvent {
                button: MouseButton::Right,
                position: point(px(120.), px(728.)),
                modifiers: Modifiers::default(),
                click_count: 1,
                first_mouse: false,
            },
        );
        settle(cx, window);
        shot(cx, name);
        cx.simulate_keystrokes(window, "escape");
    }
    cx.update(|cx| apply_appearance(appearance, None, cx));

    let rename = |admin: &mut ClientConnection, name: &str| {
        let name = name.to_owned();
        let command = LayoutCommand::RenamePane { pane_id, name };
        admin.layout(command).unwrap().unwrap();
    };
    rename(admin, "Fix the login redirect");
    wait(cx, "the name arrived", |app| {
        let model = &view.read(app).connection(1).unwrap().model;
        model.pane_name(pane_id).is_some()
    });
    update(cx, window, view, |this, window, cx| {
        this.prompt_rename_agent_on(1, pane_id, window, cx)
    });
    wait_for_dialog(cx, window);
    shot(cx, "12f-agent-rename");
    close_dialog(cx, window);

    let Ok(Ok(LayoutResult::PaneCreated { pane_id: split })) =
        admin.layout(LayoutCommand::SplitPane {
            pane_id,
            direction: SplitDirection::Horizontal,
            focus: false,
        })
    else {
        panic!("expected a Pane");
    };
    let arrived = |app: &App, expected| {
        let session = view.read(app).connection(1).unwrap().session().unwrap();
        session.pane(split).is_some() == expected
    };
    wait(cx, "the second Pane arrived", |app| arrived(app, true));
    update(cx, window, view, |this, window, cx| {
        this.close_agent_on(1, pane_id, window, cx)
    });
    wait_for_dialog(cx, window);
    shot(cx, "12g-agent-close");
    close_dialog(cx, window);

    let close = LayoutCommand::ClosePane { pane_id: split };
    admin.layout(close).unwrap().unwrap();
    wait(cx, "the second Pane left", |app| arrived(app, false));
    rename(admin, "");
    unseen(cx, true);
}

/// Git Graph (ADR 0079) on a repository with a merged branch, one left open, a tag and an
/// origin a commit behind: every branch with a commit selected, in dark and light. The
/// Workspace closes again, so the shots after it are as before.
fn git_graph(
    cx: &mut VisualTestAppContext,
    window: AnyWindowHandle,
    view: &Entity<Condr>,
    admin: &mut ClientConnection,
    root: &std::path::Path,
    directory: &std::path::Path,
) {
    let repository = root.join("condr-graph");
    std::fs::create_dir_all(&repository).unwrap();
    let time = std::cell::Cell::new(1_795_000_000u64);
    let git = |args: &[&str], author: &str, time: u64| {
        let date = format!("@{time} +0800");
        let output = std::process::Command::new("git")
            .arg("-C")
            .arg(&repository)
            .args(args)
            .env("GIT_AUTHOR_NAME", author)
            .env(
                "GIT_AUTHOR_EMAIL",
                format!("{}@example.com", author.to_lowercase()),
            )
            .env("GIT_COMMITTER_NAME", author)
            .env(
                "GIT_COMMITTER_EMAIL",
                format!("{}@example.com", author.to_lowercase()),
            )
            .env("GIT_AUTHOR_DATE", &date)
            .env("GIT_COMMITTER_DATE", &date)
            .output()
            .unwrap();
        assert!(output.status.success(), "git {args:?}: {output:?}");
    };
    let commit = |file: &str, message: &str, author: &str| {
        time.set(time.get() + 3_000);
        let path = repository.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, format!("{message}\n")).unwrap();
        git(&["add", "-A"], author, time.get());
        git(&["commit", "-q", "-m", message], author, time.get());
    };
    git(&["init", "-q", "-b", "main"], "Ada", 0);
    git(&["config", "user.email", "ada@example.com"], "Ada", 0);
    commit("README.md", "Initial commit", "Ada");
    commit("src/parser.rs", "Add the parser", "Ada");
    git(&["checkout", "-q", "-b", "feat/search"], "Ada", time.get());
    commit(
        "src/search/index.rs",
        "Search: index the documents",
        "Grace",
    );
    commit(
        "src/search/rank.rs",
        "Search: rank results by recency",
        "Grace",
    );
    git(&["checkout", "-q", "main"], "Ada", time.get());
    commit("build.rs", "Fix the build on Windows", "Linus");
    time.set(time.get() + 3_000);
    git(
        &[
            "merge",
            "-q",
            "--no-ff",
            "-m",
            "Merge branch 'feat/search'",
            "feat/search",
        ],
        "Ada",
        time.get(),
    );
    git(&["checkout", "-q", "-b", "fix/login"], "Ada", time.get());
    commit(
        "src/login.rs",
        "Login: keep the session across restarts",
        "Grace",
    );
    git(&["checkout", "-q", "main"], "Ada", time.get());
    commit("CHANGELOG.md", "Release 1.2", "Ada");
    git(&["tag", "-a", "v1.2", "-m", "1.2"], "Ada", time.get());
    commit("src/parser.rs", "Parser: accept trailing commas", "Ada");
    git(
        &["update-ref", "refs/remotes/origin/main", "main~1"],
        "Ada",
        time.get(),
    );
    git(
        &["update-ref", "refs/remotes/origin/fix/login", "fix/login"],
        "Ada",
        time.get(),
    );

    let LayoutResult::WorkspaceCreated { workspace_id, .. } = admin
        .layout(LayoutCommand::CreateWorkspace {
            root_directory: repository.clone(),
            name: None,
        })
        .unwrap()
        .unwrap()
    else {
        panic!("expected a Workspace");
    };
    wait(cx, "the repository's Git snapshot", |app| {
        view.read(app).serves_git_history(1, workspace_id)
    });
    update(cx, window, view, move |this, window, cx| {
        this.open_git_graph(1, workspace_id, window, cx);
    });
    let tab = |app: &App| {
        view.read(app)
            .connection(1)
            .and_then(ServerConnection::session)
            .and_then(|session| session.viewer_pane(workspace_id, ViewerKind::GitGraph))
            .map(|(_, pane)| pane.id())
    };
    wait(cx, "the Git Graph Pane", |app| tab(app).is_some());
    let pane_id = cx.read(|app| tab(app)).unwrap();
    // `HEAD`'s commits until the Branch filter is cleared; every branch shows the graph.
    update(cx, window, view, move |this, _, cx| {
        this.show_every_git_graph_branch(1, pane_id, cx);
    });
    wait(cx, "the commits loaded", |app| {
        view.read(app).git_graph_subjects(1, pane_id, app).len() == 9
    });
    // The merge, selected, with its details and the branches it is on.
    update(cx, window, view, move |this, _, cx| {
        if let Some(table) = this.git_graph_table(1, pane_id) {
            table.update(cx, |table, cx| table.set_selected_row(3, cx));
        }
    });
    wait(cx, "the commit's details", |app| {
        view.read(app)
            .connection(1)
            .is_some_and(|connection| connection.git_log.knows_commit_branches())
    });
    shot(cx, window, directory, "05g-git-graph");
    let appearance = cx.read(|app| view.read(app).appearance);
    cx.update(|cx| apply_appearance(Appearance::Light, None, cx));
    shot(cx, window, directory, "05h-git-graph-light");
    cx.update(|cx| apply_appearance(appearance, None, cx));

    // A commit's file in the Diff Pane, merged beside Git Graph (ADR 0078).
    update(cx, window, view, move |this, window, cx| {
        let commit = match this
            .connection(1)
            .unwrap()
            .git_log
            .graph
            .log(pane_id)
            .unwrap()
        {
            Ok(log) => log.commits[5].clone(),
            Err(error) => panic!("the log failed: {error}"),
        };
        if let Some(table) = this.git_graph_table(1, pane_id) {
            table.update(cx, |table, cx| table.set_selected_row(5, cx));
        }
        this.show_commit_diff(
            1,
            workspace_id,
            commit,
            RelativePathBuf::from("src/search/rank.rs"),
            window,
            cx,
        );
    });
    let diff_tab = |app: &App| {
        view.read(app)
            .connection(1)
            .and_then(ServerConnection::session)
            .and_then(|session| session.viewer_pane(workspace_id, ViewerKind::Diff))
            .map(|(tab, _)| tab.id())
    };
    wait(cx, "the Diff Pane", |app| diff_tab(app).is_some());
    let diff = cx.read(|app| diff_tab(app)).unwrap();
    admin
        .layout(LayoutCommand::MoveTabInto {
            tab_id: diff,
            target_pane_id: pane_id,
            side: condr_core::PaneDirection::Right,
        })
        .unwrap()
        .unwrap();
    wait(cx, "the Diff beside Git Graph", |app| {
        diff_tab(app).is_some_and(|tab| tab != diff)
    });
    let graph_tab = cx.read(|app| diff_tab(app)).unwrap();
    update(cx, window, view, move |this, window, cx| {
        this.show_view(1, workspace_id, Some(graph_tab));
        this.rebuild_dock(window, cx);
        cx.notify();
    });
    wait(cx, "the commit's diff", |app| {
        view.read(app)
            .diff_pane
            .viewers
            .values()
            .any(|viewer| viewer.patch.contains("+Search: rank"))
    });
    shot(cx, window, directory, "05i-git-graph-beside-diff");
    change_trees(cx, window, view, &repository, workspace_id, directory);
    // New Worktree on the same repository (ADR 0087): a new branch from `main`, and the
    // repository's own setup, its include file copied and its unapproved setup, every line of it, not run.
    std::fs::write(
        repository.join("condr.toml"),
        "[worktree]\nsetup = \"\"\"\npnpm install --frozen-lockfile\npnpm db:migrate\n\"\"\"\n",
    )
    .unwrap();
    std::fs::write(repository.join(".worktreeinclude"), ".env\n").unwrap();
    update(cx, window, view, move |this, window, cx| {
        this.prompt_create_worktree_on(1, workspace_id, None, window, cx)
    });
    wait(cx, "the branches and settings listed", |app| {
        let condr = view.read(app);
        condr.listed_branches(1, workspace_id).is_some()
            && condr
                .connection(1)
                .is_some_and(|connection| connection.repositories.settings(workspace_id).is_some())
    });
    cx.update_window(window, |_, window, cx| {
        let form = view
            .read(cx)
            .new_worktree
            .clone()
            .expect("the form is open");
        form.borrow_mut().setup_open = true;
        let branch = form.borrow().branch.clone();
        branch.update(cx, |input, cx| input.focus(window, cx));
    })
    .unwrap();
    cx.simulate_input(window, "fix/search-ranking");
    cx.run_until_parked();
    shot(cx, window, directory, "05j-create-worktree");
    // As a Chat (ADR 0115), and where no Agent that can have one is installed.
    for (agent, name) in [
        (AgentKind::Claude, "05j2-create-worktree-chat"),
        (AgentKind::Pi, "05j3-create-worktree-no-chat"),
    ] {
        update(cx, window, view, move |this, _, cx| {
            let opens = match agent {
                AgentKind::Claude => new_chat::OpensAs::Chat,
                _ => new_chat::OpensAs::Terminal,
            };
            this.connection_mut(1).unwrap().agents.on_path = Some(vec![agent]);
            this.new_worktree.as_ref().unwrap().borrow_mut().opens = opens;
            cx.notify();
        });
        each_look(cx, window, view, directory, name, &|_| {});
    }
    close_dialog(cx, window);
    // The Run widget (ADR 0088): one configuration running in its Tab, ⟳ and ■ beside the
    // picked one, and the dropdown open over them.
    std::fs::write(
        repository.join("condr.toml"),
        "[run]\ndev = \"pnpm dev\"\ntest = \"pnpm test --watch\"\nlogs = \"tail -F build.log\"\n",
    )
    .unwrap();
    let LayoutResult::TabCreated {
        tab_id: logs_tab, ..
    } = admin
        .layout(LayoutCommand::RunCommand {
            workspace_id,
            name: "logs".into(),
            command: "tail -F build.log".into(),
            approve: true,
            restart: false,
        })
        .unwrap()
        .unwrap()
    else {
        panic!("the configuration runs in a Tab");
    };
    update(cx, window, view, move |this, _, cx| {
        this.request_repository_settings(1, workspace_id);
        cx.notify();
    });
    wait(cx, "the configuration runs", |app| {
        let condr = view.read(app);
        condr
            .run_settings(1, workspace_id)
            .is_some_and(|settings| settings.run.len() == 3)
            && condr
                .run_tabs(1, workspace_id)
                .iter()
                .any(|(_, tab)| tab.running)
    });
    update(cx, window, view, move |this, window, cx| {
        let picked = this
            .run_settings(1, workspace_id)
            .unwrap()
            .repository
            .clone();
        this.select_run(1, picked, "logs".into(), cx);
        this.prompt_run(window, cx);
    });
    shot(cx, window, directory, "05k-run-widget");
    // Run Configurations, IDEA's dialog, on the picked one.
    update(cx, window, view, move |this, window, cx| {
        let picked = this
            .run_settings(1, workspace_id)
            .unwrap()
            .repository
            .clone();
        this.select_run(1, picked, "dev".into(), cx);
        this.open_run_configurations(1, workspace_id, window, cx)
    });
    wait(cx, "the configurations listed", |app| {
        view.read(app)
            .run
            .configurations
            .as_ref()
            .is_some_and(|dialog| dialog.editor.read(app).is_loaded())
    });
    wait_for_dialog(cx, window);
    shot(cx, window, directory, "05l-run-configurations");
    close_dialog(cx, window);
    admin
        .layout(LayoutCommand::CloseTab { tab_id: logs_tab })
        .unwrap()
        .unwrap();
    // Remove Worktree names what it would take and run first (ADR 0085).
    std::fs::write(
        repository.join("condr.toml"),
        "[worktree]\nteardown = \"docker compose down\"\n",
    )
    .unwrap();
    git(&["add", "condr.toml"], "Grace", time.get());
    git(
        &["commit", "-q", "-m", "Declare the teardown"],
        "Grace",
        time.get(),
    );
    let LayoutResult::WorkspaceCreated {
        workspace_id: worktree_id,
        ..
    } = admin
        .layout(LayoutCommand::CreateWorktree {
            parent_workspace_id: workspace_id,
            branch: "fix/ranking".into(),
            start: None,
            setup: condr_core::WorktreeSetup::IfApproved,
            folder: None,
            copy_include: true,
            chat: None,
        })
        .unwrap()
        .unwrap()
    else {
        panic!("the worktree opens");
    };
    let worktree_root = repository.with_extension("worktrees").join("fix-ranking");
    std::fs::write(worktree_root.join("notes.md"), "unsaved\n").unwrap();
    std::fs::write(worktree_root.join("scratch.rs"), "fn main() {}\n").unwrap();
    update(cx, window, view, move |this, window, cx| {
        this.confirm_remove_worktree_on(1, worktree_id, "fix-ranking".into(), window, cx)
    });
    wait(cx, "the removal previewed", |app| {
        view.read(app)
            .worktree_removal
            .dialog
            .as_ref()
            .is_some_and(|dialog| dialog.is_previewed())
    });
    wait_for_dialog(cx, window);
    shot(cx, window, directory, "05m-remove-worktree");
    close_dialog(cx, window);
    // Settings > Repositories, from the worktree's menu, on its repository (ADR 0086).
    std::fs::write(
        repository.join("condr.toml"),
        "[worktree]\nsetup = \"\"\"\npnpm install --frozen-lockfile\ncp \"$CONDR_REPOSITORY_ROOT/.env\" .\n\"\"\"\nteardown = \"docker compose down\"\n\n[run]\ndev = \"pnpm dev\"\ntest = \"pnpm test --watch\"\n",
    )
    .unwrap();
    std::fs::write(repository.join(".worktreeinclude"), ".env\n.env.local\n").unwrap();
    update(cx, window, view, move |this, window, cx| {
        this.open_repository_settings(1, worktree_id, window, cx)
    });
    wait(cx, "the repository's settings read", |app| {
        view.read(app)
            .connection(1)
            .and_then(|connection| connection.repositories.settings(workspace_id))
            .is_some()
    });
    // Settings covers the main window (ADR 0089), its Device a remote one over TCP. It asked
    // this Server, which keeps no paired devices, for them; its refusal is not the shot.
    cx.update_window(window, |_, window, cx| window.clear_notifications(cx))
        .unwrap();
    let settings_view = cx
        .read(|app| view.read(app).settings.clone())
        .expect("Settings opened");
    // The list of the Device's repositories, then the one the menu opened (ADR 0086).
    cx.update(|cx| {
        settings_view.update(cx, |this, cx| {
            this.go_to(SettingsTarget::Page(SettingsPageId::Repositories), cx)
        })
    });
    cx.run_until_parked();
    shot(cx, window, directory, "05n-repositories");
    cx.update(|cx| {
        settings_view.update(cx, |this, cx| {
            this.go_to(SettingsTarget::Repository(1, workspace_id), cx)
        })
    });
    wait(cx, "the repository's editor shows", |app| {
        settings_view.read(app).repository_form.is_some()
    });
    // An edit not saved yet, so Save under it is live.
    cx.update_window(window, |_, window, cx| {
        settings_view.update(cx, |this, cx| {
            if let Some(form) = &this.repository_form {
                form.setup.update(cx, |state, cx| {
                    state.set_value(
                        "pnpm install --frozen-lockfile\ncp \"$CONDR_REPOSITORY_ROOT/.env\" .\npnpm db:migrate",
                        window,
                        cx,
                    )
                });
            }
            cx.notify();
        })
    })
    .unwrap();
    cx.run_until_parked();
    shot(cx, window, directory, "05n-repository-settings");
    let appearance = cx.read(|app| view.read(app).appearance);
    cx.update(|cx| apply_appearance(Appearance::Light, None, cx));
    shot(cx, window, directory, "05n-repository-settings-light");
    cx.update(|cx| apply_appearance(appearance, None, cx));
    // Its run configurations, the Run Configurations dialog's editor (ADR 0088).
    for _ in 0..4 {
        cx.simulate_event(
            window,
            ScrollEvent {
                position: point(px(900.), px(400.)),
                delta: ScrollDelta::Pixels(point(px(0.), px(-400.))),
                ..ScrollEvent::default()
            },
        );
        cx.run_until_parked();
    }
    shot(cx, window, directory, "05o-repository-run-configurations");
    // Leaving with that edit asks first.
    update(cx, window, view, |this, window, cx| {
        this.close_settings(window, cx)
    });
    wait_for_dialog(cx, window);
    shot(cx, window, directory, "05p-settings-leave");
    cx.update(|cx| apply_appearance(Appearance::Light, None, cx));
    shot(cx, window, directory, "05p-settings-leave-light");
    cx.update(|cx| apply_appearance(appearance, None, cx));
    close_dialog(cx, window);
    // An App page, the same whichever Device is picked.
    cx.update_window(window, |_, _, cx| {
        settings_view.update(cx, |this, cx| {
            this.go_to(SettingsTarget::Page(SettingsPageId::Appearance), cx)
        })
    })
    .unwrap();
    cx.run_until_parked();
    shot(cx, window, directory, "05q-settings-appearance");
    cx.update(|cx| apply_appearance(Appearance::Light, None, cx));
    shot(cx, window, directory, "05q-settings-appearance-light");
    cx.update(|cx| apply_appearance(appearance, None, cx));
    in_chinese(cx, window, view, |cx| {
        shot(cx, window, directory, "05q-settings-appearance-zh")
    });
    for (size, name) in [
        (10., "05q-settings-appearance-smallest"),
        (24., "05q-settings-appearance-largest"),
        (FontSetting::DEFAULT_SIZE, ""),
    ] {
        let font = FontSetting {
            size,
            ..FontSetting::default()
        };
        update(cx, window, view, |this, _, cx| {
            this.set_font(FontUse::Interface, font, cx)
        });
        if !name.is_empty() {
            shot(cx, window, directory, name);
        }
    }
    // Settings > Terminal & Chat, how both behave.
    cx.update_window(window, |_, _, cx| {
        settings_view.update(cx, |this, cx| {
            this.go_to(SettingsTarget::Page(SettingsPageId::TerminalAndChat), cx)
        })
    })
    .unwrap();
    cx.run_until_parked();
    shot(cx, window, directory, "05q0-settings-terminal");
    cx.update(|cx| apply_appearance(Appearance::Light, None, cx));
    shot(cx, window, directory, "05q0-settings-terminal-light");
    cx.update(|cx| apply_appearance(appearance, None, cx));
    in_chinese(cx, window, view, |cx| {
        shot(cx, window, directory, "05q0-settings-terminal-zh")
    });
    // The search in the navigation's place, gone to a row and to a group (ADR 0108).
    let search = |cx: &mut VisualTestAppContext, query: &'static str, result: usize| {
        cx.update_window(window, |_, window, cx| {
            settings_view.update(cx, |this, cx| {
                this.search
                    .update(cx, |search, cx| search.set_value(query, window, cx));
                this.go_to_result(result, window, cx);
            })
        })
        .unwrap();
        cx.run_until_parked();
    };
    search(cx, "font size", 1);
    shot(cx, window, directory, "05q1-settings-search");
    cx.update(|cx| apply_appearance(Appearance::Light, None, cx));
    search(cx, "terminal", 0);
    shot(cx, window, directory, "05q1-settings-search-light");
    cx.update(|cx| apply_appearance(appearance, None, cx));
    in_chinese(cx, window, view, |cx| {
        search(cx, "终端 字号", 0);
        shot(cx, window, directory, "05q1-settings-search-zh")
    });
    search(cx, "next prompt", 0);
    shot(cx, window, directory, "05q2-settings-search-scrolled");
    search(cx, "nothing like it", 0);
    shot(cx, window, directory, "05q3-settings-search-nothing");
    search(cx, "", 0);
    // Settings > Sidebar (ADR 0091).
    cx.update_window(window, |_, _, cx| {
        settings_view.update(cx, |this, cx| {
            this.go_to(SettingsTarget::Page(SettingsPageId::Sidebar), cx)
        })
    })
    .unwrap();
    cx.run_until_parked();
    shot(cx, window, directory, "05r-settings-sidebar");
    cx.update(|cx| apply_appearance(Appearance::Light, None, cx));
    shot(cx, window, directory, "05r-settings-sidebar-light");
    cx.update(|cx| apply_appearance(appearance, None, cx));
    // Settings > External apps (ADR 0110): the editors found and the person's own, a file
    // manager's command refused, and the dialog that adds an editor.
    let mut before = None;
    update(cx, window, view, |this, _, cx| {
        let editor = |name: &str, command: &str| CustomEditor {
            name: name.into(),
            command: command.into(),
        };
        before = Some((
            std::mem::take(&mut this.custom_editors),
            this.open_targets.take(),
        ));
        this.custom_editors = vec![
            editor("Helix", "wezterm start hx"),
            editor(
                "Sublime Text",
                r#""/Applications/Sublime Text.app/Contents/SharedSupport/bin/subl" --new-window {path}"#,
            ),
        ];
        this.open_targets = Some(
            [
                ("Zed", OpenTargetIcon::Zed),
                ("VS Code", OpenTargetIcon::VsCode),
                ("IntelliJ IDEA", OpenTargetIcon::IntellijIdea),
            ]
            .map(|(name, icon)| {
                let command = OpenCommand::Program(PathBuf::new(), Vec::new());
                OpenTarget::new(name, name, icon, command)
            })
            .into(),
        );
        cx.notify();
    });
    cx.update_window(window, |_, _, cx| {
        settings_view.update(cx, |this, cx| {
            this.go_to(SettingsTarget::Page(SettingsPageId::ExternalApps), cx)
        })
    })
    .unwrap();
    let refuse = |cx: &mut VisualTestAppContext| {
        let command = "forklift -r".into();
        cx.update(|cx| super::settings::select_reveal_command(&settings_view, command, cx));
        cx.run_until_parked();
    };
    in_chinese(cx, window, view, |cx| {
        refuse(cx);
        shot(cx, window, directory, "05r4-settings-external-apps-zh")
    });
    refuse(cx);
    shot(cx, window, directory, "05r4-settings-external-apps");
    cx.update(|cx| apply_appearance(Appearance::Light, None, cx));
    shot(cx, window, directory, "05r4-settings-external-apps-light");
    cx.update(|cx| apply_appearance(appearance, None, cx));
    update(cx, window, view, |this, window, cx| {
        this.prompt_editor(None, window, cx)
    });
    cx.simulate_input(window, "Helix");
    cx.simulate_keystrokes(window, "enter");
    shot(cx, window, directory, "05r4-settings-external-apps-add");
    close_dialog(cx, window);
    cx.update(|cx| super::settings::select_reveal_command(&settings_view, "".into(), cx));
    update(cx, window, view, |this, _, cx| {
        (this.custom_editors, this.open_targets) = before.take().unwrap();
        cx.notify();
    });
    // Settings > General with a shell the Server refused (ADR 0109), by name and by a path
    // long enough to wrap.
    cx.update_window(window, |_, _, cx| {
        settings_view.update(cx, |this, cx| {
            this.go_to(SettingsTarget::Page(SettingsPageId::General), cx)
        })
    })
    .unwrap();
    let refuse = |cx: &mut VisualTestAppContext, shell: &'static str| {
        cx.update(|cx| super::settings::select_server_shell(&settings_view, shell.into(), cx));
        wait(cx, "the shell is refused", |app| {
            settings_view.read(app).shell_refused.is_some()
        });
    };
    in_chinese(cx, window, view, |cx| {
        refuse(cx, r"cmdd /k %OneDrive%\Apps\Cmder\vendor\init.bat");
        shot(cx, window, directory, "05r0-settings-shell-refused-zh")
    });
    refuse(
        cx,
        "/Users/someone/Library/Application-Support/Programs/nushell/bin/nu --login",
    );
    shot(cx, window, directory, "05r0-settings-shell-refused");
    // How a remote Device is reached (ADR 0113), topping its General page.
    cx.update_window(window, |_, _, cx| {
        settings_view.update(cx, |this, cx| {
            this.go_to(SettingsTarget::Page(SettingsPageId::General), cx)
        })
    })
    .unwrap();
    let measured = |cx: &mut VisualTestAppContext| {
        wait(cx, "the Device answered a Ping", |app| {
            let connection = view.read(app).connection(1).unwrap();
            super::device_details::LinkText::of(
                &connection.endpoint,
                &connection.details.link,
                Instant::now(),
            )
            .is_some_and(|link| link.latency != "—")
        })
    };
    measured(cx);
    machine_known(cx, view);
    shot(cx, window, directory, "05r0-settings-connection");
    let direct = PeerRoute::Direct("203.0.113.5:41641".into());
    as_peer_to_peer(cx, window, view, direct, Duration::from_millis(38), |cx| {
        cx.update(|cx| apply_appearance(Appearance::Light, None, cx));
        shot(cx, window, directory, "05r0-settings-connection-light");
        cx.update(|cx| apply_appearance(appearance, None, cx));
    });
    let relay = PeerRoute::Relay("la.relay.condr.dev".into());
    as_peer_to_peer(cx, window, view, relay, Duration::from_millis(180), |cx| {
        in_chinese(cx, window, view, |cx| {
            shot(cx, window, directory, "05r0-settings-connection-zh")
        });
    });
    // What outlives the GUI, and quitting once nothing does (ADR 0111). Only this machine's
    // own connection has either, and the one here is TCP.
    let mut endpoint = Endpoint::local("/tmp/condr.sock");
    let mut transfers = Vec::new();
    let mut swap = |cx: &mut VisualTestAppContext, state: Option<condr_core::AgentState>| {
        update(cx, window, view, |this, _, cx| {
            this.set_keep_running_after_quit(state.is_none(), cx);
            let connection = this.connection_mut(1).unwrap();
            std::mem::swap(&mut connection.endpoint, &mut endpoint);
            std::mem::swap(&mut connection.transfers, &mut transfers);
            let panes: Vec<_> = connection
                .session()
                .unwrap()
                .workspaces()
                .iter()
                .flat_map(|workspace| workspace.tabs())
                .flat_map(|tab| tab.panes())
                .map(|pane| pane.id())
                .take(2)
                .collect();
            for pane_id in panes {
                let agent = state.map(|state| AgentSnapshot {
                    session_id: None,
                    kind: AgentKind::Claude,
                    state,
                    detail: None,
                });
                connection
                    .put_event(SessionEvent::AgentChanged { pane_id, agent })
                    .unwrap();
            }
        });
    };
    swap(cx, Some(condr_core::AgentState::Working));
    shot(cx, window, directory, "05r0-settings-stop-on-quit");
    in_chinese(cx, window, view, |cx| {
        shot(cx, window, directory, "05r0-settings-stop-on-quit-zh");
        update(cx, window, view, |this, window, cx| {
            this.confirm_quit(Box::new(|_, _, _| {}), window, cx)
        });
        wait_for_dialog(cx, window);
        shot(cx, window, directory, "05r0-settings-quit-agents-zh");
        close_dialog(cx, window);
    });
    swap(cx, None);
    // Settings > Agent integrations, the Condr Skill above the hooks (ADR 0105).
    cx.update_window(window, |_, _, cx| {
        settings_view.update(cx, |this, cx| {
            this.go_to(SettingsTarget::Page(SettingsPageId::Agents), cx)
        })
    })
    .unwrap();
    wait(cx, "the Skill is reported", |app| {
        view.read(app).connection(1).is_some_and(|connection| {
            connection.agents.skill.is_some() && connection.agents.on_path.is_some()
        })
    });
    in_chinese(cx, window, view, |cx| {
        shot(cx, window, directory, "05r1-settings-agents-zh")
    });
    shot(cx, window, directory, "05r1-settings-agents");
    cx.update(|cx| apply_appearance(Appearance::Light, None, cx));
    shot(cx, window, directory, "05r1-settings-agents-light");
    cx.update(|cx| apply_appearance(appearance, None, cx));
    // Its end, where the Agents without hooks are.
    cx.simulate_event(
        window,
        ScrollEvent {
            position: point(px(800.), px(400.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(-4000.))),
            ..Default::default()
        },
    );
    in_chinese(cx, window, view, |cx| {
        shot(cx, window, directory, "05r1-settings-agents-end-zh")
    });
    // Settings > Pair device showing a pairing code (ADR 0098), both routes on.
    cx.update_window(window, |_, _, cx| {
        settings_view.update(cx, |this, cx| {
            this.go_to(SettingsTarget::Page(SettingsPageId::PairDevice), cx)
        })
    })
    .unwrap();
    let mut reach = (None, false);
    update(cx, window, view, |this, _, cx| {
        use condr_core::protocol::{Answer, ServerInvite};
        let connection = this.connection_mut(1).unwrap();
        reach = (
            connection.admin.running_listen.clone(),
            connection.admin.running_p2p,
        );
        connection.admin.running_listen = Some("0.0.0.0:2637".into());
        connection.admin.listen = connection.admin.running_listen.clone();
        connection.admin.running_p2p = true;
        connection.admin.p2p = true;
        let generation = connection.connect_generation;
        this.handle_incoming(
            1,
            generation,
            Incoming::Answer(Answer::CreateInvite {
                id: 1,
                request: (),
                outcome: Ok(ServerInvite {
                    code: Some("K7QF-2M9X".into()),
                    code_registered: true,
                    tcp: Some("tcp://key.secret@<host>:2637".into()),
                    p2p: Some("p2p://key.secret".into()),
                    expires_in_secs: 600,
                    hosts: vec!["192.168.1.20".into(), "studio.local".into()],
                }),
            }),
            cx,
        );
    });
    cx.run_until_parked();
    shot(cx, window, directory, "05r3-settings-pairing");
    cx.update(|cx| apply_appearance(Appearance::Light, None, cx));
    shot(cx, window, directory, "05r3-settings-pairing-light");
    cx.update(|cx| apply_appearance(appearance, None, cx));
    let direct = |cx: &mut VisualTestAppContext, tcp: bool| {
        cx.update_window(window, |_, _, cx| {
            settings_view.update(cx, |this, cx| {
                this.invite_tcp = tcp;
                cx.notify();
            })
        })
        .unwrap();
        cx.run_until_parked();
    };
    direct(cx, true);
    shot(cx, window, directory, "05r3-settings-pairing-direct");
    direct(cx, false);
    update(cx, window, view, |this, _, cx| {
        let connection = this.connection_mut(1).unwrap();
        (
            connection.admin.running_listen,
            connection.admin.running_p2p,
        ) = reach;
        connection.admin.listen = connection.admin.running_listen.clone();
        connection.admin.p2p = connection.admin.running_p2p;
        connection.admin.invite = None;
        cx.notify();
    });
    // Settings > About's Updates row (ADR 0097): a package downloading, then ready.
    let available = |package| {
        super::updates::UpdateState::Available(super::updates::AvailableUpdate {
            latest: "0.9.0".into(),
            name: "Condr 0.9.0".into(),
            package,
        })
    };
    update(cx, window, view, |this, _, cx| {
        this.updates
            .show(available(super::updates::PackageState::Downloading {
                received: 38 * 1024 * 1024,
                total: Some(90 * 1024 * 1024),
            }));
        cx.notify();
    });
    cx.update_window(window, |_, _, cx| {
        settings_view.update(cx, |this, cx| {
            let row = SettingPlace::update_status();
            this.go_to(SettingsTarget::Setting(SettingsPageId::About, row), cx)
        })
    })
    .unwrap();
    cx.run_until_parked();
    shot(cx, window, directory, "05r2-settings-update-downloading");
    update(cx, window, view, |this, _, cx| {
        this.updates
            .show(available(super::updates::PackageState::Ready(
                "condr-0.9.0-macos-arm64.dmg".into(),
            )));
        cx.notify();
    });
    cx.run_until_parked();
    shot(cx, window, directory, "05r2-settings-update-ready");
    cx.update(|cx| apply_appearance(Appearance::Light, None, cx));
    shot(cx, window, directory, "05r2-settings-update-ready-light");
    cx.update(|cx| apply_appearance(appearance, None, cx));
    update(cx, window, view, |this, _, cx| {
        this.updates.show(super::updates::UpdateState::Unknown);
        cx.notify();
    });
    // Licenses, opened from About (ADR 0117).
    cx.update_window(window, |_, _, cx| {
        settings_view.update(cx, |this, cx| {
            this.go_to(SettingsTarget::Page(SettingsPageId::Licenses), cx)
        })
    })
    .unwrap();
    cx.run_until_parked();
    shot(cx, window, directory, "05r3-settings-licenses");
    update(cx, window, view, |this, window, cx| {
        this.settings = None;
        this.show_page(ContentPage::Workspace, window, cx)
    });
    admin
        .layout(LayoutCommand::RemoveWorktree {
            workspace_id: worktree_id,
            force: true,
            delete_branch: true,
            teardown: condr_core::protocol::WorktreeTeardown::Skip,
        })
        .unwrap()
        .unwrap();
    admin
        .layout(LayoutCommand::CloseWorkspace { workspace_id })
        .unwrap()
        .unwrap();
    wait(cx, "the repository's Workspace closed", |app| {
        view.read(app)
            .connection(1)
            .and_then(ServerConnection::session)
            .is_some_and(|session| session.workspace(workspace_id).is_none())
    });
    // Settings asked this Server, which keeps no paired devices, for them; its refusal
    // is not what the later shots show.
    cx.update_window(window, |_, window, cx| window.clear_notifications(cx))
        .unwrap();
    // The sidebar with every row Settings > Sidebar hides hidden (ADR 0091, ADR 0094).
    let hidden = SidebarEntries {
        search: false,
        tasks: false,
        experts: false,
        ports: false,
    };
    update(cx, window, view, |this, _, cx| {
        this.set_sidebar_entries(hidden, cx)
    });
    shot(cx, window, directory, "05s-sidebar-rows-hidden");
    update(cx, window, view, |this, _, cx| {
        this.set_sidebar_entries(SidebarEntries::default(), cx)
    });
}

/// Waits until a dialog opened deferred is up and drawn.
/// The right sidebar's change trees (ADR 0102): Changes with its row of totals and buttons,
/// a commit's files under Git History's count, and Files on the file Locate in Files found.
/// The repository and the sidebar are left as they were.
fn change_trees(
    cx: &mut VisualTestAppContext,
    window: AnyWindowHandle,
    view: &Entity<Condr>,
    repository: &std::path::Path,
    workspace_id: WorkspaceId,
    directory: &std::path::Path,
) {
    use super::right_sidebar::RightSidebarView;
    let edited = ["src/parser.rs", "src/search/rank.rs"];
    let originals: Vec<String> = edited
        .iter()
        .map(|path| std::fs::read_to_string(repository.join(path)).unwrap())
        .collect();
    for path in edited {
        std::fs::write(repository.join(path), "Edited by an Agent\n").unwrap();
    }
    wait(cx, "the edits in Changes", |app| {
        view.read(app)
            .connection(1)
            .and_then(|connection| connection.model.workspace_git().get(&workspace_id))
            .is_some_and(|git| git.change_entries().count() == edited.len())
    });
    let show = move |shown: RightSidebarView| {
        move |this: &mut Condr, _: &mut Window, cx: &mut Context<Condr>| {
            let sidebar = this.workspace_view_mut(1, workspace_id).unwrap();
            sidebar.right_sidebar_open = true;
            sidebar.right_sidebar_view = Some(shown);
            cx.notify();
        }
    };
    update(cx, window, view, show(RightSidebarView::Changes));
    shot(cx, window, directory, "05i2-changes-toolbar");

    update(cx, window, view, show(RightSidebarView::GitHistory));
    wait(cx, "Git History loaded", |app| {
        view.read(app)
            .connection(1)
            .is_some_and(|connection| connection.git_log.history.log(workspace_id).is_some())
    });
    // The commit whose file the Diff Pane beside Git Graph shows.
    let id = cx.read(|app| {
        let connection = view.read(app).connection(1).unwrap();
        let log = connection.git_log.history.log(workspace_id).unwrap();
        log.as_ref()
            .unwrap()
            .commits
            .iter()
            .find(|commit| commit.subject == "Search: rank results by recency")
            .unwrap()
            .id
            .clone()
    });
    {
        let id = id.clone();
        update(cx, window, view, move |this, _, cx| {
            this.right_sidebar
                .git_history
                .selected_commits
                .insert((1, workspace_id), id.clone());
            cx.notify();
        });
    }
    wait(cx, "the commit's files", |app| {
        view.read(app).connection(1).is_some_and(|connection| {
            connection
                .git_log
                .commit(&(workspace_id, id.clone()))
                .is_some()
        })
    });
    shot(cx, window, directory, "05i3-git-history-files");

    update(cx, window, view, move |this, _, cx| {
        this.locate_in_files(
            1,
            workspace_id,
            RelativePathBuf::from("src/search/rank.rs"),
            cx,
        );
    });
    wait(cx, "the located file scrolled to", |app| {
        let condr = view.read(app);
        condr
            .right_sidebar
            .files
            .located
            .get(&(1, workspace_id))
            .is_some_and(|located| !located.reveal)
    });
    shot(cx, window, directory, "05i4-files-located");

    update(cx, window, view, move |this, _, cx| {
        this.right_sidebar.files.located.remove(&(1, workspace_id));
        this.right_sidebar
            .git_history
            .selected_commits
            .remove(&(1, workspace_id));
        this.workspace_view_mut(1, workspace_id)
            .unwrap()
            .right_sidebar_open = false;
        cx.notify();
    });
    for (path, original) in edited.iter().zip(originals) {
        std::fs::write(repository.join(path), original).unwrap();
    }
    wait(cx, "the edits undone", |app| {
        view.read(app)
            .connection(1)
            .and_then(|connection| connection.model.workspace_git().get(&workspace_id))
            .is_some_and(|git| git.change_entries().count() == 0)
    });
}

fn wait_for_dialog(cx: &mut VisualTestAppContext, window: AnyWindowHandle) {
    let deadline = Instant::now() + WAIT;
    loop {
        cx.run_until_parked();
        cx.advance_clock(Duration::from_millis(50));
        let open = cx
            .update_window(window, |_, window, cx| window.has_active_dialog(cx))
            .expect("the window is open");
        if open {
            // Its entrance animates in real time.
            settle(cx, window);
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for the dialog"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Closes the window's dialog, and lets it go, before the next shot is taken.
fn close_dialog(cx: &mut VisualTestAppContext, window: AnyWindowHandle) {
    cx.update_window(window, |_, window, cx| window.close_all_dialogs(cx))
        .expect("the window is open");
    let deadline = Instant::now() + WAIT;
    while cx
        .update_window(window, |_, window, cx| window.has_active_dialog(cx))
        .expect("the window is open")
    {
        assert!(Instant::now() < deadline, "timed out closing the dialog");
        settle(cx, window);
    }
}

fn local_path(root: &std::path::Path, name: &str) -> PathBuf {
    root.join("local").join(name)
}

fn update(
    cx: &mut VisualTestAppContext,
    window: AnyWindowHandle,
    view: &Entity<Condr>,
    change: impl FnOnce(&mut Condr, &mut Window, &mut Context<Condr>),
) {
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |this, cx| change(this, window, cx))
    })
    .expect("the window is open");
    cx.run_until_parked();
}

fn wait(cx: &mut VisualTestAppContext, what: &str, until: impl Fn(&App) -> bool) {
    let deadline = Instant::now() + WAIT;
    loop {
        cx.run_until_parked();
        if cx.read(|app| until(app)) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting until {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn shot(
    cx: &mut VisualTestAppContext,
    window: AnyWindowHandle,
    directory: &std::path::Path,
    name: &str,
) {
    let path = directory.join(format!("{name}.png"));
    capture(cx, window)
        .save(&path)
        .expect("the screenshot is written");
    eprintln!("{}", path.display());
}

/// A toast fades in from its first frame on the wall clock: draw it once, then let it land.
fn settle(cx: &mut VisualTestAppContext, window: AnyWindowHandle) {
    let _ = capture(cx, window);
    std::thread::sleep(Duration::from_millis(500));
}

fn capture(cx: &mut VisualTestAppContext, window: AnyWindowHandle) -> RgbaImage {
    // Let the repaint the change asked for land, and a frame or two of layout settle.
    // An offscreen window never answers an animation frame request on its own, and the
    // capture rasterizes the last frame drawn: draw one each round, or a dialog stays on
    // its entrance's first, transparent frame.
    for _ in 0..3 {
        cx.run_until_parked();
        cx.advance_clock(Duration::from_millis(120));
        std::thread::sleep(Duration::from_millis(30));
        cx.update_window(window, |_, window, cx| {
            window.refresh();
            _ = window.draw(cx);
        })
        .expect("the window is open");
    }
    cx.capture_screenshot(window)
        .expect("the window renders offscreen")
}
