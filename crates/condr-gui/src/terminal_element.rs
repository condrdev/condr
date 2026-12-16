mod cache;
mod colors;
mod decoration;
mod geometry;
mod images;
mod input;
mod preedit;
mod scrollbar;

use crate::{Condr, ConnectionKey};
use cache::{ShapedCell, TerminalRenderCacheKey, cell_font};
use colors::{ContrastMemo, is_app_chosen_exact_color, is_decorative_character, terminal_color};
use condr_core::protocol::RuntimeEpoch;
use condr_core::{
    CELL_BOLD, CELL_FAINT, CELL_INVERSE, CELL_INVISIBLE, CELL_ITALIC, CELL_OVERLINE,
    CELL_STRIKETHROUGH, CELL_UNDERLINE, CELL_UNDERLINE_CURLY, CELL_UNDERLINE_DASHED,
    CELL_UNDERLINE_DOTTED, CELL_UNDERLINE_DOUBLE, CELL_UNDERLINE_SINGLE, CELL_WIDE, CELL_WIDTH,
    DEFAULT_ANSI_COLORS, DEFAULT_BACKGROUND_COLOR, DEFAULT_CURSOR_COLOR, DEFAULT_FOREGROUND_COLOR,
    DETECTED_LINK_FLAG, PaneId, TerminalColor, TerminalColors, TerminalCursorShape,
    TerminalImageLayer, TerminalModifiers, TerminalMouseButton, TerminalMouseEvent,
    TerminalMousePosition, TerminalMouseTracking, TerminalMouseWheel, TerminalPosition,
    TerminalSelection, TerminalSide, TerminalSize, TerminalView, default_indexed_color,
};
pub(crate) use decoration::Decorations;
#[cfg(test)]
pub(crate) use decoration::{Decoration, LineStyle};
use geometry::*;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    App, BorderStyle, Bounds, ClipboardItem, ContentMask, CursorStyle, Element, ElementId,
    ElementInputHandler, Entity, FocusHandle, Font, Global, GlobalElementId, Hitbox,
    HitboxBehavior, Hsla, InputHandler, InspectorElementId, LayoutId, Modifiers as GpuiModifiers,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point,
    RenderImage, ScrollDelta, ScrollEvent, ShapedLine, Size, StrikethroughStyle, Style, TextAlign,
    TextInputConfiguration, TextRun, TextStyle, TouchPhase, UTF16Selection, UnderlineStyle, Window,
    fill, outline, point, px, relative, rgb, size,
};
use input::{
    TerminalInputHandler, accumulated_wheel_steps, pointer_event_hits, terminal_modifiers,
    terminal_mouse_button, terminal_mouse_position, terminal_position, wheel_steps,
};
pub(crate) use preedit::{MarkedText, PreeditLayout};
pub(crate) use scrollbar::TerminalScrollbar;
use smol_str::SmolStr;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

pub(crate) use cache::TerminalRenderCache;
pub(crate) use colors::{TerminalPalette, rgb_value};
pub(crate) use images::{
    RETRY_AFTER as TERMINAL_IMAGE_RETRY, TerminalImages, release as release_terminal_images,
};
pub(crate) use input::link_at;

/// Whether keys typed now reach this Pane: its Panel has focus in the window the person
/// is using. Its cursor blinks and is filled only then.
pub(crate) fn cursor_has_keyboard(focus_handle: &FocusHandle, window: &Window, cx: &App) -> bool {
    focus_handle.is_focused(window) && (window.is_window_active() || shown_in_use(cx))
}

#[cfg(all(feature = "test-support", target_os = "macos"))]
fn shown_in_use(cx: &App) -> bool {
    cx.has_global::<crate::app::screenshots::ShownInUse>()
}

#[cfg(not(all(feature = "test-support", target_os = "macos")))]
fn shown_in_use(_: &App) -> bool {
    false
}

pub(crate) struct TerminalElement {
    view: Entity<Condr>,
    props: TerminalElementProps,
}

pub(crate) struct TerminalElementProps {
    pub(crate) focus_handle: FocusHandle,
    pub(crate) connection_key: ConnectionKey,
    pub(crate) pane_id: PaneId,
    pub(crate) terminal: Arc<TerminalView>,
    pub(crate) marked_text: Option<MarkedText>,
    pub(crate) selection: Option<TerminalSelection>,
    pub(crate) hovered_link: Option<HoveredTerminalLink>,
    pub(crate) runtime_epoch: Option<RuntimeEpoch>,
    /// The blink phase hid the cursor; the owning Panel toggles this.
    pub(crate) cursor_blink_hidden: bool,
    pub(crate) render_cache: Rc<RefCell<TerminalRenderCache>>,
    pub(crate) scroll_remainder: Rc<RefCell<Point<f32>>>,
    pub(crate) scrollbar: TerminalScrollbar,
}

/// A link under the pointer. Presentation is enabled while the secondary modifier is held.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HoveredTerminalLink {
    pub(crate) range: Range<u32>,
    pub(crate) uri: SmolStr,
    pub(crate) position: TerminalMousePosition,
}

/// One kitty graphics placement ready to paint (ADR 0065).
pub(crate) struct PreparedImage {
    pub(crate) layer: TerminalImageLayer,
    pub(crate) destination: Bounds<Pixels>,
    image_bounds: Bounds<Pixels>,
    image: Arc<RenderImage>,
}

pub(crate) struct PrepaintState {
    hitbox: Hitbox,
    /// Bottom to top; tests read this to check layering.
    pub(crate) quads: Vec<PaintQuad>,
    /// Where in `quads` the cell backgrounds, the selection and the block elements start:
    /// images go below the backgrounds, between them and the selection, and above the
    /// text, and the selection is painted again over the topmost, so no image hides it.
    backgrounds_start: usize,
    selection_start: usize,
    blocks_start: usize,
    /// In the order to paint them within each layer; tests read them.
    pub(crate) images: Vec<PreparedImage>,
    cells: Vec<ShapedCell>,
    /// Painted after `cells`: the IME composition's background and underline, then the
    /// cursor, with the character or composition text repainted on top; tests read them.
    pub(crate) overlay_quads: Vec<PaintQuad>,
    overlay_cells: Vec<ShapedCell>,
    /// Underlines and overlines, painted over `cells`; tests read them.
    pub(crate) decorations: Decorations,
    /// How far below a row's top an underline sits, as shaped text would put it.
    underline_y: Pixels,
    pub(crate) cell_size: Size<Pixels>,
}

impl TerminalElement {
    pub(crate) fn new(view: Entity<Condr>, props: TerminalElementProps) -> Self {
        Self { view, props }
    }
}

impl Element for TerminalElement {
    type RequestLayoutState = ();
    type PrepaintState = PrepaintState;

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
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let style = window.text_style();
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line_height = style.line_height_in_pixels(window.rem_size()).max(px(1.));
        let measure = window.text_system().shape_line(
            "M".into(),
            font_size,
            &[TextRun {
                len: 1,
                font: style.font(),
                color: style.color,
                background_color: None,
                underline: None,
                strikethrough: None,
            }],
            None,
        );
        let cell_size = size(measure.width().max(px(1.)), line_height);
        let underline_y =
            gpui_kit::underline_y_offset(line_height, measure.ascent, measure.descent);
        let rows = terminal_grid_extent(bounds.size.height, cell_size.height, 1);
        let columns = terminal_grid_extent(bounds.size.width, cell_size.width, 2);
        // Device pixels, as kitty and Ghostty report them: a program sizes an image by the
        // cells it covers times these, and logical points would halve it on a 2× display
        // (ADR 0065).
        let scale = window.scale_factor();
        let terminal_size = TerminalSize {
            rows,
            columns,
            cell_width: (cell_size.width.as_f32() * scale).round() as u16,
            cell_height: (cell_size.height.as_f32() * scale).round() as u16,
        };
        let view = self.view.clone();
        let connection_key = self.props.connection_key;
        let pane_id = self.props.pane_id;
        let active = window.is_window_active();
        // A springing sidebar resizes nothing until it settles (`sidebars_moving`).
        if !view.read(cx).sidebars_moving(window)
            && !view.read(cx).terminal_layout_is_current(
                connection_key,
                pane_id,
                bounds,
                cell_size,
                terminal_size,
                active,
            )
        {
            window.defer(cx, move |window, cx| {
                view.update(cx, |view, cx| {
                    view.update_terminal_geometry(
                        connection_key,
                        pane_id,
                        bounds,
                        cell_size,
                        window,
                    );
                    view.resize_terminal(connection_key, pane_id, terminal_size, active, cx);
                });
            });
        }

        self.props
            .scrollbar
            .update(bounds, cell_size.height, &self.props.terminal);
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let palette = cx
            .try_global::<TerminalPalette>()
            .cloned()
            .unwrap_or_default();
        let mut quads = vec![fill(bounds, palette.background)];
        let cache_key = TerminalRenderCacheKey {
            runtime_epoch: self.props.runtime_epoch,
            size: self.props.terminal.size,
            style: style.clone(),
            font_size,
            palette: palette.clone(),
        };
        let mut render_cache = self.props.render_cache.borrow_mut();
        render_cache.prepare(cache_key, self.props.terminal.cells.len());
        let mut cells = render_cache.take_cells();
        let mut block_regions = Vec::new();
        let mut background_regions: Vec<BlockRegion> = Vec::new();
        let mut decorations = Decorations::default();
        let mut contrast_memo = ContrastMemo::default();
        let hovered_range = self
            .props
            .hovered_link
            .as_ref()
            .map(|link| link.range.clone());
        let selected_text = palette.selection_text.and_then(|color| {
            let (start, end) = self
                .props
                .selection?
                .selected_cell_range(self.props.terminal.size.columns)?;
            Some((start..=end, color))
        });

        // A search's matches take colours of their own, as herdr draws them: every match
        // the text colour on the background raised toward it, the selected one the
        // scheme's accent under its own text, bold (ADR 0077).
        let search_marks = search_marks(&self.props.terminal);
        let found = SearchColors {
            background: palette.background.blend(palette.foreground.opacity(0.2)),
            foreground: palette.foreground,
        };
        let current = SearchColors {
            background: cx.theme().primary,
            foreground: cx.theme().primary_foreground,
        };

        // Terminal revisions often change only a cursor or spinner cell.
        for row in 0..self.props.terminal.size.rows {
            for column in 0..self.props.terminal.size.columns {
                let Some(cell) = self.props.terminal.cell(row, column) else {
                    continue;
                };
                let cache_index = usize::from(row) * usize::from(self.props.terminal.size.columns)
                    + usize::from(column);
                // OSC 8 links are always underlined; a hovered plain-text URL joins them.
                let linked = (cell.hyperlink.is_some() && cell.flags & DETECTED_LINK_FLAG == 0)
                    || hovered_range
                        .as_ref()
                        .is_some_and(|range| range.contains(&(cache_index as u32)));
                let mark = match search_marks.get(cache_index) {
                    Some(SearchMark::Found) => Some(&found),
                    Some(SearchMark::Current) => Some(&current),
                    _ => None,
                };
                let mut flags = if linked && cell.flags & CELL_UNDERLINE == 0 {
                    cell.flags | CELL_UNDERLINE_SINGLE
                } else {
                    cell.flags
                };
                if search_marks.get(cache_index) == Some(&SearchMark::Current) {
                    flags |= CELL_BOLD;
                }
                let cell_bounds = Bounds::new(
                    point(
                        bounds.left() + cell_size.width * usize::from(column),
                        bounds.top() + cell_size.height * usize::from(row),
                    ),
                    cell_size,
                );
                let mut foreground = terminal_color(cell.foreground, true, &palette);
                let mut background = terminal_color(cell.background, false, &palette);
                if flags & CELL_INVERSE != 0 {
                    std::mem::swap(&mut foreground, &mut background);
                }
                if let Some(mark) = mark {
                    background = mark.background;
                }
                if background != palette.background {
                    let start_line = i64::from(row) * BLOCK_SUBLINES;
                    let start_col = i64::from(column) * BLOCK_SUBCOLUMNS;
                    let region = BlockRegion {
                        start_line,
                        start_col,
                        end_line: start_line + BLOCK_SUBLINES - 1,
                        end_col: start_col + BLOCK_SUBCOLUMNS - 1,
                        color: background,
                    };
                    match background_regions.last_mut() {
                        Some(last) if last.can_merge_with(&region) => last.merge_with(&region),
                        _ => background_regions.push(region),
                    }
                }
                if cell.is_spacer()
                    || flags & CELL_INVISIBLE != 0
                    || (cell.text == " "
                        && flags & (CELL_UNDERLINE | CELL_OVERLINE | CELL_STRIKETHROUGH) == 0)
                {
                    continue;
                }

                let mut characters = cell.text.chars();
                let single_character = match (characters.next(), characters.next()) {
                    (Some(character), None) => Some(character),
                    _ => None,
                };
                let foreground_source = if flags & CELL_INVERSE != 0 {
                    cell.background
                } else {
                    cell.foreground
                };
                if !is_app_chosen_exact_color(foreground_source)
                    && !single_character.is_some_and(is_decorative_character)
                {
                    foreground = contrast_memo.ensure(foreground, background);
                }
                if flags & CELL_FAINT != 0 {
                    foreground = foreground.opacity(0.65);
                }
                if let Some(mark) = mark {
                    foreground = mark.foreground;
                }
                // Before block elements turn into quads, so a selected █ takes the
                // selection text color too.
                if let Some((range, color)) = &selected_text
                    && range.contains(&(cache_index as u32))
                {
                    foreground = *color;
                }
                // A link keeps its underline in the text's colour.
                let underline = match cell.underline_color {
                    TerminalColor::Default => foreground,
                    _ if linked => foreground,
                    color => terminal_color(color, true, &palette),
                };
                let span = if cell.flags & CELL_WIDTH == CELL_WIDE {
                    2
                } else {
                    1
                };
                decorations.add((row, column, span), flags, underline, foreground);
                if cell.text == " " && flags & CELL_STRIKETHROUGH == 0 {
                    continue;
                }
                if !linked
                    && let Some(character) = single_character
                    && collect_block_element_regions(
                        &mut block_regions,
                        character,
                        row,
                        column,
                        foreground,
                    )
                {
                    continue;
                }

                // Only what changes the glyphs keys the shape: the lines are `decorations`',
                // and width, link and wrap marks draw nothing.
                let shape_flags = flags & (CELL_BOLD | CELL_ITALIC | CELL_STRIKETHROUGH);
                let line = render_cache.shaped_line(&cell.text, foreground, shape_flags, || {
                    let font = cell_font(style.font(), &cell.text, flags);
                    let strikethrough =
                        (flags & CELL_STRIKETHROUGH != 0).then_some(StrikethroughStyle {
                            thickness: px(1.),
                            color: Some(foreground),
                        });
                    window.text_system().shape_line(
                        cell.text.as_str().into(),
                        font_size,
                        &[TextRun {
                            len: cell.text.len(),
                            font,
                            color: foreground,
                            background_color: None,
                            underline: None,
                            strikethrough,
                        }],
                        None,
                    )
                });
                cells.push(ShapedCell {
                    origin: cell_bounds.origin,
                    line,
                });
            }
        }

        let push_regions = |quads: &mut Vec<PaintQuad>, regions| {
            for region in merge_block_regions(regions) {
                let left = bounds.left()
                    + cell_size.width * (region.start_col as f32 / BLOCK_SUBCOLUMNS as f32);
                let top = bounds.top()
                    + cell_size.height * (region.start_line as f32 / BLOCK_SUBLINES as f32);
                let width = cell_size.width
                    * ((region.end_col - region.start_col + 1) as f32 / BLOCK_SUBCOLUMNS as f32);
                let height = cell_size.height
                    * ((region.end_line - region.start_line + 1) as f32 / BLOCK_SUBLINES as f32);
                quads.push(fill(
                    Bounds::new(point(left, top), size(width, height)),
                    region.color,
                ));
            }
        };
        // Bottom to top: cell backgrounds, the selection, then block elements, which
        // stand in for glyphs and must stay visible inside a selection like text does.
        let backgrounds_start = quads.len();
        push_regions(&mut quads, background_regions);
        let selection_start = quads.len();
        if let Some(selection) = self.props.selection {
            push_selection_quads(
                &mut quads,
                selection,
                self.props.terminal.size,
                bounds,
                cell_size,
                palette.selection,
            );
        }
        let blocks_start = quads.len();
        push_regions(&mut quads, block_regions);

        let images = if self.props.terminal.images.is_empty() {
            render_cache.images.clear();
            Vec::new()
        } else {
            let cache = cx.default_global::<TerminalImages>();
            let previous = std::mem::take(&mut render_cache.images);
            let mut prepared = Vec::new();
            for (index, placement) in self.props.terminal.images.iter().enumerate() {
                let dimensions = (placement.image_width, placement.image_height);
                let image = cache.draw(&placement.image).or_else(|| {
                    let (size, image) = previous.get(index)?.as_ref()?;
                    (*size == dimensions).then(|| Arc::clone(image))
                });
                render_cache
                    .images
                    .push(image.clone().map(|image| (dimensions, image)));
                let (Some(image), Some((destination, image_bounds))) = (
                    image,
                    images::placement_bounds(
                        placement,
                        self.props.terminal.size,
                        bounds.origin,
                        cell_size,
                    ),
                ) else {
                    continue;
                };
                prepared.push(PreparedImage {
                    layer: placement.layer,
                    destination,
                    image_bounds,
                    image,
                });
            }
            prepared
        };

        let mut overlay_quads = Vec::new();
        let mut overlay_cells = Vec::new();
        if let Some(cursor) = self.props.terminal.cursor {
            let cell_origin = |column: u16| {
                point(
                    bounds.left() + cell_size.width * usize::from(column),
                    bounds.top() + cell_size.height * usize::from(cursor.row),
                )
            };
            let shape_text = |text: &str, font: Font, color: Hsla| {
                window.text_system().shape_line(
                    text.to_owned().into(),
                    font_size,
                    &[TextRun {
                        len: text.len(),
                        font,
                        color,
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    }],
                    None,
                )
            };
            let cursor_color = palette.cursor;
            // Only the focused pane of the active window shows a filled cursor; any
            // other demotes every visible shape to a hollow outline.
            let focused = cursor_has_keyboard(&self.props.focus_handle, window, cx);
            let shape = match cursor.shape {
                TerminalCursorShape::Hidden => TerminalCursorShape::Hidden,
                TerminalCursorShape::HollowBlock => TerminalCursorShape::HollowBlock,
                _ if !focused => TerminalCursorShape::HollowBlock,
                _ if self.props.cursor_blink_hidden => TerminalCursorShape::Hidden,
                shape => shape,
            };
            // IME composition text takes the cells it covers, underlined, and the cursor
            // shows at the IME's insertion point within it.
            let preedit = self
                .props
                .marked_text
                .as_ref()
                .filter(|marked| !marked.text.is_empty())
                .map(|marked| {
                    let columns = self.props.terminal.size.columns;
                    (marked, PreeditLayout::new(marked, cursor.column, columns))
                });
            let (cursor_column, cursor_text, cursor_width) = match &preedit {
                Some((_, layout)) => {
                    let width = layout.char_at(layout.caret).map_or(1, |shown| shown.width);
                    (layout.caret, None, cell_size.width * usize::from(width))
                }
                None => {
                    // Shape the character under the cursor so a block cursor can
                    // repaint it in the background color, and so the cursor grows to
                    // cover wide characters instead of splitting them.
                    let cursor_text = self
                        .props
                        .terminal
                        .cell(cursor.row, cursor.column)
                        .filter(|cell| !cell.text.trim().is_empty())
                        .map(|cell| {
                            let font = cell_font(style.font(), &cell.text, cell.flags);
                            shape_text(&cell.text, font, palette.cursor_text)
                        });
                    let width = cursor_text
                        .as_ref()
                        .map_or(cell_size.width, |line| line.width.max(cell_size.width));
                    (cursor.column, cursor_text, width)
                }
            };
            let cursor_origin = cell_origin(cursor_column);
            let cursor_bounds = Bounds::new(cursor_origin, size(cursor_width, cell_size.height));
            if let Some((_, layout)) = &preedit {
                let start = cell_origin(layout.start);
                let width = cell_size.width * usize::from(layout.end - layout.start);
                overlay_quads.push(fill(
                    Bounds::new(start, size(width, cell_size.height)),
                    palette.background,
                ));
                overlay_quads.push(fill(
                    Bounds::new(point(start.x, start.y + underline_y), size(width, px(1.))),
                    style.color,
                ));
            }
            match shape {
                TerminalCursorShape::Block => {
                    overlay_quads.push(fill(cursor_bounds, cursor_color));
                    if let Some(line) = cursor_text {
                        overlay_cells.push(ShapedCell {
                            origin: cursor_origin,
                            line: Rc::new(line),
                        });
                    }
                }
                TerminalCursorShape::Underline => overlay_quads.push(fill(
                    Bounds::new(
                        point(cursor_bounds.left(), cursor_bounds.bottom() - px(2.)),
                        size(cursor_bounds.size.width, px(2.)),
                    ),
                    cursor_color,
                )),
                TerminalCursorShape::Beam => overlay_quads.push(fill(
                    Bounds::new(
                        cursor_bounds.origin,
                        size(px(2.), cursor_bounds.size.height),
                    ),
                    cursor_color,
                )),
                TerminalCursorShape::HollowBlock => {
                    overlay_quads.push(outline(cursor_bounds, cursor_color, BorderStyle::default()))
                }
                TerminalCursorShape::Hidden => {}
            }
            if let Some((marked, layout)) = &preedit {
                for shown in &layout.chars {
                    let under_block =
                        shape == TerminalCursorShape::Block && shown.column == cursor_column;
                    let color = if under_block {
                        palette.cursor_text
                    } else {
                        style.color
                    };
                    let text = &marked.text[shown.bytes.clone()];
                    overlay_cells.push(ShapedCell {
                        origin: cell_origin(shown.column),
                        line: Rc::new(shape_text(text, style.font(), color)),
                    });
                }
            }
        }

        PrepaintState {
            hitbox,
            quads,
            backgrounds_start,
            selection_start,
            blocks_start,
            images,
            cells,
            overlay_quads,
            overlay_cells,
            decorations,
            underline_y,
            cell_size,
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        window.handle_input(
            &self.props.focus_handle,
            TerminalInputHandler::new(bounds, self.view.clone()),
            cx,
        );
        let cursor_style = if window.modifiers().secondary(cx) && self.props.hovered_link.is_some()
        {
            CursorStyle::PointingHand
        } else {
            CursorStyle::IBeam
        };
        window.set_cursor_style(cursor_style, &prepaint.hitbox);

        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            let paint_images = |window: &mut Window, layer| {
                for image in prepaint.images.iter().filter(|image| image.layer == layer) {
                    window
                        .paint_image(
                            image.destination,
                            image.image_bounds,
                            Default::default(),
                            Arc::clone(&image.image),
                            0,
                            false,
                        )
                        .ok();
                }
            };
            // Borrowed rather than drained so tests can inspect what was painted.
            let quads = &prepaint.quads;
            for quad in quads[..prepaint.backgrounds_start].iter().cloned() {
                window.paint_quad(quad);
            }
            paint_images(window, TerminalImageLayer::BelowBackground);
            for quad in quads[prepaint.backgrounds_start..prepaint.selection_start]
                .iter()
                .cloned()
            {
                window.paint_quad(quad);
            }
            paint_images(window, TerminalImageLayer::BelowText);
            for quad in quads[prepaint.selection_start..].iter().cloned() {
                window.paint_quad(quad);
            }
            for cell in &prepaint.cells {
                cell.line
                    .paint(
                        cell.origin,
                        prepaint.cell_size.height,
                        TextAlign::Left,
                        None,
                        window,
                        cx,
                    )
                    .ok();
            }
            prepaint.decorations.paint(
                bounds.origin,
                prepaint.cell_size,
                prepaint.underline_y,
                window,
            );
            // The positioned cells are done; hand the allocation back for the next frame.
            self.props.render_cache.borrow_mut().scratch_cells =
                std::mem::take(&mut prepaint.cells);
            paint_images(window, TerminalImageLayer::AboveText);
            for image in prepaint
                .images
                .iter()
                .filter(|image| image.layer == TerminalImageLayer::AboveText)
            {
                for quad in &quads[prepaint.selection_start..prepaint.blocks_start] {
                    let over = quad.bounds.intersect(&image.destination);
                    if over.size.width > px(0.) && over.size.height > px(0.) {
                        window.paint_quad(fill(over, quad.background));
                    }
                }
            }
            for quad in prepaint.overlay_quads.iter().cloned() {
                window.paint_quad(quad);
            }
            for cell in &prepaint.overlay_cells {
                cell.line
                    .paint(
                        cell.origin,
                        prepaint.cell_size.height,
                        TextAlign::Left,
                        None,
                        window,
                        cx,
                    )
                    .ok();
            }
        });

        let hitbox = prepaint.hitbox.clone();
        let view = self.view.clone();
        let terminal_size = self.props.terminal.size;
        let cell_size = prepaint.cell_size;
        let connection_key = self.props.connection_key;
        let pane_id = self.props.pane_id;
        let focus_handle = self.props.focus_handle.clone();
        let mouse_tracking = self.props.terminal.mouse_tracking;
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            if !phase.bubble() || !pointer_event_hits(&hitbox, event.position, window) {
                return;
            }
            let Some(button) = terminal_mouse_button(event.button) else {
                return;
            };
            let position = terminal_position(event.position, bounds, cell_size, terminal_size);
            if button == TerminalMouseButton::Left
                && event.modifiers.secondary(cx)
                && let Some(link) = view
                    .read(cx)
                    .terminal(connection_key, pane_id)
                    .and_then(|terminal| link_at(&terminal.view, position.row, position.column))
            {
                view.update(cx, |view, _| {
                    view.set_pressed_terminal_link(connection_key, pane_id, Some(link))
                });
                cx.stop_propagation();
                return;
            }
            view.update(cx, |view, _| {
                view.set_pressed_terminal_link(connection_key, pane_id, None)
            });
            let accepted = view.update(cx, |view, cx| {
                view.press_pane(connection_key, pane_id, window, cx)
            });
            if !accepted {
                return;
            }
            focus_handle.focus(window, cx);

            if button == TerminalMouseButton::Left
                && (mouse_tracking == TerminalMouseTracking::None || event.modifiers.shift)
            {
                view.update(cx, |view, cx| {
                    view.begin_selection(connection_key, pane_id, position, event.click_count, cx);
                });
                window.capture_pointer(hitbox.id);
                cx.stop_propagation();
                return;
            }
            if event.modifiers.shift {
                cx.stop_propagation();
                return;
            }
            if mouse_tracking != TerminalMouseTracking::None {
                let position = TerminalMousePosition {
                    row: position.row,
                    column: position.column,
                };
                let sent = view.update(cx, |view, cx| {
                    view.start_terminal_mouse_capture(
                        connection_key,
                        pane_id,
                        button,
                        TerminalMouseEvent::Button {
                            button,
                            pressed: true,
                            position,
                            modifiers: terminal_modifiers(event.modifiers),
                        },
                        cx,
                    )
                });
                if sent {
                    window.capture_pointer(hitbox.id);
                    cx.stop_propagation();
                }
            }
        });

        let hitbox = prepaint.hitbox.clone();
        let view = self.view.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if !phase.bubble() {
                return;
            }
            if view
                .read(cx)
                .terminal_mouse_gesture_owner()
                .is_some_and(|owner| owner != (connection_key, pane_id))
            {
                return;
            }
            if view.read(cx).is_selecting(connection_key, pane_id) {
                let position = terminal_position(event.position, bounds, cell_size, terminal_size);
                if event.dragging() {
                    view.update(cx, |view, cx| {
                        view.update_selection(connection_key, pane_id, position, cx)
                    });
                } else {
                    view.update(cx, |view, cx| {
                        view.end_selection(connection_key, pane_id, position, cx)
                    });
                    window.release_pointer();
                }
                cx.stop_propagation();
                return;
            }

            let hovered = hitbox
                .is_hovered(window)
                .then(|| {
                    let position =
                        terminal_position(event.position, bounds, cell_size, terminal_size);
                    view.read(cx)
                        .terminal(connection_key, pane_id)
                        .and_then(|terminal| link_at(&terminal.view, position.row, position.column))
                })
                .flatten();
            view.update(cx, |view, cx| {
                view.set_hovered_link(connection_key, pane_id, hovered, cx)
            });

            let captured = view
                .read(cx)
                .terminal_mouse_capture(connection_key, pane_id);
            if let Some(button) = captured {
                let position =
                    terminal_mouse_position(event.position, bounds, cell_size, terminal_size);
                if event.pressed_button.and_then(terminal_mouse_button) != Some(button) {
                    view.update(cx, |view, _| {
                        view.finish_terminal_mouse_capture(
                            connection_key,
                            pane_id,
                            button,
                            TerminalMouseEvent::Button {
                                button,
                                pressed: false,
                                position,
                                modifiers: terminal_modifiers(event.modifiers),
                            },
                        )
                    });
                    window.release_pointer();
                } else if matches!(
                    mouse_tracking,
                    TerminalMouseTracking::Drag | TerminalMouseTracking::Motion
                ) {
                    view.update(cx, |view, _| {
                        view.report_captured_terminal_mouse(
                            connection_key,
                            pane_id,
                            TerminalMouseEvent::Motion {
                                button: Some(button),
                                position,
                                modifiers: terminal_modifiers(event.modifiers),
                            },
                        )
                    });
                }
                cx.stop_propagation();
            } else if !event.modifiers.shift
                && mouse_tracking == TerminalMouseTracking::Motion
                && hitbox.is_hovered(window)
            {
                let position =
                    terminal_mouse_position(event.position, bounds, cell_size, terminal_size);
                let sent = view.update(cx, |view, _| {
                    view.report_terminal_motion(
                        connection_key,
                        pane_id,
                        TerminalMouseEvent::Motion {
                            button: None,
                            position,
                            modifiers: terminal_modifiers(event.modifiers),
                        },
                    )
                });
                if sent {
                    cx.stop_propagation();
                }
            }
        });

        let hitbox = prepaint.hitbox.clone();
        let view = self.view.clone();
        let mut released_link = None;
        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
            if phase.capture() {
                released_link = None;
                if event.button == MouseButton::Left {
                    let pressed = view.update(cx, |view, _| {
                        view.take_pressed_terminal_link(connection_key, pane_id)
                    });
                    if event.modifiers.secondary(cx)
                        && pointer_event_hits(&hitbox, event.position, window)
                    {
                        released_link = pressed;
                    }
                }
                return;
            }
            if !phase.bubble() {
                return;
            }
            if view
                .read(cx)
                .terminal_mouse_gesture_owner()
                .is_some_and(|owner| owner != (connection_key, pane_id))
            {
                return;
            }
            if let Some(pressed) = released_link.take() {
                let position =
                    terminal_mouse_position(event.position, bounds, cell_size, terminal_size);
                let matches_pressed = view
                    .read(cx)
                    .terminal(connection_key, pane_id)
                    .and_then(|terminal| link_at(&terminal.view, position.row, position.column))
                    .is_some_and(|released| {
                        released.uri == pressed.uri && released.range == pressed.range
                    });
                if matches_pressed {
                    cx.open_url(&pressed.uri);
                }
                cx.stop_propagation();
                return;
            }
            if event.button == MouseButton::Left
                && view.read(cx).is_selecting(connection_key, pane_id)
            {
                let position = terminal_position(event.position, bounds, cell_size, terminal_size);
                view.update(cx, |view, cx| {
                    view.end_selection(connection_key, pane_id, position, cx)
                });
                window.release_pointer();
                cx.stop_propagation();
                return;
            }
            let Some(button) = terminal_mouse_button(event.button) else {
                return;
            };
            let position =
                terminal_mouse_position(event.position, bounds, cell_size, terminal_size);
            let captured = view.update(cx, |view, _| {
                view.finish_terminal_mouse_capture(
                    connection_key,
                    pane_id,
                    button,
                    TerminalMouseEvent::Button {
                        button,
                        pressed: false,
                        position,
                        modifiers: terminal_modifiers(event.modifiers),
                    },
                )
            });
            if captured {
                window.release_pointer();
                cx.stop_propagation();
            }
        });

        let hitbox = prepaint.hitbox.clone();
        let view = self.view.clone();
        let scroll_remainder = self.props.scroll_remainder.clone();
        window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
            if !phase.bubble() || !hitbox.should_handle_scroll(window) {
                return;
            }
            if matches!(event.touch_phase, TouchPhase::Ended | TouchPhase::Cancelled) {
                *scroll_remainder.borrow_mut() = point(0., 0.);
                return;
            }
            if event.touch_phase == TouchPhase::Started {
                *scroll_remainder.borrow_mut() = point(0., 0.);
            }
            let precise_scroll = matches!(
                event.delta,
                ScrollDelta::Pixels(delta) if delta.x != px(0.) || delta.y != px(0.)
            );
            let (horizontal, vertical) = match event.delta {
                ScrollDelta::Pixels(delta) => {
                    let mut remainder = scroll_remainder.borrow_mut();
                    (
                        accumulated_wheel_steps(&mut remainder.x, delta.x / cell_size.width),
                        accumulated_wheel_steps(&mut remainder.y, delta.y / cell_size.height),
                    )
                }
                ScrollDelta::Lines(delta) => (delta.x, delta.y),
            };
            let position =
                terminal_mouse_position(event.position, bounds, cell_size, terminal_size);
            let modifiers = terminal_modifiers(event.modifiers);
            let directions = [
                (vertical, TerminalMouseWheel::Up, TerminalMouseWheel::Down),
                (
                    horizontal,
                    TerminalMouseWheel::Left,
                    TerminalMouseWheel::Right,
                ),
            ];
            let mut handled = false;
            for (delta, positive, negative) in directions {
                let amount = wheel_steps(delta);
                if amount == 0 {
                    continue;
                }
                handled |= view.update(cx, |view, cx| {
                    view.report_terminal_mouse(
                        connection_key,
                        pane_id,
                        TerminalMouseEvent::Wheel {
                            direction: if delta > 0. { positive } else { negative },
                            amount,
                            position,
                            modifiers,
                        },
                        true,
                        cx,
                    )
                });
            }
            if handled || precise_scroll {
                cx.stop_propagation();
            }
        });
    }
}

/// Where a cell stands in the Pane's search.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SearchMark {
    None,
    Found,
    Current,
}

struct SearchColors {
    background: Hsla,
    foreground: Hsla,
}

/// Each viewport cell's place in the search, empty without matches on screen.
fn search_marks(view: &TerminalView) -> Vec<SearchMark> {
    let search = &view.search;
    if search.matches.is_empty() && search.selected_match.is_none() {
        return Vec::new();
    }
    let mut marks = vec![SearchMark::None; view.cells.len()];
    let ranges = search
        .matches
        .iter()
        .map(|range| (range, SearchMark::Found))
        .chain(
            search
                .selected_match
                .iter()
                .map(|range| (range, SearchMark::Current)),
        );
    for (range, mark) in ranges {
        let Some((start, end)) = range.selected_cell_range(view.size.columns) else {
            continue;
        };
        let end = (end as usize).min(marks.len().saturating_sub(1));
        for cell in marks.iter_mut().take(end + 1).skip(start as usize) {
            *cell = mark;
        }
    }
    marks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_palette_reports_the_servers_default_colours() {
        assert_eq!(
            TerminalPalette::default().colors(),
            TerminalColors::default()
        );
    }

    /// ADR 0077: the selected match is marked over the others, and a range running past
    /// the grid stops at its last cell.
    #[test]
    fn search_marks_put_the_selected_match_over_the_others() {
        let blank = condr_core::TerminalCell {
            text: " ".into(),
            foreground: TerminalColor::Default,
            background: TerminalColor::Default,
            underline_color: TerminalColor::Default,
            flags: 0,
            hyperlink: None,
        };
        let range = |row, start, end| TerminalSelection {
            start: TerminalPosition {
                row,
                column: start,
                side: TerminalSide::Left,
            },
            end: TerminalPosition {
                row,
                column: end,
                side: TerminalSide::Right,
            },
            display_offset: 0,
        };
        let mut view = TerminalView {
            selection: None,
            revision: 1,
            size: TerminalSize::new(2, 4),
            display_offset: 0,
            history_rows: 0,
            search: Default::default(),
            mouse_tracking: TerminalMouseTracking::None,
            cells: vec![blank; 8],
            cursor: None,
            images: Vec::new(),
        };
        assert!(search_marks(&view).is_empty(), "no search, no marks");
        view.search.matches = vec![range(0, 1, 2), range(1, 2, 9)];
        view.search.selected_match = Some(range(0, 1, 2));
        use SearchMark::{Current, Found, None as No};
        assert_eq!(
            search_marks(&view),
            [No, Current, Current, No, No, No, Found, Found]
        );
    }

    #[test]
    fn hyperlink_runs_resolve_to_cell_ranges() {
        let cell = |text: &str, hyperlink: Option<&str>, flags| condr_core::TerminalCell {
            text: text.into(),
            foreground: TerminalColor::Default,
            background: TerminalColor::Default,
            underline_color: TerminalColor::Default,
            flags,
            hyperlink: hyperlink.map(SmolStr::new),
        };
        let mut cells = vec![
            cell("a", Some("https://a"), 0),
            cell("b", Some("https://a"), 0),
        ];
        cells.push(cell(" ", None, 0));
        cells.extend(
            "http://b"
                .chars()
                .map(|c| cell(&c.to_string(), Some("http://b"), DETECTED_LINK_FLAG)),
        );
        let view = TerminalView {
            selection: None,
            revision: 1,
            size: TerminalSize::new(1, cells.len() as u16),
            display_offset: 0,
            history_rows: 0,
            search: Default::default(),
            mouse_tracking: TerminalMouseTracking::None,
            cells,
            cursor: None,
            images: Vec::new(),
        };
        assert_eq!(
            link_at(&view, 0, 1),
            Some(HoveredTerminalLink {
                range: 0..2,
                uri: "https://a".into(),
                position: TerminalMousePosition { row: 0, column: 1 },
            })
        );
        assert_eq!(link_at(&view, 0, 2), None);
        assert_eq!(
            link_at(&view, 0, 5),
            Some(HoveredTerminalLink {
                range: 3..11,
                uri: "http://b".into(),
                position: TerminalMousePosition { row: 0, column: 5 },
            })
        );
    }

    #[test]
    fn block_elements_map_to_cell_filling_regions() {
        let color: Hsla = rgb(0xff7b72).into();
        let regions_for = |character: char| {
            let mut regions = Vec::new();
            assert!(
                collect_block_element_regions(&mut regions, character, 1, 2, color),
                "{character} should be handled as a block element"
            );
            regions
        };
        let region = |start_line: i64, start_col: i64, end_line: i64, end_col: i64| BlockRegion {
            start_line: 24 + start_line,
            start_col: 16 + start_col,
            end_line: 24 + end_line,
            end_col: 16 + end_col,
            color,
        };

        // The full block covers the whole cell, line height included.
        assert_eq!(regions_for('\u{2588}'), [region(0, 0, 23, 7)]);
        // The upper half block starts at the cell top, not at the font baseline.
        assert_eq!(regions_for('\u{2580}'), [region(0, 0, 11, 7)]);
        // The lower quarter block sits flush with the cell bottom.
        assert_eq!(regions_for('\u{2582}'), [region(18, 0, 23, 7)]);
        // The left one-eighth block hugs the left edge.
        assert_eq!(regions_for('\u{258F}'), [region(0, 0, 23, 0)]);
        // ▚ fills exactly its upper-left and lower-right quadrants.
        assert_eq!(
            regions_for('\u{259A}'),
            [region(0, 0, 11, 3), region(12, 4, 23, 7)]
        );
        // ░ approximates its stipple with a translucent full-cell fill.
        assert_eq!(regions_for('\u{2591}')[0].color, color.opacity(0.25));

        // U+1FB00 BLOCK SEXTANT-1 fills only the top-left 2x3 subcell.
        assert_eq!(regions_for('\u{1FB00}'), [region(0, 0, 7, 3)]);
        // U+1FB14 BLOCK SEXTANT-235 straddles the enumeration gap left by ▌.
        assert_eq!(
            regions_for('\u{1FB14}'),
            [
                region(0, 4, 7, 7),
                region(8, 0, 15, 3),
                region(16, 0, 23, 3)
            ]
        );
        // The last sextant fills everything but the top-left subcell.
        let last = regions_for('\u{1FB3B}');
        assert_eq!(last.len(), 5);
        assert!(
            !last.contains(&region(0, 0, 7, 3)),
            "the top-left subcell must stay empty"
        );

        let mut regions = Vec::new();
        assert!(
            !collect_block_element_regions(&mut regions, 'x', 0, 0, color),
            "ordinary text must keep going through font shaping"
        );
        assert!(
            !collect_block_element_regions(&mut regions, '\u{1FB3C}', 0, 0, color),
            "code points after the sextant range must not be treated as sextants"
        );
        assert!(regions.is_empty());
    }

    #[test]
    fn adjacent_block_regions_merge_into_larger_rectangles() {
        let orange: Hsla = rgb(0xff7b72).into();
        let blue: Hsla = rgb(0x58a6ff).into();
        let mut regions = Vec::new();
        // A row of three full blocks, a stacked full block below the first,
        // and a differently colored block at the end of the row.
        for column in 0..3 {
            collect_block_element_regions(&mut regions, '\u{2588}', 0, column, orange);
        }
        collect_block_element_regions(&mut regions, '\u{2588}', 0, 3, blue);
        collect_block_element_regions(&mut regions, '\u{2588}', 1, 0, orange);

        let merged = merge_block_regions(regions);
        assert_eq!(
            merged,
            [
                BlockRegion {
                    start_line: 0,
                    start_col: 0,
                    end_line: 23,
                    end_col: 23,
                    color: orange,
                },
                BlockRegion {
                    start_line: 0,
                    start_col: 24,
                    end_line: 23,
                    end_col: 31,
                    color: blue,
                },
                BlockRegion {
                    start_line: 24,
                    start_col: 0,
                    end_line: 47,
                    end_col: 7,
                    color: orange,
                },
            ]
        );

        // Two ▀ over two ▄ of the same color merge into one full-width band
        // via the quadratic fixpoint pass.
        let mut regions = Vec::new();
        collect_block_element_regions(&mut regions, '\u{2584}', 0, 0, orange);
        collect_block_element_regions(&mut regions, '\u{2584}', 0, 1, orange);
        collect_block_element_regions(&mut regions, '\u{2580}', 1, 0, orange);
        collect_block_element_regions(&mut regions, '\u{2580}', 1, 1, orange);
        assert_eq!(
            merge_block_regions(regions),
            [BlockRegion {
                start_line: 12,
                start_col: 0,
                end_line: 35,
                end_col: 15,
                color: orange,
            }]
        );
    }

    #[test]
    fn temporary_palette_resolves_terminal_colors_independently_from_ui_theme() {
        let palette = TerminalPalette::default();

        assert_eq!(
            terminal_color(TerminalColor::Default, true, &palette),
            palette.foreground
        );
        assert_eq!(
            terminal_color(TerminalColor::Default, false, &palette),
            palette.background
        );
        assert_eq!(
            terminal_color(TerminalColor::Indexed(1), true, &palette),
            palette.normal[1]
        );
        assert_eq!(
            terminal_color(TerminalColor::Indexed(9), true, &palette),
            palette.bright[1]
        );
        assert_eq!(
            terminal_color(
                TerminalColor::Rgb {
                    red: 0x12,
                    green: 0x34,
                    blue: 0x56,
                },
                true,
                &palette,
            ),
            rgb(0x123456).into()
        );
    }

    #[test]
    fn mouse_points_map_to_clamped_terminal_cells() {
        let bounds = Bounds::new(point(px(10.), px(20.)), size(px(80.), px(40.)));
        let cell_size = size(px(8.), px(10.));
        let terminal_size = TerminalSize::new(4, 10);

        assert_eq!(
            terminal_position(point(px(23.), px(35.)), bounds, cell_size, terminal_size),
            TerminalPosition {
                row: 1,
                column: 1,
                side: TerminalSide::Right,
            }
        );
        assert_eq!(
            terminal_position(point(px(500.), px(500.)), bounds, cell_size, terminal_size),
            TerminalPosition {
                row: 3,
                column: 9,
                side: TerminalSide::Right,
            }
        );
        assert_eq!(
            terminal_position(point(px(0.), px(0.)), bounds, cell_size, terminal_size).side,
            TerminalSide::Left
        );
    }

    #[test]
    fn selection_backgrounds_are_compacted_by_row() {
        let mut quads = Vec::new();
        push_selection_quads(
            &mut quads,
            TerminalSelection {
                start: TerminalPosition {
                    row: 0,
                    column: 2,
                    side: TerminalSide::Left,
                },
                end: TerminalPosition {
                    row: 2,
                    column: 7,
                    side: TerminalSide::Right,
                },
                display_offset: 0,
            },
            TerminalSize::new(4, 10),
            Bounds::new(point(px(0.), px(0.)), size(px(100.), px(40.))),
            size(px(10.), px(10.)),
            rgb(0xffffff).into(),
        );

        assert_eq!(quads.len(), 3);
    }

    #[test]
    fn terminal_grid_keeps_two_columns_at_narrow_widths() {
        assert_eq!(terminal_grid_extent(px(1.), px(10.), 2), 2);
        assert_eq!(terminal_grid_extent(px(20.), px(10.), 2), 2);
        assert_eq!(terminal_grid_extent(px(30.), px(10.), 2), 3);
        assert_eq!(terminal_grid_extent(px(1.), px(10.), 1), 1);
    }

    #[test]
    fn pixel_scroll_accumulates_whole_lines_and_drops_stale_direction() {
        let mut remainder = 0.;
        assert_eq!(accumulated_wheel_steps(&mut remainder, 0.4), 0.);
        assert_eq!(accumulated_wheel_steps(&mut remainder, 0.4), 0.);
        assert_eq!(accumulated_wheel_steps(&mut remainder, 0.4), 1.);
        assert!((remainder - 0.2).abs() < f32::EPSILON * 4.);

        assert_eq!(accumulated_wheel_steps(&mut remainder, -0.6), 0.);
        assert!((remainder + 0.6).abs() < f32::EPSILON * 4.);
    }
}
