//! GPUI Kit's `Diff` at the code font's size (ADR 0116).

use gpui_kit::component::diff::Diff;
use gpui_kit::*;

/// The rem at which Kit's `Diff`, which multiplies the theme's mono size by the window's rem
/// over 16, draws at that size itself, whatever the interface's is.
pub(crate) const DIFF_REM: Pixels = px(16.);

/// `diff` at the size terminals and code have.
pub(crate) fn code_diff(diff: Diff) -> CodeDiff {
    CodeDiff(diff.into_any_element())
}

/// An element drawn with a rem of `DIFF_REM`, and what it defers too.
pub(crate) struct CodeDiff(AnyElement);

impl Element for CodeDiff {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        window.with_rem_size(Some(DIFF_REM), |window| {
            (self.0.request_layout(window, cx), ())
        })
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        window.with_rem_size(Some(DIFF_REM), |window| {
            self.0.prepaint(window, cx);
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        window.with_rem_size(Some(DIFF_REM), |window| self.0.paint(window, cx));
    }
}

#[cfg(all(test, feature = "test-support"))]
mod tests {
    // Not `use super::*`: it would glob in `gpui_kit::test` and shadow the built-in attribute.
    use super::code_diff;
    use gpui_kit::component::Theme;
    use gpui_kit::component::diff::{Diff, DiffFile, DiffLinePosition, DiffSide, DiffState};
    use gpui_kit::{
        AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _,
        Window, div, px,
    };

    struct Shown(Entity<DiffState>);

    impl Render for Shown {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let diff = Diff::new(&self.0).header_visible(false).size_full();
            div().w(px(400.)).h(px(200.)).child(code_diff(diff))
        }
    }

    /// The line at the top once the last is in sight tells how many fit, so the row's height.
    #[gpui_kit::test]
    fn a_diff_follows_the_codes_size_and_not_the_interfaces(cx: &mut gpui_kit::TestAppContext) {
        cx.update(gpui_kit::init);
        let added: String = (1..=100).map(|n| format!("+line {n}\n")).collect();
        let patch = format!("--- /dev/null\n+++ b/a.txt\n@@ -0,0 +1,100 @@\n{added}");
        let files = DiffFile::parse(&patch).unwrap();
        let (view, window) =
            cx.add_window_view(|_, cx| Shown(cx.new(|cx| DiffState::new(files, cx))));
        let state = window.read(|app| view.read(app).0.clone());
        let mut top = |rem: f32, mono: f32| {
            window.update(|window, cx| {
                let theme = Theme::global_mut(cx);
                (theme.font_size, theme.mono_font_size) = (px(rem), px(mono));
                window.set_rem_size(px(rem));
                window.refresh();
                _ = window.draw(cx);
                let last = DiffLinePosition::new("a.txt", DiffSide::Modified, 100);
                state.update(cx, |state, cx| state.scroll_to_line(last, cx));
                _ = window.draw(cx);
                state
                    .read(cx)
                    .top_visible_line(DiffSide::Modified)
                    .unwrap()
                    .line()
            })
        };
        let first = top(16., 14.);
        assert_eq!(top(27., 14.), first);
        assert!(top(16., 20.) > first, "fewer lines fit at a larger size");
    }
}
