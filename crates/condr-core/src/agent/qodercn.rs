//! Qoder CLI CN, Qoder CLI's edition for mainland China: the same program with a command,
//! an account and a configuration folder of its own, so both can be installed.

use super::skill::SkillsFolder;
use super::{AcpSpec, AgentKind, AgentSpec, AgentSupport, InitialPrompt, TrustedFolders, qoder};

pub(super) const SPEC: AgentSpec = AgentSpec {
    id: "qodercn",
    label: "Qoder CLI CN",
    mark: "qoder.svg",
    brand_color: None,
    // `qodercn`, installed beside it, opens the IDE when its first argument is a path.
    executable: "qoderclicn",
    aliases: &[],
    packages: &["@qodercn-ai/qoderclicn"],
    resume: &["--resume", "{id}"],
    reports_at_startup: true,
    reads_kitty_keys: false,
    program_status: true,
    // A positional prompt runs once and exits.
    initial_prompt: InitialPrompt::Flag("-i"),
    start_flag: None,
    chat: qoder::chat(&ACP),
    support: AgentSupport::Full(qoder::hooks(|target| {
        target.env_dir("QODERCN_CONFIG_DIR", ".qoder-cn")
    })),
    install_url: "https://docs.qoder.cn/cli/installation",
    skills: SkillsFolder::Shared,
};

const ACP: AcpSpec = AcpSpec {
    agent: AgentKind::QoderCn,
    trusted_folders: Some(TrustedFolders {
        file: ".qoder-cn/settings.json",
        list: &["permissions", "trustDirectories"],
        below: true,
    }),
    ..qoder::ACP
};
