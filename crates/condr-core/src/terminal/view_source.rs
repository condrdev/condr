use super::*;

#[derive(Clone)]
pub struct TerminalViewSource {
    pub(super) terminal: Arc<Mutex<Terminal>>,
    pub(super) size: Arc<Mutex<TerminalSize>>,
    pub(super) revision: Arc<AtomicU64>,
    pub(super) damage_baseline: Arc<Mutex<Option<TerminalDamageBaseline>>>,
    pub(super) cursor_settle: Arc<Mutex<super::cursor_settle::CursorSettle>>,
}

/// The frame last taken, which the next one is compared with cell by cell.
pub(super) type TerminalDamageBaseline = TerminalView;

/// How often an idle Pane's monitor looks whether its scrollback can be compressed: one
/// to two seconds after output stops, where Ghostty waits a quarter of a second, until
/// [`TerminalViewSource::compress_if_idle`] has nothing left (ADR 0051).
pub const TERMINAL_IDLE_CHECK: Duration = Duration::from_secs(1);

/// How often a search that has not caught up takes its next step, and how long each
/// step may hold the terminal's lock (ADR 0077).
const SEARCH_STEP_INTERVAL: Duration = Duration::from_millis(16);
const SEARCH_STEP_BUDGET: Duration = Duration::from_millis(3);

impl TerminalViewSource {
    pub fn view(&self) -> TerminalView {
        let Ok(mut terminal) = lock_pane(&self.terminal) else {
            return blank_view(pane_size(&self.size), self.revision.load(Ordering::Acquire));
        };
        // Read under the terminal lock, which a resize holds while it sets both.
        let size = pane_size(&self.size);
        let mut view = terminal.view(size, self.revision.load(Ordering::Acquire), None);
        drop(terminal);
        view.cursor = self.settled_cursor(view.cursor);
        view
    }

    /// When the monitor must look again without new output: a held cursor move or an
    /// open synchronized update times out then, and a search takes its next step.
    pub fn frame_wakeup(&self) -> Option<Duration> {
        let (hold, search) = {
            let terminal = lock_pane(&self.terminal).ok()?;
            let search = terminal.search_pending().then_some(SEARCH_STEP_INTERVAL);
            (terminal.hold_remaining(), search)
        };
        let settle = self
            .cursor_settle_pending()
            .then_some(CURSOR_POSITION_SETTLE);
        hold.into_iter().chain(settle).chain(search).min()
    }

    /// Compresses the Pane's scrollback once output has stopped since the last look, one
    /// bounded step per hold of the lock, so output that arrives meanwhile waits at most
    /// one step and ends the pass (ADR 0051). Returns whether the monitor must look again:
    /// `false` once nothing is left until the next output.
    pub fn compress_if_idle(&self) -> bool {
        loop {
            let Ok(mut terminal) = lock_pane(&self.terminal) else {
                return false;
            };
            match terminal.compress_step_if_idle() {
                Some(true) => {}
                Some(false) => return false,
                None => return true,
            }
        }
    }

    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    /// The kitty graphics images the Pane showed for the first time since the last call,
    /// for the Server's image cache (ADR 0065).
    pub fn take_images(&self) -> Vec<TerminalImage> {
        lock_pane(&self.terminal)
            .map(|mut terminal| terminal.take_images())
            .unwrap_or_default()
    }

    /// Moves the Pane's playing animations on to the frame now due, for the next
    /// `take_frame` to show, and returns how long until the one after; `None` when nothing
    /// plays. A Pane no Client watches is not ticked (ADR 0065).
    pub fn tick_animations(&self) -> Option<Duration> {
        lock_pane(&self.terminal).ok()?.tick_animations()
    }

    /// How long until an animation's next frame is due, once one has ticked.
    pub fn animation_wakeup(&self) -> Option<Duration> {
        lock_pane(&self.terminal).ok()?.animation_remaining()
    }

    /// A cursor move is being held back; `take_frame` after [`CURSOR_POSITION_SETTLE`]
    /// publishes it once it has stayed put.
    pub fn cursor_settle_pending(&self) -> bool {
        CURSOR_POSITION_SETTLE_ENABLED
            && lock_pane(&self.cursor_settle).is_ok_and(|settle| settle.pending())
    }

    pub(super) fn settled_cursor(&self, cursor: Option<TerminalCursor>) -> Option<TerminalCursor> {
        if !CURSOR_POSITION_SETTLE_ENABLED {
            return cursor;
        }
        let now = Instant::now();
        let Ok(mut settle) = lock_pane(&self.cursor_settle) else {
            return cursor;
        };
        settle.observe(cursor, now);
        settle.reported(cursor, now)
    }

    /// The view the frame last taken led to, for a reader whose own copy that frame does
    /// not apply to. [`Self::view`] may already show a change the next frame has yet to
    /// carry; undone before that frame, it would never be taken back.
    pub fn taken_view(&self) -> Option<TerminalView> {
        lock_pane(&self.damage_baseline).ok()?.clone()
    }

    pub fn take_frame(&self) -> Option<TerminalViewFrame> {
        let mut terminal = lock_pane(&self.terminal).ok()?;
        // A synchronized update shows nothing until it ends or times out (ADR 0051).
        if terminal.hold_remaining().is_some() {
            return None;
        }
        // A search catches up with the output before the frame shows its matches.
        terminal.advance_search(SEARCH_STEP_BUDGET);
        let size = pane_size(&self.size);
        let mut revision = self.revision.load(Ordering::Acquire);
        let mut baseline = lock_pane(&self.damage_baseline).ok()?;
        // Only the rows the VT marks changed are read again; the rest come from the frame
        // last taken, and the comparison below finds the cells that really changed.
        let mut view = terminal.view(size, revision, baseline.as_ref());
        drop(terminal);
        view.cursor = self.settled_cursor(view.cursor);
        if baseline
            .as_ref()
            .is_some_and(|baseline| revision <= baseline.revision && *baseline != view)
        {
            // The settled cursor moved, an animation turned a frame, a search found more, or
            // a change's own revision is not counted yet: `publish_view` runs once the
            // terminal is unlocked. The baseline takes the change now, so this frame must
            // carry it, under its own revision so clients accept it.
            revision = self.revision.fetch_add(1, Ordering::AcqRel) + 1;
            view.revision = revision;
        }
        let frame = if baseline
            .as_ref()
            .is_some_and(|baseline| revision <= baseline.revision)
        {
            None
        } else {
            TerminalView::frame_from(baseline.as_ref(), &view)
        };
        *baseline = Some(view);
        frame
    }
}

/// What a Pane whose terminal a panic ended shows: a blank grid at its last size
/// (ADR 0053).
fn blank_view(size: TerminalSize, revision: u64) -> TerminalView {
    TerminalView {
        revision,
        size,
        display_offset: 0,
        history_rows: 0,
        search: Default::default(),
        mouse_tracking: TerminalMouseTracking::None,
        cells: vec![super::view::blank_cell(); usize::from(size.columns) * usize::from(size.rows)],
        cursor: None,
        selection: None,
        images: Vec::new(),
    }
}
