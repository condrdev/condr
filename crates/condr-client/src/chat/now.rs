//! What can be done in a Chat now, which every Client draws by and none works out itself.

use super::ChatModel;
use condr_core::chat::{ChatPhase, ChatProblem, Entry};

impl ChatModel {
    /// What keeps its process from running.
    pub fn problem(&self) -> Option<&ChatProblem> {
        match &self.state.phase {
            ChatPhase::Problem(problem) => Some(problem),
            _ => None,
        }
    }

    /// The problem that is shown in place of the whole Chat.
    pub fn problem_page(&self) -> Option<&ChatProblem> {
        self.problem().filter(|problem| problem.kind.fills_page())
    }

    /// Whether a message can go anywhere.
    pub fn can_write(&self) -> bool {
        self.problem()
            .is_none_or(|problem| problem.kind.can_write())
    }

    /// Whether a message can join the Turn under way, or the one its Agent is about to begin.
    /// A command never does.
    pub fn steers(&self) -> bool {
        // With neither a Turn nor a subagent at work, a message is on its way to the Agent.
        let begins = self.state.working && self.state.subagents.is_empty();
        self.offer.abilities.steer && (self.state.turn.is_some() || begins)
    }

    /// Whether a Request holds the Agent up until it is answered, as far as this build knows.
    pub fn is_held(&self) -> bool {
        self.state.requests.iter().any(|id| {
            let request = self.entry(id).and_then(Entry::request);
            request.is_none_or(|request| request.blocking)
        })
    }

    /// Whether the paused queue has a Continue: not beside that of the last Turn, which takes
    /// the queue along.
    pub fn queue_goes_on(&self) -> bool {
        self.queue.paused.is_some()
            && !self.queue.messages.is_empty()
            && self.can_write()
            && self.goes_on().is_none()
    }

    /// Whether the model in use takes images; one that is not known may.
    pub fn takes_images(&self) -> bool {
        let used = self.state.model.as_ref();
        let mut models = self.offer.models.iter();
        models
            .find(|model| Some(&model.id) == used)
            .is_none_or(|model| model.takes_images)
    }
}
