//! Go Back and Go Forward (ADR 0093): the places each window showed, in order, and the
//! way back and forth through them.

use super::ports::PortsScope;
use super::*;

/// The most places a window keeps; the oldest goes first.
const LIMIT: usize = 50;

/// Where a window was: a page covering its content area, or a Tab it drew, with the Pane
/// the Session focused there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Place {
    Page(ContentPage),
    Tab {
        key: ConnectionKey,
        tab_id: TabId,
        pane_id: Option<PaneId>,
    },
}

impl Place {
    /// The same page, or the same Tab whichever Pane it focuses.
    fn same_spot(self, other: Self) -> bool {
        match (self, other) {
            (
                Self::Tab { key, tab_id, .. },
                Self::Tab {
                    key: other_key,
                    tab_id: other_tab,
                    ..
                },
            ) => key == other_key && tab_id == other_tab,
            _ => self == other,
        }
    }
}

/// One window's places. Only what it showed is noted, as it renders, so every way of
/// going somewhere counts the same; moving the focus inside a Tab changes that Tab's
/// place instead of adding one, unless it was a jump there.
#[derive(Default)]
pub(super) struct BackForward {
    places: Vec<Place>,
    current: usize,
    /// The place Go Back or Go Forward went to, until the window shows it: leaving
    /// Settings may first ask about an edited repository.
    going: Option<usize>,
    /// A jump to another Pane of the shown Tab, until the Session focuses it: that Pane
    /// gets a place of its own.
    jumping: bool,
}

impl BackForward {
    /// The window shows `place` now.
    fn note(&mut self, place: Place) {
        if let Some(target) = self.going
            && self.places[target].same_spot(place)
        {
            self.current = target;
            self.going = None;
            self.jumping = false;
        }
        match self.places.get_mut(self.current) {
            Some(current) if *current == place => return,
            Some(current) if current.same_spot(place) && !self.jumping => *current = place,
            _ => {
                self.places.truncate(self.current + 1);
                self.places.push(place);
                if self.places.len() > LIMIT {
                    self.places.remove(0);
                }
                self.current = self.places.len() - 1;
            }
        }
        self.going = None;
        self.jumping = false;
    }

    /// The next Pane the Session focuses in the shown Tab is a jump.
    pub(super) fn jump(&mut self) {
        self.jumping = true;
    }

    /// The place `step` from where the window is, or is going, with its index.
    fn neighbour(&self, step: isize) -> Option<(usize, Place)> {
        let index = self
            .going
            .unwrap_or(self.current)
            .checked_add_signed(step)?;
        self.places.get(index).map(|place| (index, *place))
    }

    fn go(&mut self, index: usize) {
        self.going = Some(index);
    }

    /// Drops a place the window can no longer show.
    fn forget(&mut self, index: usize) {
        self.places.remove(index);
        if self.current > index {
            self.current -= 1;
        }
        self.current = self.current.min(self.places.len().saturating_sub(1));
        if let Some(going) = self.going.filter(|going| *going > index) {
            self.going = Some(going - 1);
        }
    }
}

impl Condr {
    /// What `view` shows as a place to come back to; none for what it shows of no place
    /// of its own: the Start Page, a Device not connected, a unit another window draws.
    fn place_of(&self, view: &WindowView) -> Option<Place> {
        if view.scope == WindowScope::Tasks {
            return None;
        }
        if view.page != ContentPage::Workspace {
            return Some(Place::Page(view.page));
        }
        if self.shown_elsewhere(view).is_some() {
            return None;
        }
        let (key, session, _, tab_id) = self.presented_in(view)?;
        let pane_id = session.tab(tab_id)?.focused_pane().map(|pane| pane.id());
        Some(Place::Tab {
            key,
            tab_id,
            pane_id,
        })
    }

    /// As `window` renders: what it shows now joins its places.
    pub(super) fn note_place(&mut self, window: &Window) {
        if let Some(place) = self.place_of(self.window_view(window)) {
            self.window_view_mut(window).back_forward.note(place);
        }
    }

    /// The mouse's back and forward buttons, and on macOS a three-finger swipe, which
    /// GPUI sends as the same press with no release: it acts on the press.
    fn mouse_back_forward(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let MouseButton::Navigate(direction) = event.button else {
            return;
        };
        // Taken before anything under the pointer: a program asking for the mouse never
        // gets these buttons.
        cx.stop_propagation();
        let step = match direction {
            NavigationDirection::Back => -1,
            NavigationDirection::Forward => 1,
        };
        self.go_back_forward(step, window, cx);
    }

    /// Shows the place `step` from where `window` is, skipping and forgetting each one
    /// it can no longer show.
    pub(super) fn go_back_forward(
        &mut self,
        step: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.has_active_dialog(cx) {
            return;
        }
        loop {
            let view = self.window_view(window);
            let Some((index, place)) = view.back_forward.neighbour(step) else {
                return;
            };
            if self.can_show(view, place) {
                self.window_view_mut(window).back_forward.go(index);
                self.show_place(place, window, cx);
                return;
            }
            self.window_view_mut(window).back_forward.forget(index);
        }
    }

    /// Whether `view` can show `place` now: a page it still has, or a Tab still there
    /// that no other window draws, on a Device still connected.
    fn can_show(&self, view: &WindowView, place: Place) -> bool {
        match place {
            Place::Page(ContentPage::Tasks) => self.window_for(WindowScope::Tasks).is_none(),
            Place::Page(ContentPage::Ports(PortsScope::Device(key))) => {
                self.connection(key).is_some()
            }
            Place::Page(_) => true,
            Place::Tab { key, tab_id, .. } => self
                .connection(key)
                .and_then(ServerConnection::presented_session)
                .and_then(|session| workspace_of_tab(session, tab_id))
                .is_some_and(|workspace_id| {
                    self.home_window(key, Some(workspace_id), Some(tab_id)) == view.handle
                }),
        }
    }

    fn show_place(&mut self, place: Place, window: &mut Window, cx: &mut Context<Self>) {
        match place {
            Place::Page(ContentPage::Settings) => self.open_settings_at(None, window, cx),
            Place::Page(ContentPage::Experts) => self.open_experts(window, cx),
            Place::Page(ContentPage::Ports(scope)) => self.open_ports(scope, window, cx),
            Place::Page(page) => self.show_page(page, window, cx),
            Place::Tab {
                key,
                tab_id,
                pane_id,
            } => {
                // A Pane closed or moved since leaves its Tab to the Session's focus.
                let pane_id = pane_id.filter(|pane_id| {
                    self.connection(key)
                        .and_then(ServerConnection::session)
                        .and_then(|session| session.tab(tab_id))
                        .is_some_and(|tab| tab.panes().iter().any(|pane| pane.id() == *pane_id))
                });
                match pane_id {
                    Some(pane_id) => {
                        self.select_pane_as(key, pane_id, false, window, cx);
                    }
                    None => {
                        self.show_page(ContentPage::Workspace, window, cx);
                        self.activate_tab_on(key, tab_id, window, cx);
                    }
                }
            }
        }
    }
}

/// Takes the mouse's back and forward buttons anywhere in the window. An element's own
/// listener misses a press over what occludes it: a Pane's header, the find bar, the veil.
pub(super) fn back_forward_buttons(owner: WeakEntity<Condr>) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |_, (), window, _| {
            window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture {
                    let _ = owner.update(cx, |this, cx| this.mouse_back_forward(event, window, cx));
                }
            });
        },
    )
    .absolute()
}

#[cfg(test)]
mod tests {
    // Not `use super::*`: it would glob in `gpui_kit::test` and shadow the built-in attribute.
    use super::{BackForward, ContentPage, LIMIT, PaneId, Place, TabId};

    fn tab(tab: u64, pane: u64) -> Place {
        Place::Tab {
            key: 1,
            tab_id: TabId::from_u64(tab),
            pane_id: Some(PaneId::from_u64(pane)),
        }
    }

    fn back(stack: &mut BackForward) -> Option<Place> {
        let (index, place) = stack.neighbour(-1)?;
        stack.go(index);
        stack.note(place);
        Some(place)
    }

    #[test]
    fn a_focus_move_inside_a_tab_changes_its_place_and_a_jump_adds_one() {
        let mut stack = BackForward::default();
        stack.note(tab(1, 1));
        stack.note(tab(1, 2));
        assert_eq!(stack.places, [tab(1, 2)]);

        stack.jump();
        // The Session has not focused the Pane yet: the jump waits for it.
        stack.note(tab(1, 2));
        stack.note(tab(1, 3));
        assert_eq!(stack.places, [tab(1, 2), tab(1, 3)]);

        stack.note(Place::Page(ContentPage::Settings));
        assert_eq!(back(&mut stack), Some(tab(1, 3)));
        assert_eq!(back(&mut stack), Some(tab(1, 2)));
        assert_eq!(back(&mut stack), None);
    }

    #[test]
    fn going_somewhere_new_drops_the_places_ahead_and_the_oldest_go_past_the_limit() {
        let mut stack = BackForward::default();
        for index in 0..3 {
            stack.note(tab(index, index));
        }
        back(&mut stack);
        back(&mut stack);
        assert_eq!(stack.neighbour(1), Some((1, tab(1, 1))));
        stack.note(tab(9, 9));
        assert_eq!(stack.places, [tab(0, 0), tab(9, 9)]);
        assert_eq!(stack.neighbour(1), None);

        for index in 10..(10 + LIMIT as u64) {
            stack.note(tab(index, index));
        }
        assert_eq!(stack.places.len(), LIMIT);
        assert_eq!(stack.places[0], tab(10, 10));
    }

    #[test]
    fn a_go_back_lands_when_its_place_shows_and_its_pane_follows_the_session() {
        let mut stack = BackForward::default();
        stack.note(tab(1, 1));
        stack.note(Place::Page(ContentPage::Settings));
        let (index, _) = stack.neighbour(-1).unwrap();
        stack.go(index);
        // Settings asks about an edited repository first: still where it was.
        stack.note(Place::Page(ContentPage::Settings));
        assert_eq!(stack.current, 1);
        // The Tab shows, its focus not yet the Pane asked for.
        stack.note(tab(1, 4));
        stack.note(tab(1, 1));
        assert_eq!(stack.current, 0);
        assert_eq!(
            stack.places,
            [tab(1, 1), Place::Page(ContentPage::Settings)]
        );
    }

    #[test]
    fn a_forgotten_place_moves_the_ones_after_it() {
        let mut stack = BackForward::default();
        for index in 0..4 {
            stack.note(tab(index, index));
        }
        stack.go(2);
        stack.forget(1);
        assert_eq!(stack.current, 2);
        assert_eq!(stack.neighbour(-1), Some((0, tab(0, 0))));
        stack.forget(2);
        assert_eq!(stack.current, 1);
    }
}
