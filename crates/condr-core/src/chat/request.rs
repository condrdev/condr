//! What an Agent waits for before it goes on, and how it is answered.

use super::{EntryId, Sender, ToolCategory, ToolDiff};
use serde::Serialize;
use std::collections::BTreeMap;

/// A permission request, a question or a plan review, with the vendor's options in the
/// vendor's order.
#[derive(Clone, Debug, PartialEq)]
pub struct RequestContent {
    pub kind: RequestKind,
    /// Empty for a question, whose options are each question's own.
    pub options: Vec<RequestOption>,
    /// Whether the Agent stands still until it is answered. Codex's question in a message and
    /// its plan do not hold it, and a new message passes them over.
    pub blocking: bool,
    pub state: RequestState,
}

impl RequestContent {
    pub fn is_waiting(&self) -> bool {
        self.state == RequestState::Waiting
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum RequestKind {
    Permission {
        category: ToolCategory,
        /// The tool's own name.
        tool: String,
        title: String,
        /// Why the Agent wants it, as it says.
        reason: Option<String>,
        /// The whole command, or the arguments as the CLI gave them.
        input: String,
        diffs: Vec<ToolDiff>,
        /// The tool call it is for.
        call: Option<EntryId>,
    },
    Question {
        /// What stands above the questions, such as an MCP server's own words.
        message: Option<String>,
        questions: Vec<Question>,
    },
    /// Markdown, whole.
    PlanReview { plan: String },
    /// A newer Server's: shown by the Entry's summary, and only a newer Client answers it.
    Unknown,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Question {
    pub id: String,
    /// A word or two naming it.
    pub header: Option<String>,
    pub text: String,
    pub options: Vec<QuestionOption>,
    /// Several of `options` may be chosen.
    pub multiple: bool,
    /// One's own words are taken, beside `options` or in their place.
    pub own_words: bool,
    pub format: QuestionFormat,
    /// Masked as it is typed, and kept nowhere.
    pub secret: bool,
    pub required: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct QuestionOption {
    /// What the answer carries for it.
    pub id: String,
    pub label: String,
    pub description: Option<String>,
    /// Markdown to compare the options by.
    pub preview: Option<String>,
}

/// What one's own words must read as. Unknown values decode to `Text`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum QuestionFormat {
    Text,
    Number,
    Integer,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RequestOption {
    pub id: String,
    pub meaning: OptionMeaning,
    /// The vendor's own words; `None` where it has none, and a Client writes them from
    /// `meaning`.
    pub label: Option<String>,
    /// What an option that allows or denies for good would add.
    pub rule: Option<AllowRule>,
}

/// Unknown values decode to `Other`, which a Client offers by its label only.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OptionMeaning {
    AllowOnce,
    AllowAlways,
    /// Approves a plan and lets the edits it leads to go unasked.
    AllowWithEdits,
    DenyOnce,
    DenyAlways,
    Other,
}

impl OptionMeaning {
    pub const fn allows(self) -> bool {
        matches!(
            self,
            Self::AllowOnce | Self::AllowAlways | Self::AllowWithEdits
        )
    }

    pub const fn denies(self) -> bool {
        matches!(self, Self::DenyOnce | Self::DenyAlways)
    }
}

/// The rule "always allow" writes, as the CLI gives it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AllowRule {
    /// The rule itself, such as `Bash(cargo test:*)`.
    pub text: String,
    pub reach: RuleReach,
    /// Whether it holds for the same Agent in a terminal too.
    pub in_terminal: bool,
}

/// Unknown values decode to `Everywhere`, the widest.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleReach {
    /// This conversation only.
    Conversation,
    /// This folder, in the user's own settings for it.
    Folder,
    /// This folder, in the settings its repository shares.
    SharedFolder,
    Everywhere,
}

/// Unknown members decode to `Withdrawn`, so nothing is offered for it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RequestState {
    Waiting,
    Answered {
        outcome: RequestOutcome,
        by: Option<Sender>,
        /// The choice or the reason in plain words; empty for a secret.
        text: String,
    },
    /// Its Turn ended, or the Agent took it back.
    Withdrawn,
    /// This Server's adapter cannot carry it and said so to the Agent at once.
    Unsupported,
}

/// Unknown values decode to `Answered`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RequestOutcome {
    Allowed,
    AlwaysAllowed,
    Denied,
    /// A question's, or comments on a plan.
    Answered,
}

/// An answer to a Request.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RequestAnswer {
    /// The first option that allows this once.
    Allow,
    /// Denies it, turns the question away, or sends the plan back; with `reason` where the
    /// CLI takes one.
    Deny { reason: Option<String> },
    /// One of its options, by id.
    Option { id: String, reason: Option<String> },
    /// Each question's id with the options chosen, by id, or one's own words.
    Answers(BTreeMap<String, Vec<String>>),
}
