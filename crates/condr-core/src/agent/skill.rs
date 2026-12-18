//! The Condr Skill, which lets an Agent drive Condr (ADR 0105). Condr writes the
//! `SKILL.md` it embeds into `condr/` under the shared user skills folder, which most
//! Agents read, and under the own folder of each Agent that reads one, while that Agent
//! is on PATH.

use super::AgentKind;
use super::hooks::HookTarget;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[cfg(feature = "runtime")]
mod install;

#[cfg(feature = "runtime")]
pub use install::{refresh, run};

/// The Skill as this `condr` describes itself: what `condr --skill` prints and what an
/// install writes.
pub const SKILL: &str = include_str!("../../../../skills/condr/SKILL.md");

/// The user skills folder an Agent reads the Skill from.
#[derive(Debug)]
pub enum SkillsFolder {
    /// `~/.agents/skills`, which every supported Agent reads but two.
    Shared,
    /// A folder of its own on `target`'s machine.
    Own(fn(&HookTarget) -> PathBuf),
}

impl SkillsFolder {
    /// The folder on `target`'s machine.
    pub fn path(&self, target: &HookTarget) -> PathBuf {
        match self {
            Self::Shared => target.home.join(".agents").join("skills"),
            Self::Own(path) => path(target),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SkillState {
    /// Every copy due holds the embedded text.
    Installed,
    /// A copy due differs or is missing while another exists.
    Outdated,
    /// No copy exists anywhere.
    Missing,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SkillAction {
    Install,
    Uninstall,
    Status,
}

/// The Skill in the folder one Agent on PATH reads.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct AgentSkillState {
    pub agent: AgentKind,
    /// The `SKILL.md` that Agent reads.
    pub path: PathBuf,
    pub state: SkillState,
}

/// What one action left behind: the Skill's state overall, and in the folder each Agent on
/// PATH reads, in the order PATH discovery found them.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct SkillReport {
    pub state: SkillState,
    pub agents: Vec<AgentSkillState>,
}
