use super::*;
use condr_core::AgentKind;
use condr_core::agent_skill::{SkillAction, SkillReport, SkillState};
use condr_core::protocol::{AgentRequest, AgentSkill};

/// Only this child sees the fixture home and PATH, so parallel tests and the real user's
/// skills folders never do. `dirs` reads `HOME` on Unix only.
#[test]
fn a_paired_device_installs_reports_and_removes_the_skill_on_the_servers_machine() {
    let home = std::env::temp_dir().join(format!(
        "condr-server-skill-{}-{}",
        std::process::id(),
        unique_suffix()
    ));
    let bin = home.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let claude = bin.join("claude");
    std::fs::write(&claude, "#!/bin/sh\n").unwrap();
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "server::tests::skill::skill_server_child",
            "--nocapture",
        ])
        .env("HOME", &home)
        .env("PATH", &bin)
        .env_remove("CLAUDE_CONFIG_DIR")
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(home);
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
#[ignore = "spawned by the isolated Skill test"]
fn skill_server_child() {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap());
    let server =
        BoundServer::bind(ServerConfig::ephemeral_tcp("127.0.0.1:0".parse().unwrap()).unwrap())
            .unwrap();
    let tcp = server.endpoint().clone();
    let handle = server.handle();
    let thread = thread::spawn(move || server.run());
    // Settings asks for a remote Device's Skill as for this machine's (ADR 0038).
    let mut paired = ClientConnection::connect_overview(&tcp, "paired").unwrap();
    let mut skill = |action| -> SkillReport {
        match paired
            .call(AgentRequest::AgentSkill(AgentSkill { action }))
            .unwrap()
        {
            Answer::AgentSkill {
                outcome: Ok(report),
                ..
            } => report,
            other => panic!("{other:?}"),
        }
    };
    let shared = home.join(".agents/skills/condr/SKILL.md");
    let own = home.join(".claude/skills/condr/SKILL.md");

    let status = skill(SkillAction::Status);
    assert_eq!(status.state, SkillState::Missing);
    assert_eq!(status.agents.len(), 1);
    assert_eq!(
        (status.agents[0].agent, status.agents[0].state),
        (AgentKind::Claude, SkillState::Missing)
    );
    assert!(!home.join(".agents").exists(), "a status wrote");

    let installed = skill(SkillAction::Install);
    assert_eq!(installed.state, SkillState::Installed);
    assert_eq!(installed.agents[0].path, own);
    for path in [&shared, &own] {
        assert_eq!(
            std::fs::read_to_string(path).unwrap(),
            condr_core::agent_skill::SKILL
        );
    }

    assert_eq!(skill(SkillAction::Uninstall).state, SkillState::Missing);
    assert!(!shared.exists() && !own.exists());
    handle.stop();
    drop(paired);
    thread.join().unwrap().unwrap();
}
