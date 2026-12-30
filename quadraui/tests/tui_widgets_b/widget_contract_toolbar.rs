#![cfg(feature = "tui")]
//! Black-box `TuiDriver` test for `Toolbar` on the widget contract: the
//! bar reaches the frame as a type-erased `Surface::Widget`, is painted
//! through `DynWidget::paint` → `Primitive::paint_cells`, and is
//! registered in the app's `FrameTree` so input is routed through the
//! shared widget-contract engine — `UiEvent` into
//! `quadraui::runtime::preprocess_event`'s widget routing (hit test,
//! click-to-focus, `Interactive::handle`) and back out as the `UiEvent`
//! this test's own `AppLogic::handle` applies onto the owned `Toolbar`,
//! which the next `render` paints.
//!
//! Never a direct call into `Toolbar::click`/`Primitive::layout` that
//! would skip the routing engine; the direct-dispatch leg an
//! out-of-process binding host takes is
//! `primitives::toolbar::contract`'s own module tests.
//!
//! ## Exception: the cascading style context
//!
//! The bottom section of this file is the one deliberate exception to
//! the rule above. `Backend::draw_dyn` — the call `TuiDriver` drives
//! through on every render — always builds `PaintEnv::new` with the
//! empty default `StyleContext`; there is no `AppLogic`/`FrameTree` hook
//! for a host to attach one to a pushed `Surface::Widget`. A container
//! that resolves a cascading context for its children does so by
//! building `PaintEnv`/`LayoutCtx` by hand and calling
//! `Primitive::paint`/`paint_cells` directly (see
//! `examples/common/cascade_titlebar.rs`), so proving `Toolbar` reads
//! `PaintEnv::style_context` needs that same direct call — there is no
//! routing involved to skip, since painting carries no click/key
//! dispatch of its own.

use quadraui::tui::testing::TuiDriver;
use quadraui::{
    AppLogic, Backend, FrameTree, NamedKey, Reaction, Rect, ScreenLayout, Surface, Toolbar,
    ToolbarButton, ToolbarEvent, ToolbarOrientation, ToolbarOverflow, ToolbarOverflowPriorities,
    ToolbarVAlign, UiEvent, WidgetId,
};

const COLS: u16 = 48;
const ROWS: u16 = 6;
/// One row at the top of the screen, the shape a toolbar strip has.
const BAR: Rect = Rect::new(0.0, 0.0, 40.0, 1.0);

fn action(id: &str, label: &str, enabled: bool) -> ToolbarButton {
    ToolbarButton::Action {
        id: WidgetId::new(id),
        label: label.to_string(),
        icon: None,
        key_hint: None,
        enabled,
        is_active: false,
        tooltip: String::new(),
        spec: None,
    }
}

/// One toolbar, drawn and routed as a `Surface::Widget`, plus a record
/// of every event the host was told to apply.
struct ToolbarApp {
    bar: Toolbar,
    /// The strip the bar is pushed and routed at. A field rather than a
    /// constant so a wrapping / vertical / multi-row-valign case can ask
    /// for the taller strip its own shape needs.
    rect: Rect,
    applied: Vec<String>,
    /// The `rect` the most recent `MenuRequested`/`OverflowRequested`
    /// carried — surface-absolute, so a host can anchor a dropdown there
    /// without re-deriving the pill's bounds itself.
    last_anchor: Option<Rect>,
    /// The most recent `OverflowRequested::hidden` — the dropped button
    /// ids a host builds the `»` menu from without re-running the width
    /// budget.
    last_hidden: Vec<WidgetId>,
}

impl ToolbarApp {
    fn new() -> Self {
        Self {
            rect: BAR,
            bar: Toolbar::new(WidgetId::new("tb:main")).with_buttons(vec![
                action("tb:new", "New", true),
                ToolbarButton::Separator,
                action("tb:del", "Del", false),
                ToolbarButton::MenuButton {
                    id: WidgetId::new("tb:sort"),
                    label: "Sort".to_string(),
                    icon: None,
                    menu: vec![],
                },
            ]),
            applied: Vec::new(),
            last_anchor: None,
            last_hidden: Vec::new(),
        }
    }
}

impl AppLogic for ToolbarApp {
    type AreaId = ();

    fn render(&self, backend: &mut dyn Backend, _area: ()) {
        let mut frame = ScreenLayout::new();
        frame.push(Surface::Widget {
            rect: self.rect,
            widget: Box::new(self.bar.clone()),
        });
        frame.draw(backend);
    }

    fn frame_tree(&self, _area: ()) -> FrameTree {
        let mut tree = FrameTree::new();
        tree.push(self.bar.id, self.rect, Box::new(self.bar.clone()));
        tree
    }

    fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
        let UiEvent::Toolbar(id, toolbar) = event else {
            return Reaction::Continue;
        };
        if id != self.bar.id {
            return Reaction::Continue;
        }
        match toolbar {
            // `ButtonClicked`'s apply contract: the reported `is_active`
            // is the button's *new* state, so a toggle applies it
            // verbatim.
            ToolbarEvent::ButtonClicked { id, is_active } => {
                self.applied.push(format!("clicked({id}, {is_active})"));
                for button in &mut self.bar.buttons {
                    if let ToolbarButton::Action {
                        id: button_id,
                        is_active: active,
                        label,
                        ..
                    } = button
                    {
                        if *button_id == id {
                            *active = is_active;
                            *label = label.to_uppercase();
                        }
                    }
                }
            }
            ToolbarEvent::MenuRequested { id, rect } => {
                self.applied.push(format!("menu({id})"));
                self.last_anchor = Some(rect);
            }
            ToolbarEvent::OverflowRequested { id, rect, hidden } => {
                self.applied.push(format!("overflow({id})"));
                self.last_anchor = Some(rect);
                self.last_hidden = hidden;
            }
            _ => return Reaction::Continue,
        }
        Reaction::Redraw
    }
}

fn driver() -> TuiDriver<ToolbarApp> {
    let mut driver = TuiDriver::new(ToolbarApp::new(), COLS, ROWS);
    // Two deliberate single clicks on the same button back to back would
    // otherwise fold into one double-click.
    driver.set_double_click_folding(false);
    driver
}

#[test]
fn a_surface_widget_toolbar_paints_its_bracketed_buttons() {
    let driver = driver();
    assert!(driver.screen_contains("[ New ]"), "{}", driver.screen());
    assert!(driver.screen_contains("[ Del ]"), "{}", driver.screen());
    assert!(driver.screen_contains("Sort"), "{}", driver.screen());
    // The separator's own dim rule sits between the first two buttons.
    assert!(driver.screen_contains("│"), "{}", driver.screen());
}

#[test]
fn clicking_a_button_routes_a_button_clicked_event_through_the_engine() {
    let mut driver = driver();
    let (x, y) = driver.find("New").expect("the first button paints");
    driver.click(x, y);

    assert_eq!(
        driver.app().applied,
        vec!["clicked(tb:new, true)".to_string()],
        "{}",
        driver.screen()
    );
    // The host's own apply ran, so the next frame paints the new label.
    assert!(driver.screen_contains("[ NEW ]"), "{}", driver.screen());
}

#[test]
fn clicking_a_disabled_button_routes_nothing() {
    let mut driver = driver();
    let (x, y) = driver.find("Del").expect("the disabled button paints");
    driver.click(x, y);
    assert!(driver.app().applied.is_empty(), "{}", driver.screen());
}

#[test]
fn clicking_a_menu_button_requests_its_dropdown() {
    let mut driver = driver();
    let (x, y) = driver.find("Sort").expect("the menu button paints");
    driver.click(x, y);
    assert_eq!(
        driver.app().applied,
        vec!["menu(tb:sort)".to_string()],
        "{}",
        driver.screen()
    );

    // `rect` is the pill's own painted bounds in surface-absolute space
    // (this bar's strip sits at the screen origin, so that's the same
    // space the click landed in): it covers the clicked point and spans
    // more than the single cell `find` returned, since the pill paints
    // the whole bracketed label plus the trailing `▾`.
    let anchor = driver
        .app()
        .last_anchor
        .expect("MenuRequested carries its own rect");
    assert!(
        anchor.x <= x && x < anchor.x + anchor.width,
        "clicked x {x} outside anchor {anchor:?}"
    );
    assert!(
        anchor.y <= y && y < anchor.y + anchor.height,
        "clicked y {y} outside anchor {anchor:?}"
    );
    assert!(
        anchor.width > 1.0,
        "the anchor should span the whole pill, not one cell: {anchor:?}"
    );
}

#[test]
fn keyboard_navigation_skips_the_separator_and_the_disabled_button() {
    let mut driver = driver();
    // Click to focus first — nothing routes a key to the bar until the
    // widget-contract click-to-focus step has run. The click lands on
    // the first button, which parks the cursor there.
    let (x, y) = driver.find("New").expect("the first button paints");
    driver.click(x, y);
    assert_eq!(driver.app().applied.len(), 1);

    // Right moves past the separator and the disabled action, onto the
    // menu button; Enter then activates it.
    driver.press_named(NamedKey::Right);
    driver.press_named(NamedKey::Enter);
    assert_eq!(
        driver.app().applied.last().map(String::as_str),
        Some("menu(tb:sort)"),
        "{}",
        driver.screen()
    );

    // Left walks back to the first button, skipping the same two items.
    driver.press_named(NamedKey::Left);
    driver.press_named(NamedKey::Enter);
    assert!(
        driver
            .app()
            .applied
            .last()
            .expect("an event was applied")
            .starts_with("clicked(tb:new"),
        "{:?} / {}",
        driver.app().applied,
        driver.screen()
    );
}

/// The cursor crossing into the strip is the position the routing
/// engine delivers to an uncaptured widget (`PointerKind::Enter`), and
/// the bar answers it by tracking which button it landed on — a repaint
/// request, never a routed event.
#[test]
fn hovering_a_button_tints_it_without_routing_an_event() {
    let mut driver = driver();
    // Start the cursor off the bar, so moving onto it is an `Enter`.
    driver.mouse_move(2.0, 4.0);
    let (x, y) = driver.find("New").expect("the first button paints");
    let reaction = driver.mouse_move(x, y);
    assert!(
        matches!(reaction, Reaction::Redraw),
        "a hover change asks for a repaint: {reaction:?}"
    );
    assert!(driver.app().applied.is_empty());
    // The strip is unchanged otherwise — a hover is paint state, not a
    // layout change.
    assert!(driver.screen_contains("[ New ]"), "{}", driver.screen());
}

/// Four buttons wider than the 40-cell strip, the shape every overflow
/// case below starts from.
fn overlong_bar() -> Toolbar {
    Toolbar::new(WidgetId::new("tb:main")).with_buttons(vec![
        action("tb:alpha", "Alphabetical", true),
        action("tb:beta", "By modified", true),
        action("tb:gamma", "By size", true),
        action("tb:delta", "By kind", true),
    ])
}

/// A bar wider than its strip clips against the trailing edge — the
/// default `ToolbarOverflow::Clip` — and the clipped button is not
/// clickable.
#[test]
fn a_bar_too_wide_for_the_strip_clips_its_trailing_button() {
    let mut driver = driver();
    driver.app_mut().bar = overlong_bar();
    driver.render();

    let visible = driver.find("Alphabetical");
    assert!(visible.is_some(), "{}", driver.screen());
    let clipped = driver.find("By kind");
    assert!(
        clipped.is_none(),
        "the trailing button does not fit a 40-cell strip: {}",
        driver.screen()
    );
}

/// `Toolbar::with_overflow(Menu)` is read straight off the descriptor by
/// the widget contract, so a bar pushed as `Surface::Widget` grows the
/// trailing `»` affordance and a click on it routes
/// `ToolbarEvent::OverflowRequested` — no per-call options argument and
/// no second entry point anywhere in the host.
#[test]
fn a_menu_overflow_descriptor_paints_the_chevron_and_routes_its_click() {
    let mut driver = driver();
    driver.app_mut().bar = overlong_bar().with_overflow(ToolbarOverflow::Menu);
    driver.render();

    let (x, y) = driver
        .find("»")
        .unwrap_or_else(|| panic!("the overflow affordance paints: {}", driver.screen()));
    driver.click(x, y);
    assert_eq!(
        driver.app().applied.len(),
        1,
        "{:?} / {}",
        driver.app().applied,
        driver.screen()
    );
    assert!(
        driver.app().applied[0].starts_with("overflow("),
        "{:?} / {}",
        driver.app().applied,
        driver.screen()
    );
    let anchor = driver
        .app()
        .last_anchor
        .expect("OverflowRequested carries its own rect");
    assert!(
        anchor.x <= x && x < anchor.x + anchor.width,
        "clicked x {x} outside anchor {anchor:?}"
    );
    assert!(
        anchor.y <= y && y < anchor.y + anchor.height,
        "clicked y {y} outside anchor {anchor:?}"
    );
    assert_eq!(
        driver.app().last_hidden,
        vec![WidgetId::new("tb:gamma"), WidgetId::new("tb:delta")],
        "OverflowRequested::hidden must name every dropped button, in original bar order"
    );
}

/// `Toolbar::with_overflow_priorities` decides *which* item the `Menu`
/// ladder drops: the highest priority survives, so pinning the trailing
/// button keeps it on the bar and drops a leading one instead.
#[test]
fn overflow_priorities_on_the_descriptor_pick_which_button_survives() {
    let mut driver = driver();
    driver.app_mut().bar = overlong_bar()
        .with_overflow(ToolbarOverflow::Menu)
        .with_overflow_priorities(
            ToolbarOverflowPriorities::new().with(WidgetId::new("tb:delta"), 10),
        );
    driver.render();

    assert!(
        driver.find("By kind").is_some(),
        "the pinned trailing button survives: {}",
        driver.screen()
    );
    let (x, y) = driver
        .find("»")
        .unwrap_or_else(|| panic!("the overflow affordance paints: {}", driver.screen()));
    driver.click(x, y);
    assert_eq!(
        driver.app().last_hidden,
        vec![WidgetId::new("tb:beta"), WidgetId::new("tb:gamma")],
        "the next-lowest-priority buttons, not the pinned trailing one, must be \
         the ids OverflowRequested::hidden names"
    );
}

/// `Toolbar::with_overflow(Wrap)` flows the buttons that don't fit onto
/// a second row of a two-row strip, and the wrapped button is clickable
/// there — the routed hit test reads the same wrapped layout the paint
/// did.
#[test]
fn a_wrap_overflow_descriptor_paints_and_routes_a_second_row() {
    let mut driver = driver();
    driver.app_mut().rect = Rect::new(0.0, 0.0, 40.0, 2.0);
    driver.app_mut().bar = overlong_bar().with_overflow(ToolbarOverflow::Wrap);
    driver.render();

    let (x, y) = driver
        .find("By kind")
        .unwrap_or_else(|| panic!("the wrapped button paints: {}", driver.screen()));
    assert_eq!(
        y.floor(),
        1.0,
        "it wrapped onto the second row: {}",
        driver.screen()
    );

    driver.click(x, y);
    assert_eq!(
        driver.app().applied,
        vec!["clicked(tb:delta, true)".to_string()],
        "{}",
        driver.screen()
    );
}

/// `Toolbar::with_orientation(Vertical)` stacks one button per row,
/// again purely from the descriptor.
#[test]
fn a_vertical_descriptor_stacks_one_button_per_row() {
    let mut driver = driver();
    driver.app_mut().rect = Rect::new(0.0, 0.0, 20.0, 4.0);
    driver.app_mut().bar = overlong_bar().with_orientation(ToolbarOrientation::Vertical);
    driver.render();

    let (_, first) = driver
        .find("Alphabetical")
        .unwrap_or_else(|| panic!("the first item paints: {}", driver.screen()));
    let (_, second) = driver
        .find("By modified")
        .unwrap_or_else(|| panic!("the second item paints: {}", driver.screen()));
    assert_eq!(first.floor(), 0.0, "{}", driver.screen());
    assert_eq!(second.floor(), 1.0, "{}", driver.screen());
}

/// `Toolbar::with_valign(Bottom)` moves the button text to the bottom
/// row of a strip taller than one text row.
#[test]
fn a_bottom_valign_descriptor_paints_text_on_the_last_row() {
    let mut driver = driver();
    driver.app_mut().rect = Rect::new(0.0, 0.0, 40.0, 3.0);
    driver.app_mut().bar = driver.app().bar.clone().with_valign(ToolbarVAlign::Bottom);
    driver.render();

    let (_, row) = driver
        .find("New")
        .unwrap_or_else(|| panic!("the first button paints: {}", driver.screen()));
    assert_eq!(row.floor(), 2.0, "{}", driver.screen());
}

/// `Toolbar::with_item_gap` opens fixed blank space between adjacent
/// buttons on the cell grid — the second button's painted column shifts
/// right by exactly the gap, with the first button's own position
/// unchanged.
#[test]
fn an_item_gap_descriptor_shifts_the_second_button_by_the_gap() {
    let mut driver = driver();
    driver.app_mut().bar = Toolbar::new(WidgetId::new("tb:main")).with_buttons(vec![
        action("tb:first", "First", true),
        action("tb:second", "Second", true),
    ]);
    driver.render();
    let (first_x, _) = driver
        .find("First")
        .unwrap_or_else(|| panic!("the first button paints: {}", driver.screen()));
    let (gapless_x, _) = driver
        .find("Second")
        .unwrap_or_else(|| panic!("the second button paints: {}", driver.screen()));

    driver.app_mut().bar = driver.app().bar.clone().with_item_gap(3.0);
    driver.render();
    let (first_x_with_gap, _) = driver
        .find("First")
        .unwrap_or_else(|| panic!("the first button still paints: {}", driver.screen()));
    let (gapped_x, _) = driver
        .find("Second")
        .unwrap_or_else(|| panic!("the second button still paints: {}", driver.screen()));

    assert_eq!(
        first_x_with_gap,
        first_x,
        "the leading item's own position never moves: {}",
        driver.screen()
    );
    assert_eq!(
        gapped_x - gapless_x,
        3.0,
        "the gap opens exactly 3 cells before the second button: {}",
        driver.screen()
    );
}

// ── Split buttons, and pull-down buttons inside a Group ─────────────────────

fn split(id: &str, label: &str) -> ToolbarButton {
    ToolbarButton::SplitButton {
        id: WidgetId::new(id),
        label: label.to_string(),
        icon: None,
        menu: vec![],
        enabled: true,
        is_active: false,
        tooltip: String::new(),
        spec: None,
    }
}

/// A top-level split "Paste", then a `Group` holding a split "Sum" and a
/// menu button "Format" — the ribbon shapes a split and a menu button
/// take.
fn split_driver() -> TuiDriver<ToolbarApp> {
    let app = ToolbarApp {
        bar: Toolbar::new(WidgetId::new("tb:main")).with_buttons(vec![
            split("tb:paste", "Paste"),
            ToolbarButton::Group {
                id: WidgetId::new("tb:edit"),
                items: vec![
                    split("tb:sum", "Sum"),
                    ToolbarButton::MenuButton {
                        id: WidgetId::new("tb:fmt"),
                        label: "Format".to_string(),
                        icon: None,
                        menu: vec![],
                    },
                ],
                exclusive: false,
                label: None,
                caption: None,
            },
        ]),
        ..ToolbarApp::new()
    };
    let mut driver = TuiDriver::new(app, COLS, ROWS);
    driver.set_double_click_folding(false);
    driver
}

#[test]
fn a_split_button_paints_its_label_and_a_chevron_after_a_divider() {
    let driver = split_driver();
    assert!(driver.screen_contains("[ Paste │▾]"), "{}", driver.screen());
    assert!(driver.screen_contains("Sum │▾"), "{}", driver.screen());
}

#[test]
fn a_menu_button_inside_a_group_paints_its_label_and_chevron() {
    let driver = split_driver();
    assert!(driver.screen_contains("Format ▾"), "{}", driver.screen());
}

#[test]
fn clicking_a_split_buttons_body_runs_its_action() {
    let mut driver = split_driver();
    let (x, y) = driver.find("Paste").expect("the split paints");
    driver.click(x, y);
    let (x, y) = driver.find("Sum").expect("the grouped split paints");
    driver.click(x, y);
    assert_eq!(
        driver.app().applied,
        vec![
            "clicked(tb:paste, true)".to_string(),
            "clicked(tb:sum, true)".to_string()
        ],
        "{}",
        driver.screen()
    );
}

#[test]
fn clicking_a_split_buttons_chevron_requests_its_menu() {
    let mut driver = split_driver();
    let paste = driver.find_bounds("[ Paste │▾]").expect("the split paints");
    // The `▾` is the strip's second-to-last cell.
    driver.click(paste.x + paste.width - 2.0, paste.y);
    let sum = driver
        .find_bounds("Sum │▾")
        .expect("the grouped split paints");
    driver.click(sum.x + sum.width - 1.0, sum.y);
    assert_eq!(
        driver.app().applied,
        vec!["menu(tb:paste)".to_string(), "menu(tb:sum)".to_string()],
        "{}",
        driver.screen()
    );
    // The menu anchors at the whole button, not just the chevron cell.
    let anchor = driver
        .app()
        .last_anchor
        .expect("MenuRequested carries a rect");
    assert!(anchor.x <= sum.x && anchor.width > 2.0, "{anchor:?}");
}

#[test]
fn clicking_a_menu_button_inside_a_group_requests_its_dropdown() {
    let mut driver = split_driver();
    let (x, y) = driver
        .find("Format")
        .expect("the grouped menu button paints");
    driver.click(x, y);
    assert_eq!(
        driver.app().applied,
        vec!["menu(tb:fmt)".to_string()],
        "{}",
        driver.screen()
    );
}

/// Hovering the chevron tints the body too: one shared hover look.
#[test]
fn hovering_a_split_buttons_chevron_tints_both_halves() {
    let mut driver = split_driver();
    driver.mouse_move(2.0, 4.0);
    let paste = driver.find_bounds("[ Paste │▾]").expect("the split paints");
    let (body_x, row) = (paste.x as u16 + 2, paste.y as u16);
    let resting = driver.style_at(body_x, row).expect("a body cell");
    driver.mouse_move(paste.x + paste.width - 2.0, paste.y);
    let hovered = driver.style_at(body_x, row).expect("a body cell");
    let chevron = driver
        .style_at((paste.x + paste.width) as u16 - 2, row)
        .expect("the chevron cell");
    assert_ne!(resting.bg, hovered.bg, "the body tints on a chevron hover");
    assert_eq!(hovered.bg, chevron.bg, "both halves share one tint");
    assert!(driver.app().applied.is_empty());
}

#[test]
fn alt_down_on_a_focused_split_opens_its_menu() {
    let mut driver = split_driver();
    let (x, y) = driver.find("Paste").expect("the split paints");
    driver.click(x, y);
    driver.dispatch(UiEvent::KeyPressed {
        key: quadraui::Key::Named(NamedKey::Down),
        modifiers: quadraui::Modifiers {
            alt: true,
            ..Default::default()
        },
        repeat: false,
    });
    assert_eq!(
        driver.app().applied,
        vec![
            "clicked(tb:paste, true)".to_string(),
            "menu(tb:paste)".to_string()
        ],
        "{}",
        driver.screen()
    );
}

// ── Cascading style context (#3731) ─────────────────────────────────────────

mod style_context {
    use super::action;
    use quadraui::primitives::toolbar::cell_paint::draw_toolbar_with_options;
    use quadraui::tui::BufferCellSurface;
    use quadraui::{
        Color, PaintEnv, Primitive, Rect, Style, StyleContext, Theme, Toolbar, ToolbarPaintOptions,
        WidgetId,
    };
    use ratatui::buffer::Buffer;
    use ratatui::layout::Rect as CellRect;

    const AREA: CellRect = CellRect::new(0, 0, 12, 1);

    fn one_button_bar() -> Toolbar {
        Toolbar::new(WidgetId::new("tb:ctx")).with_buttons(vec![action("tb:a", "A", true)])
    }

    fn cell_layout(bar: &Toolbar) -> quadraui::primitives::toolbar::ToolbarPrimitiveLayout {
        Primitive::layout(
            bar,
            &quadraui::LayoutCtx::new(1.0, 1.0, false),
            Rect::new(0.0, 0.0, AREA.width as f32, AREA.height as f32),
        )
    }

    fn paint(bar: &Toolbar, env: &PaintEnv) -> Buffer {
        let mut buf = Buffer::empty(AREA);
        Primitive::paint_cells(
            bar,
            &cell_layout(bar),
            &mut BufferCellSurface::new(&mut buf),
            env,
        );
        buf
    }

    /// With no explicit [`Toolbar::bg`], a cascading
    /// [`StyleContext::surface`]/[`StyleContext::fg`] paints the bar
    /// exactly as overriding [`Theme::header_bg`]/[`Theme::foreground`]
    /// directly would — proving the context actually reaches the same
    /// fill/text-colour path a bare `Theme` token drives.
    #[test]
    fn style_context_surface_and_fg_tint_the_bar_like_their_theme_tokens_would() {
        let style = Style::default();
        let surface_tint = Color::rgb(10, 20, 30);
        let fg_tint = Color::rgb(220, 221, 222);
        let bar = one_button_bar();

        let ctx = StyleContext::default()
            .with_surface(surface_tint)
            .with_fg(fg_tint);
        let via_context = paint(
            &bar,
            &PaintEnv::new(&Theme::default(), &style).with_style_context(ctx),
        );

        let themed = Theme {
            header_bg: surface_tint,
            foreground: fg_tint,
            ..Theme::default()
        };
        let via_theme_token = paint(&bar, &PaintEnv::new(&themed, &style));

        assert_eq!(
            via_context, via_theme_token,
            "a cascading surface/fg must paint byte-identically to the \
             equivalent header_bg/foreground override"
        );
    }

    /// A bar with its own explicit [`Toolbar::bg`] keeps it regardless of
    /// what an ancestor's cascading context carries — the context only
    /// ever supplies a *default*.
    #[test]
    fn an_explicit_bar_bg_still_wins_over_the_cascading_context() {
        let style = Style::default();
        let theme = Theme::default();
        let explicit_bg = Color::rgb(40, 40, 40);
        let context_surface = Color::rgb(200, 10, 10);
        let mut bar = one_button_bar();
        bar.bg = Some(explicit_bg);

        let ctx = StyleContext::default().with_surface(context_surface);
        let with_context = paint(&bar, &PaintEnv::new(&theme, &style).with_style_context(ctx));
        let without_context = paint(&bar, &PaintEnv::new(&theme, &style));

        assert_eq!(
            with_context, without_context,
            "an explicit Toolbar::bg must not be overridden by the ambient context"
        );
    }

    /// The empty `StyleContext` every call site starts from — unless it
    /// attaches its own, like every test above this `mod` — paints
    /// byte-identically to the pre-cascading-context entry point, so a
    /// bar with no ancestor context is unaffected by this feature.
    #[test]
    fn the_empty_style_context_paints_identically_to_the_legacy_entry_point() {
        let style = Style::default();
        let theme = Theme::default();
        let bar = one_button_bar();

        let via_contract = paint(&bar, &PaintEnv::new(&theme, &style));

        let mut via_legacy = Buffer::empty(AREA);
        let _ = draw_toolbar_with_options(
            &mut BufferCellSurface::new(&mut via_legacy),
            AREA,
            &bar,
            &theme,
            None,
            None,
            ToolbarPaintOptions::default(),
        );

        assert_eq!(via_contract, via_legacy);
    }
}
