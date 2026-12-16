use super::*;
use crate::widgets::avatar::{avatar_initial, identity_color};
use crate::widgets::icons::{CondrIconName, agent_mark};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) enum SidebarIconTone {
    Muted,
    Success,
    Warning,
    Danger,
}

impl SidebarIconTone {
    pub(in crate::app) fn color(self, cx: &App) -> Hsla {
        match self {
            Self::Muted => cx.theme().muted_foreground,
            Self::Success => cx.theme().success,
            Self::Warning => cx.theme().warning,
            Self::Danger => cx.theme().danger,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) enum SidebarGlyph {
    Info,
    Circle,
    CircleFilled,
    Bell,
}

impl SidebarGlyph {
    pub(in crate::app) fn icon(self) -> Icon {
        match self {
            Self::Info => Icon::new(IconName::Info),
            Self::Circle => Icon::new(CondrIconName::Circle),
            Self::CircleFilled => Icon::new(CondrIconName::CircleFilled),
            Self::Bell => Icon::new(IconName::Bell),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) struct SidebarStatusVisual {
    pub(in crate::app) glyph: SidebarGlyph,
    pub(in crate::app) tone: SidebarIconTone,
    pub(in crate::app) key: &'static str,
    pub(in crate::app) label: &'static str,
}

/// Overrides the agent state while a BEL from this Pane is unseen.
pub(in crate::app) const BELL_SIDEBAR_STATUS: SidebarStatusVisual = SidebarStatusVisual {
    glyph: SidebarGlyph::Bell,
    tone: SidebarIconTone::Warning,
    key: "bell",
    label: "Bell",
};

/// A state at badge size: a glyph is a smudge here, so it is a plain dot in the tone's
/// color, fading in and out while working. Only the bell keeps its glyph, which a dot
/// could not say, and an unknown state shows nothing.
pub(in crate::app) fn status_badge(status: SidebarStatusVisual, cx: &App) -> Option<AnyElement> {
    let color = status.tone.color(cx);
    match status.glyph {
        SidebarGlyph::Info => None,
        SidebarGlyph::Bell => Some(
            status
                .glyph
                .icon()
                .size_2()
                .text_color(color)
                .into_any_element(),
        ),
        // A fade needs a sprite, which only an SVG paints.
        _ if status.key == "working" => Some(
            fading(
                svg()
                    .data(DOT)
                    .size(px(6.))
                    .flex_shrink_0()
                    .text_color(color),
            )
            .into_any_element(),
        ),
        _ => Some(
            div()
                .size(px(6.))
                .rounded_full()
                .bg(color)
                .into_any_element(),
        ),
    }
}

/// A filled circle as wide as its box, the badge's dot.
const DOT: &[u8] =
    br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 2 2"><circle cx="1" cy="1" r="1"/></svg>"#;

/// Something under way, a working Agent or a connecting Device: it fades between full and
/// a third on a slow curve, every one in step. The window moves the alpha in the scene it
/// already drew and presents it again, so a fade renders no view, however long it runs.
pub(in crate::app) fn fading(svg: Svg) -> Svg {
    svg.with_timed_transformation(
        TimedTransformation::new(WORKING_FADE)
            .from(Transformation::alpha(1.))
            .to(Transformation::alpha(0.3))
            .alternate()
            .with_alpha_easing(Easing::EaseInOut)
            .with_max_fps(WORKING_FADE_FPS),
    )
}

/// How long a working dot takes to fade out and back in.
const WORKING_FADE: Duration = Duration::from_millis(2000);
/// A fade this slow looks smooth at this rate, and a window with an Agent working for
/// hours does not present at the display's.
const WORKING_FADE_FPS: f32 = 30.;

/// A Workspace's agents rolled up by state, ordered by how urgently each wants a person.
/// An agent with nothing to report still counts, as idle: folded, the row is the only
/// sign of where a conversation is waiting, so a quiet Workspace is not an empty one.
pub(in crate::app) fn agent_status_summary(
    statuses: impl IntoIterator<Item = SidebarStatusVisual>,
) -> Vec<(SidebarStatusVisual, usize)> {
    let rank =
        |status: &SidebarStatusVisual| URGENCY.iter().position(|ranked| ranked.key == status.key);
    let mut summary: Vec<(SidebarStatusVisual, usize)> = Vec::new();
    let statuses = statuses.into_iter().map(|status| {
        if status.key == "unknown" {
            agent_sidebar_status(AgentDisplayState::Idle)
        } else {
            status
        }
    });
    for status in statuses.filter(|status| rank(status).is_some()) {
        match summary.iter_mut().find(|(seen, _)| seen.key == status.key) {
            Some((_, count)) => *count += 1,
            None => summary.push((status, 1)),
        }
    }
    summary.sort_by_key(|(status, _)| rank(status));
    summary
}

/// How urgently each state wants a person, most first: what "Needs you" lists ahead of a
/// bell (ADR 0074).
const URGENCY: [SidebarStatusVisual; 6] = [
    agent_sidebar_status(AgentDisplayState::Blocked),
    agent_sidebar_status(AgentDisplayState::Error),
    BELL_SIDEBAR_STATUS,
    agent_sidebar_status(AgentDisplayState::Done),
    agent_sidebar_status(AgentDisplayState::Working),
    agent_sidebar_status(AgentDisplayState::Idle),
];

/// The ranks of `Blocked` and `Error`, which lead `URGENCY` and the Agents section in
/// any order (ADR 0074).
pub(in crate::app) const NEEDS_YOU_RANKS: usize = 2;

/// Where a state ranks by `URGENCY`, an unknown one with the idle.
pub(in crate::app) fn urgency(status: SidebarStatusVisual) -> usize {
    URGENCY
        .iter()
        .position(|ranked| ranked.key == status.key)
        .unwrap_or(URGENCY.len() - 1)
}

/// The state a rank stands for, which names a heading of the Agents section by state.
pub(in crate::app) fn urgency_status(rank: usize) -> SidebarStatusVisual {
    URGENCY[rank.min(URGENCY.len() - 1)]
}

pub(in crate::app) const fn agent_sidebar_status(state: AgentDisplayState) -> SidebarStatusVisual {
    match state {
        AgentDisplayState::Unknown => SidebarStatusVisual {
            glyph: SidebarGlyph::Info,
            tone: SidebarIconTone::Muted,
            key: "unknown",
            label: "Unknown",
        },
        AgentDisplayState::Idle => SidebarStatusVisual {
            glyph: SidebarGlyph::Circle,
            tone: SidebarIconTone::Muted,
            key: "idle",
            label: "Idle",
        },
        AgentDisplayState::Working => SidebarStatusVisual {
            glyph: SidebarGlyph::CircleFilled,
            tone: SidebarIconTone::Warning,
            key: "working",
            label: "Working",
        },
        AgentDisplayState::Blocked => SidebarStatusVisual {
            glyph: SidebarGlyph::CircleFilled,
            tone: SidebarIconTone::Danger,
            key: "blocked",
            label: "Blocked",
        },
        AgentDisplayState::Done => SidebarStatusVisual {
            glyph: SidebarGlyph::CircleFilled,
            tone: SidebarIconTone::Success,
            key: "done",
            label: "Done",
        },
        // Halted: the ring of Idle in the red of Blocked.
        AgentDisplayState::Error => SidebarStatusVisual {
            glyph: SidebarGlyph::Circle,
            tone: SidebarIconTone::Danger,
            key: "error",
            label: "Error",
        },
    }
}

#[derive(Clone)]
enum SidebarIconGraphic {
    /// A colored square with an initial.
    Avatar { initial: SharedString, color: Hsla },
    /// An agent's mark with its status glyph tucked into the corner, so a row of
    /// agents reads by agent first and by state second.
    Agent {
        kind: AgentKind,
        status: SidebarStatusVisual,
    },
}

#[derive(Clone)]
pub(in crate::app) struct CondrSidebarIcon {
    graphic: SidebarIconGraphic,
    pub(super) selector: SharedString,
    pub(super) tooltip: Option<SharedString>,
}

impl CondrSidebarIcon {
    /// `key` picks the color and should outlive renames (a Workspace's root path).
    pub(in crate::app) fn avatar(name: &str, key: &str, selector: impl Into<SharedString>) -> Self {
        Self {
            graphic: SidebarIconGraphic::Avatar {
                initial: avatar_initial(name),
                color: identity_color(key),
            },
            selector: selector.into(),
            tooltip: None,
        }
    }

    pub(in crate::app) fn agent(
        kind: AgentKind,
        visual: SidebarStatusVisual,
        selector: impl Into<SharedString>,
        tooltip: impl Into<SharedString>,
    ) -> Self {
        Self {
            graphic: SidebarIconGraphic::Agent {
                kind,
                status: visual,
            },
            selector: selector.into(),
            tooltip: Some(tooltip.into()),
        }
    }

    pub(in crate::app) fn render(self, cx: &mut App) -> AnyElement {
        // An avatar fills the row's icon slot; a mark keeps icon size.
        let side = match self.graphic {
            SidebarIconGraphic::Avatar { .. } => rems(1.25),
            SidebarIconGraphic::Agent { .. } => rems(1.),
        };
        let graphic = match self.graphic {
            SidebarIconGraphic::Avatar { initial, color } => div()
                .size(side)
                .rounded_sm()
                .bg(color)
                .flex()
                .items_center()
                .justify_center()
                .text_sm()
                .font_medium()
                .text_color(gpui_kit::white())
                .child(initial)
                .into_any_element(),
            SidebarIconGraphic::Agent { kind, status } => {
                // Past the mark's corner, on a disc of the sidebar's own color so it
                // reads over any mark.
                div()
                    .relative()
                    .size_4()
                    .child(agent_mark(kind, cx.theme().sidebar_foreground).size_4())
                    .when_some(status_badge(status, cx), |this, badge| {
                        this.child(
                            div()
                                .absolute()
                                .bottom(px(-2.))
                                .right(px(-2.))
                                .rounded_full()
                                .bg(cx.theme().sidebar)
                                .p(px(1.))
                                .child(badge),
                        )
                    })
                    .into_any_element()
            }
        };
        let id = self.selector.clone();
        let debug_selector = self.selector;

        div()
            .id(id)
            .debug_selector(move || debug_selector.to_string())
            .size(side)
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .when_some(self.tooltip, |this, tooltip| {
                this.tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
            })
            .child(graphic)
            .into_any_element()
    }
}
