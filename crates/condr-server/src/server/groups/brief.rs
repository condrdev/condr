//! How a group chat works, as its Members read it once in each conversation (ADR 0120).

use condr_core::Team;
use std::fmt::Write as _;
use std::path::PathBuf;

/// For the Leader of a group chat that an Agent started.
pub(super) const REQUESTER: &str = "\nAn Agent outside the group asked for this work, and hears \
     only your first answer to each of its messages. When the work ends later than that, post what \
     came of it with `condr team send \"…\" --to requester`.\n";

/// For the Member `name` of `role`, among `members`, each by its name and its Role.
pub(super) fn about<'a>(
    team: &Team,
    name: &str,
    role: &str,
    members: impl Iterator<Item = (&'a str, &'a str)>,
    task: Option<&(String, PathBuf)>,
) -> String {
    let own = team.role(role);
    let leads = own.is_some_and(|role| role.leader);
    let mut text = format!(
        "You are {name}, a Member of the Team \"{}\", in a group chat in Condr. The person whose \
         group it is writes as `user`.\n",
        team.name
    );
    if leads {
        text.push_str(
            "You lead: a message that names nobody comes to you. Do small things yourself, ask the \
             others for the rest, and tell the user what came of it.\n",
        );
    }
    if !team.description.trim().is_empty() {
        let _ = writeln!(text, "The Team: {}", team.description.trim());
    }
    text.push_str("\nThe Members:\n");
    for (member, role) in members {
        let role = team.role(role);
        let agent = role.map_or("an Agent", |role| role.agent.label());
        let description = role.map_or("", |role| role.description.trim());
        let you = if member == name { ", you" } else { "" };
        let _ = writeln!(text, "- @{member} ({agent}{you}): {description}");
    }
    text.push_str(
        "\nHow it works:\n\
         - Your last answer of a turn is posted in the group by itself and goes to whoever asked \
         you. Nothing else of your work is, so say there all they need.\n\
         - Write @name in it to ask a Member something, @all to ask everyone: they are woken with \
         it, and what they answer comes to you as your next message. Do not wait for it or look \
         for it; end your turn. A name without the @ wakes nobody.\n\
         - Answer only NO_REPLY when nobody needs to hear anything. Do not thank or confirm.\n\
         - All of you work in the same folder at the same time. Say which files are whose.\n\
         - `condr team log` prints what was said. `condr team send \"…\" --to <name>` posts before \
         your turn ends, `--to user` for the person.\n",
    );
    if leads {
        let _ = writeln!(
            text,
            "- `condr team member add <role>` brings in one more of a Role, {} Members at most.",
            team.places()
        );
    }
    if let Some((title, file)) = task {
        let file = file.display();
        let _ = writeln!(
            text,
            "\nThis Workspace is for the Task \"{title}\": {file} says what it is."
        );
    }
    let prompt = own.map_or("", |role| role.prompt.trim());
    if !prompt.is_empty() {
        let _ = writeln!(text, "\nYour Role:\n{prompt}");
    }
    text
}
