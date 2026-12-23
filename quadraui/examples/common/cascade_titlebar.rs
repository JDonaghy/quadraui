//! Backend-agnostic app code for the cascading style context demo
//! ([`tui_cascade_titlebar`]).
//!
//! [`CascadeTitlebarApp`] builds one [`quadraui::StyleContext`] for a
//! taller-than-usual title-bar row — surface, foreground, a `row_height`
//! token, [`quadraui::Align::Center`] and a doubled gap scale — and hands
//! it down to three mixed children laid out with
//! [`quadraui::layout::stack::stack_rects`]/[`quadraui::layout::stack::StackStyle::from_context`]:
//! a [`Label`], a decorative [`Leaf`] swatch, and a real [`quadraui::Button`].
//! The three centre on the title bar's cross (vertical) axis purely
//! because [`quadraui::layout::stack::StackStyle::from_context`] read
//! `Center` off the context — nothing here hardcodes an alignment — and
//! [`Leaf`] paints its own fill inverted from the context's own
//! `surface`/`fg` pair, proving both colours actually reached a child
//! rather than only being readable off the ambient theme.
//!
//! `Label`/`Leaf` are plain [`quadraui::Primitive`] types local to this
//! example, painted directly through their own `layout`/`paint_cells`
//! with a hand-built [`quadraui::PaintEnv`]/[`quadraui::LayoutCtx`] (the
//! same shape this crate's own `primitive` module doc shows for a
//! `Swatch`) — not through [`quadraui::DrawsPrimitives::draw_dyn`], since
//! that call path builds its own env/ctx and does not know about this
//! context. The `Button` *is* routed through `draw_dyn`/[`FrameTree`] as
//! usual, so it keeps ordinary focus/click behaviour; only its *rect*
//! comes from the cascading layout, not its paint.
//!
//! TUI-only (see `CLAUDE.md`'s "One backend per issue"); GTK/macOS/Win
//! parity for this seam is out of scope here.
//!
//! Controls:
//! - Tab / Enter / Space   focus + activate the close button
//! - click the close button toggles the status message
//! - q / Esc               quit

use std::cell::Cell;

#[cfg(feature = "tui")]
use quadraui::{CellSurface, CellSurfaceStyle};

use quadraui::layout::stack::{stack_rects, StackChild, StackStyle, NOMINAL_CELL_PX_WIDTH};
use quadraui::{
    A11yInfo, A11yPrimitive, Align, AppLogic, Backend, Button, ButtonVariant, Color,
    DrawsPrimitives, FrameTree, Key, LayoutCtx, NamedKey, NaturalSize, PaintEnv, PaintSurface,
    Primitive, Reaction, Rect, SectionSize, StatusBar, StatusBarSegment, StyleContext, Theme,
    UiEvent, WidgetId,
};

const BUTTON_ID: &str = "cascade-titlebar:close";
const TITLE: &str = "Title";
const CLOSE_LABEL: &str = "\u{d7}"; // ×

/// Height of the title-bar band, in whole TUI rows — taller than the
/// `1.0`-row children it holds, so [`Align::Center`] has visible room to
/// work with.
const TITLEBAR_ROWS: f32 = 3.0;
/// Main-axis width of each child, in whole TUI columns.
const LABEL_COLS: u16 = 5; // "Title"
const LEAF_COLS: u16 = 3;
const BUTTON_COLS: u16 = 6; // "[ × ]" plus a spare column

/// A small swatch leaf with no theme token of its own: it paints purely
/// from [`PaintEnv::style_context`], filled with the context's `fg` and
/// stroked in the context's `surface` — the fill/stroke pair inverted
/// from the title bar's own background (which paints with
/// `surface`/`fg` the other way round), so it stays visible sitting on
/// top of it and proves both colours actually reached this child rather
/// than one of them just matching the backdrop by coincidence.
struct Leaf;

impl A11yPrimitive for Leaf {
    fn a11y_info(&self) -> A11yInfo {
        A11yInfo::default()
    }
}

impl Primitive for Leaf {
    type Layout = Rect;
    type Event = ();

    fn layout(&self, _ctx: &LayoutCtx, rect: Rect) -> Rect {
        rect
    }

    fn paint(&self, layout: &Rect, surface: &mut dyn PaintSurface, env: &PaintEnv) {
        let bg = env.style_context.resolved_fg(env.theme());
        let fg = env.style_context.resolved_surface(env.theme());
        surface.surface_fill_rect(*layout, bg);
        surface.surface_stroke_rect(*layout, fg, 1.0);
    }

    #[cfg(feature = "tui")]
    fn paint_cells(&self, layout: &Rect, cells: &mut dyn CellSurface, env: &PaintEnv) {
        let bg = env.style_context.resolved_fg(env.theme());
        let fg = env.style_context.resolved_surface(env.theme());
        let swatch = CellSurfaceStyle {
            fg: Some(fg),
            bg: Some(bg),
            ..Default::default()
        };
        cells.fill(*layout, swatch);
    }
}

/// A one-line text label with no theme token of its own either: its
/// glyphs paint in [`PaintEnv::style_context`]'s own `fg`, over whatever
/// background the container already filled — proving the cascading
/// foreground alone (without a matching background override) still
/// reaches a plain text child.
struct Label(&'static str);

impl A11yPrimitive for Label {
    fn a11y_info(&self) -> A11yInfo {
        A11yInfo::default()
    }
}

impl Primitive for Label {
    type Layout = Rect;
    type Event = ();

    fn layout(&self, _ctx: &LayoutCtx, rect: Rect) -> Rect {
        rect
    }

    fn paint(&self, layout: &Rect, surface: &mut dyn PaintSurface, env: &PaintEnv) {
        let fg = env.style_context.resolved_fg(env.theme());
        surface.surface_draw_text_run(*layout, self.0, fg);
    }

    #[cfg(feature = "tui")]
    fn paint_cells(&self, layout: &Rect, cells: &mut dyn CellSurface, env: &PaintEnv) {
        let fg = env.style_context.resolved_fg(env.theme());
        let style = CellSurfaceStyle {
            fg: Some(fg),
            ..Default::default()
        };
        cells.put_str_clipped(
            layout.x as u16,
            layout.y as u16,
            self.0,
            layout.width as u16,
            style,
        );
    }
}

pub struct CascadeTitlebarApp {
    closed: Cell<bool>,
    /// This frame's `[label, leaf, button]` rects, cached at paint time
    /// for [`AppLogic::frame_tree`]/[`AppLogic::extra_tab_stops`] (both
    /// `&self`-only) to read back — the same `Cell`-stashing idiom
    /// [`super::style_classes_demo::StyleClassesDemo::button_rects`]
    /// already uses.
    rects: Cell<[Rect; 3]>,
}

impl CascadeTitlebarApp {
    pub fn new() -> Self {
        Self {
            closed: Cell::new(false),
            rects: Cell::new([Rect::default(); 3]),
        }
    }

    /// The cascading context this demo's title bar sets once: an accent
    /// surface/foreground pair distinct from the plain chrome
    /// background, a `row_height` token (a no-op on TUI, same as
    /// [`quadraui::Style::row_height`]'s own TUI story, but still
    /// readable off the context), [`Align::Center`] and a doubled gap.
    fn style_context(theme: &Theme) -> StyleContext {
        StyleContext::default()
            .with_surface(theme.accent_bg)
            .with_fg(theme.accent_fg)
            .with_row_height(32.0)
            .with_align(Align::Center)
            .with_gap_scale(2.0)
    }

    fn titlebar_rect(vp_width: f32) -> Rect {
        Rect::new(0.0, 0.0, vp_width, TITLEBAR_ROWS)
    }

    fn status_rect(vp: quadraui::Viewport) -> Rect {
        Rect::new(0.0, vp.height - 1.0, vp.width, 1.0)
    }

    /// `[label, leaf, button]` rects inside `titlebar`, inset by one
    /// column on each side: all three sized `Fixed` on the main axis
    /// (so their own width never depends on the context) and positioned
    /// on the cross axis purely by [`StackStyle::from_context`]'s own
    /// `align` — this is the whole point this example exists to show.
    fn child_rects(titlebar: Rect, ctx: &StyleContext) -> [Rect; 3] {
        let area = Rect::new(
            titlebar.x + 1.0,
            titlebar.y,
            (titlebar.width - 2.0).max(0.0),
            titlebar.height,
        );
        let stack_style = StackStyle::from_context(ctx, NOMINAL_CELL_PX_WIDTH);
        let children = [
            StackChild {
                size: SectionSize::Fixed(LABEL_COLS * NOMINAL_CELL_PX_WIDTH as u16),
                ..Default::default()
            },
            StackChild {
                size: SectionSize::Fixed(LEAF_COLS * NOMINAL_CELL_PX_WIDTH as u16),
                ..Default::default()
            },
            StackChild {
                size: SectionSize::Fixed(BUTTON_COLS * NOMINAL_CELL_PX_WIDTH as u16),
                ..Default::default()
            },
        ];
        // TUI's `char_width`/`line_height` are always `1.0` — every child
        // here is one row tall, well short of the taller `TITLEBAR_ROWS`
        // band, so `Align::Center` has visible leftover space to centre
        // them in.
        let rects = stack_rects(area, &children, stack_style, true, 1.0, 1.0, &mut |_| {
            NaturalSize::new(None, Some(1.0))
        });
        [rects[0], rects[1], rects[2]]
    }

    fn button(&self) -> Button {
        let mut button = Button::new(WidgetId::new(BUTTON_ID), CLOSE_LABEL);
        button.variant = ButtonVariant::Secondary;
        button.focused = true;
        button
    }

    fn status_bar(&self) -> StatusBar {
        let message = if self.closed.get() {
            "closed — Tab/Enter reopens".to_string()
        } else {
            "row_height=32 (cascading, no-op on TUI) — Enter=close q=quit".to_string()
        };
        StatusBar {
            id: WidgetId::new("cascade-titlebar:status"),
            left_segments: vec![StatusBarSegment {
                text: format!(" {message} "),
                fg: Color::rgb(255, 255, 255),
                bg: Color::rgb(40, 80, 120),
                bold: false,
                action_id: None,
            }],
            right_segments: Vec::new(),
        }
    }
}

impl Default for CascadeTitlebarApp {
    fn default() -> Self {
        Self::new()
    }
}

impl AppLogic for CascadeTitlebarApp {
    type AreaId = ();

    fn render(&self, backend: &mut dyn Backend, _area: ()) {
        let vp = backend.viewport();
        let _ = backend.draw_dyn(Self::status_rect(vp), &self.status_bar(), &());

        let theme = backend.theme();
        let style = backend.style();
        let line_height = backend.line_height();
        let char_width = backend.char_width();
        let nerd_fonts_enabled = backend.nerd_fonts_enabled();

        let ctx = Self::style_context(&theme);
        let titlebar = Self::titlebar_rect(vp.width);
        let rects = Self::child_rects(titlebar, &ctx);
        self.rects.set(rects);

        let layout_ctx = LayoutCtx::new(line_height, char_width, nerd_fonts_enabled)
            .with_style(&style)
            .with_style_context(ctx);
        let paint_env = PaintEnv::new(&theme, &style).with_style_context(ctx);

        #[cfg(feature = "tui")]
        if let Some(cells) = backend.cell_surface() {
            let bg = CellSurfaceStyle {
                bg: Some(ctx.resolved_surface(&theme)),
                ..Default::default()
            };
            cells.fill(titlebar, bg);

            let label = Label(TITLE);
            let label_layout = label.layout(&layout_ctx, rects[0]);
            label.paint_cells(&label_layout, cells, &paint_env);

            let leaf = Leaf;
            let leaf_layout = leaf.layout(&layout_ctx, rects[1]);
            leaf.paint_cells(&leaf_layout, cells, &paint_env);
        }

        if let Some(surface) = backend.paint_surface() {
            surface.surface_fill_rect(titlebar, ctx.resolved_surface(&theme));

            let label = Label(TITLE);
            let label_layout = label.layout(&layout_ctx, rects[0]);
            label.paint(&label_layout, surface, &paint_env);

            let leaf = Leaf;
            let leaf_layout = leaf.layout(&layout_ctx, rects[1]);
            leaf.paint(&leaf_layout, surface, &paint_env);
        }

        let _ = backend.draw_dyn(rects[2], &self.button(), &());
    }

    fn frame_tree(&self, _area: ()) -> FrameTree {
        let mut tree = FrameTree::new();
        let button = self.button();
        tree.push(button.id, self.rects.get()[2], Box::new(button));
        tree
    }

    fn extra_tab_stops(&self, _area: ()) -> Vec<(WidgetId, Rect)> {
        vec![(self.button().id, self.rects.get()[2])]
    }

    fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
        match event {
            UiEvent::KeyPressed {
                key: Key::Char('q') | Key::Named(NamedKey::Escape),
                ..
            } => Reaction::Exit,
            UiEvent::ButtonActivated { widget } if widget.as_str() == BUTTON_ID => {
                self.closed.set(!self.closed.get());
                Reaction::Redraw
            }
            UiEvent::WindowResized { .. } => Reaction::Redraw,
            _ => Reaction::Continue,
        }
    }
}
