#![cfg(any(feature = "tui", feature = "gtk"))]
//! Black-box paint test for `Container` on the widget contract: a nested
//! `Row > Column > Row > leaf` tree, painted as a single
//! `Surface::Widget` through `DrawsPrimitives::draw_dyn`, lands every
//! leaf's text at the rect `Container::layout` resolved for it — on
//! TUI's cell grid and on GTK's pixel surface, with no app-side
//! placement of its own.

use quadraui::{
    AppLogic, Backend, Child, Chrome, Container, DrawsPrimitives, Flow, Reaction, Rect,
    TextDisplay, TextDisplayLine, UiEvent, WidgetId,
};

fn leaf(id: &str, text: &str) -> TextDisplay {
    let mut display = TextDisplay::new(WidgetId::new(id));
    display.lines = vec![TextDisplayLine::plain(text)];
    display
}

/// `Row [ Column [ Row [ leaf("TOP") ], leaf("BOTTOM") ], leaf("RIGHT") ]`
/// — three levels of nesting, so a single leaf (`TOP`) is reached through
/// three containers' own layouts before it paints.
fn nested_tree() -> Container {
    let inner_row = Container::new(WidgetId::new("inner_row"), Flow::Row)
        .with_children([Child::new(leaf("top", "TOP"))]);
    let column = Container::new(WidgetId::new("column"), Flow::Column)
        .with_children([Child::new(inner_row), Child::new(leaf("bottom", "BOTTOM"))]);
    Container::new(WidgetId::new("outer_row"), Flow::Row)
        .with_children([Child::new(column), Child::new(leaf("right", "RIGHT"))])
}

struct ContainerApp {
    root: Container,
    rect: Rect,
}

impl AppLogic for ContainerApp {
    type AreaId = ();

    fn render(&self, backend: &mut dyn Backend, _area: ()) {
        backend.draw_dyn(self.rect, &self.root, &());
    }

    fn handle(&mut self, _event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
        Reaction::Continue
    }
}

#[cfg(feature = "tui")]
mod tui {
    use super::*;
    use quadraui::tui::testing::TuiDriver;

    const RECT: Rect = Rect::new(0.0, 0.0, 20.0, 4.0);

    #[test]
    fn tui_paints_every_nested_leaf_at_its_containers_resolved_rect() {
        let driver = TuiDriver::new(
            ContainerApp {
                root: nested_tree(),
                rect: RECT,
            },
            20,
            4,
        );
        let top = driver
            .find("TOP")
            .unwrap_or_else(|| panic!("TOP painted:\n{}", driver.screen()));
        let bottom = driver
            .find("BOTTOM")
            .unwrap_or_else(|| panic!("BOTTOM painted:\n{}", driver.screen()));
        let right = driver
            .find("RIGHT")
            .unwrap_or_else(|| panic!("RIGHT painted:\n{}", driver.screen()));

        // The column stacks `inner_row` (holding TOP) above BOTTOM.
        assert!(
            top.1 < bottom.1,
            "TOP must paint above BOTTOM in the nested column: {}",
            driver.screen()
        );
        // The outer row places the whole column to the left of RIGHT.
        assert!(
            top.0 < right.0 && bottom.0 < right.0,
            "the column must paint left of RIGHT: {}",
            driver.screen()
        );
    }

    /// `primitive::painted_hit` answers by the nested leaf's own id, not
    /// any of the three `Container`s wrapping it — `draw_dyn` records
    /// every descendant [`Container::children`] holds, to any depth, not
    /// only the root widget it was called with.
    #[test]
    fn painted_hit_answers_nested_descendants_by_their_own_id() {
        let driver = TuiDriver::new(
            ContainerApp {
                root: nested_tree(),
                rect: RECT,
            },
            20,
            4,
        );
        let top = driver
            .find("TOP")
            .unwrap_or_else(|| panic!("TOP painted:\n{}", driver.screen()));

        let hit = quadraui::primitive::painted_hit(top.0, top.1);
        assert_eq!(
            hit.map(|(id, _)| id),
            Some(WidgetId::new("top")),
            "painted_hit must answer the nested leaf's own id, not a Row/Column wrapper"
        );
    }

    /// A clickable ancestor container, pointer-routed through the real
    /// `FrameTree` + `TuiDriver` path: `Row(row, clickable)[ Column(column)[
    /// leaf, fixed to its own single top row ] ]`. A click in the
    /// column's own gap below the leaf reaches neither the leaf nor the
    /// `Column` — its `Interactive::handle` always ignores a press — so
    /// the routing engine's ancestor-bubbling walk offers the press to
    /// the clickable `Row` enclosing it, which reports it as
    /// `UiEvent::ContainerClicked` under its own id.
    struct ClickableRowApp {
        rect: Rect,
        events: Vec<UiEvent>,
    }

    impl ClickableRowApp {
        fn build(&self) -> Container {
            let column =
                Container::new(WidgetId::new("column"), Flow::Column).with_children([Child::new(
                    leaf("leaf", "X"),
                )
                .with_size(quadraui::layout::stack::StackChild {
                    size: quadraui::SectionSize::Fixed(1),
                    min: None,
                    max: None,
                })]);
            Container::new(WidgetId::new("row"), Flow::Row)
                .with_children([Child::new(column)])
                .with_clickable(true)
        }
    }

    impl AppLogic for ClickableRowApp {
        type AreaId = ();

        fn render(&self, backend: &mut dyn Backend, _area: ()) {
            backend.draw_dyn(self.rect, &self.build(), &());
        }

        fn frame_tree(&self, _area: ()) -> quadraui::FrameTree {
            let mut tree = quadraui::FrameTree::new();
            tree.push(WidgetId::new("row"), self.rect, Box::new(self.build()));
            tree
        }

        fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
            self.events.push(event);
            Reaction::Continue
        }
    }

    #[test]
    fn tui_a_clickable_container_answers_a_press_its_child_ignores() {
        let mut driver = TuiDriver::new(
            ClickableRowApp {
                rect: Rect::new(0.0, 0.0, 20.0, 6.0),
                events: Vec::new(),
            },
            20,
            6,
        );

        // Below the leaf's own fixed top row, inside the column's gap.
        driver.click(1.0, 4.0);

        assert_eq!(
            driver.app().events,
            vec![UiEvent::ContainerClicked {
                container: WidgetId::new("row"),
                button: quadraui::MouseButton::Left,
                double_click: false,
            }],
            "the clickable Row must answer the press its Column ignored:\n{}",
            driver.screen()
        );
    }

    /// A non-focusable widget that always answers [`quadraui::Handled::Consumed`]
    /// — the shape of a modal `Dialog` with no buttons, or a `StatusBar`,
    /// intercepting a click on its own box rather than ignoring it.
    struct PassiveConsumer;

    impl quadraui::A11yPrimitive for PassiveConsumer {
        fn a11y_info(&self) -> quadraui::A11yInfo {
            quadraui::A11yInfo::default()
        }
    }

    impl quadraui::Primitive for PassiveConsumer {
        type Layout = Rect;
        type Event = ();

        fn layout(&self, _ctx: &quadraui::LayoutCtx, rect: Rect) -> Rect {
            rect
        }

        fn paint(
            &self,
            _layout: &Rect,
            _surface: &mut dyn quadraui::PaintSurface,
            _env: &quadraui::PaintEnv,
        ) {
        }
    }

    impl quadraui::Interactive for PassiveConsumer {
        type State = ();
        type Action = quadraui::Never;

        fn handle(
            &self,
            _state: &mut (),
            event: &quadraui::RoutedEvent,
            _layout: &Rect,
            _cx: &mut quadraui::EventCx,
        ) -> quadraui::Handled<quadraui::Never> {
            match event {
                quadraui::RoutedEvent::Pointer { .. } => quadraui::Handled::Consumed,
                _ => quadraui::Handled::Ignored,
            }
        }
    }

    struct PassiveConsumerApp {
        rect: Rect,
        events: Vec<UiEvent>,
    }

    impl AppLogic for PassiveConsumerApp {
        type AreaId = ();

        fn render(&self, backend: &mut dyn Backend, _area: ()) {
            backend.draw_dyn(self.rect, &PassiveConsumer, &());
        }

        fn frame_tree(&self, _area: ()) -> quadraui::FrameTree {
            let mut tree = quadraui::FrameTree::new();
            tree.push(
                WidgetId::new("passive"),
                self.rect,
                Box::new(PassiveConsumer),
            );
            tree
        }

        fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
            self.events.push(event);
            Reaction::Continue
        }
    }

    /// The blocking regression: a flat tree (`tree.push`'s root has no
    /// parent and no `FrameTreeContainer` under it) whose only widget is
    /// non-focusable and answers every press with `Handled::Consumed`.
    /// `route_press` must keep that `Claimed` rather than letting the
    /// press bubble past the ancestor walk and the flat-container
    /// fallback into a raw `UiEvent::MouseDown` the app never asked for.
    #[test]
    fn tui_a_passive_widget_that_consumes_a_press_keeps_it_claimed() {
        let mut driver = TuiDriver::new(
            PassiveConsumerApp {
                rect: Rect::new(0.0, 0.0, 20.0, 6.0),
                events: Vec::new(),
            },
            20,
            6,
        );

        driver.click(1.0, 1.0);

        assert!(
            driver.app().events.is_empty(),
            "a press a non-focusable widget consumed must not reach app.handle as a raw event: {:?}",
            driver.app().events
        );
    }

    /// `Chrome::Group`'s caption lands in the top border and the child
    /// still paints inside the content rect the border/padding carve
    /// out of it — the acceptance bar's "chrome paints before children
    /// and children clip to the content rect", exercised end to end
    /// through the real `TuiBackend` rather than a synthetic surface.
    #[test]
    fn tui_group_chrome_captions_the_border_and_insets_its_child() {
        let root = Container::new(WidgetId::new("group"), Flow::Row)
            .with_chrome(Chrome::Group {
                caption: "Box".into(),
            })
            .with_children([Child::new(leaf("child", "HELLO"))]);
        let driver = TuiDriver::new(ContainerApp { root, rect: RECT }, 20, 4);
        assert!(
            driver.screen_contains("Box"),
            "caption must paint into the top border:\n{}",
            driver.screen()
        );
        let hello = driver
            .find("HELLO")
            .unwrap_or_else(|| panic!("HELLO painted:\n{}", driver.screen()));
        assert!(
            hello.1 >= 1.0 && hello.0 >= 1.0,
            "the child must paint inside the border, not on top of it: {}",
            driver.screen()
        );
    }
}

#[cfg(feature = "gtk")]
mod gtk {
    use super::*;
    use quadraui::gtk::testing::GtkDriver;

    const RECT: Rect = Rect::new(0.0, 0.0, 300.0, 120.0);

    #[test]
    fn gtk_paints_every_nested_leaf_at_its_containers_resolved_rect() {
        let driver = GtkDriver::new(
            ContainerApp {
                root: nested_tree(),
                rect: RECT,
            },
            320,
            140,
        );
        let top = driver
            .find("TOP")
            .unwrap_or_else(|| panic!("TOP painted: {:?}", driver.painted_texts()));
        let bottom = driver
            .find("BOTTOM")
            .unwrap_or_else(|| panic!("BOTTOM painted: {:?}", driver.painted_texts()));
        let right = driver
            .find("RIGHT")
            .unwrap_or_else(|| panic!("RIGHT painted: {:?}", driver.painted_texts()));

        assert!(
            top.1 < bottom.1,
            "TOP must paint above BOTTOM in the nested column: {:?}",
            driver.painted_texts()
        );
        assert!(
            top.0 < right.0 && bottom.0 < right.0,
            "the column must paint left of RIGHT: {:?}",
            driver.painted_texts()
        );
    }

    /// Acceptance scenario: a selected [`Chrome::Frame`] tile reads by its
    /// rounded highlight — sampled as a real pixel on the pixel test
    /// backend's Cairo surface, not a recorded paint call, so a backend
    /// regression in the rounded-rect path would fail this the same way
    /// a visual bug would.
    #[test]
    fn gtk_selected_frame_chrome_fills_with_the_selection_colour() {
        let root = Container::new(WidgetId::new("tile"), Flow::Row)
            .with_chrome(Chrome::Frame)
            .with_selected(true);
        let mut driver = GtkDriver::new(ContainerApp { root, rect: RECT }, 320, 140);
        let theme = quadraui::Theme::default();
        let expect = theme.selected_bg;
        // Well inside the border/corner-radius band, far from both.
        let (r, g, b) = driver.pixel(150, 60);
        let close = |a: u8, b: u8| (a as i32 - b as i32).abs() <= 6;
        assert!(
            close(r, expect.r) && close(g, expect.g) && close(b, expect.b),
            "selected Frame chrome must fill with theme.selected_bg {:?}, sampled rgb({r}, {g}, {b})",
            expect
        );
    }

    /// `Chrome::Fill` paints the full box, not only the glyph cells a
    /// child happens to paint over — sampled at a point no child's text
    /// reaches.
    #[test]
    fn gtk_fill_chrome_covers_the_whole_box() {
        let root = Container::new(WidgetId::new("fill"), Flow::Row).with_chrome(Chrome::Fill);
        let mut driver = GtkDriver::new(ContainerApp { root, rect: RECT }, 320, 140);
        let theme = quadraui::Theme::default();
        let expect = theme.surface_bg;
        let (r, g, b) = driver.pixel(10, 10);
        let close = |a: u8, b: u8| (a as i32 - b as i32).abs() <= 6;
        assert!(
            close(r, expect.r) && close(g, expect.g) && close(b, expect.b),
            "Chrome::Fill must cover the box's own corner, got rgb({r}, {g}, {b}) want {:?}",
            expect
        );
    }
}
