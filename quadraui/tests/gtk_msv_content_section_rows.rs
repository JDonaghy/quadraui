//! A `SectionSize::Content` tree section on GTK is sized to the rows its
//! tree paints: every row of a content-sized section — including the
//! last row of a section holding one header and a single child — paints
//! in full, in a `ScrollMode::WholePanel` sidebar whose panel has room
//! for all of them.
#![cfg(feature = "gtk")]

use quadraui::gtk::testing::GtkDriver;
use quadraui::DrawsPrimitives;
use quadraui::{
    AppLogic, Backend, Decoration, FrameTree, Reaction, Rect, ScrollMode, SectionSize, Sidebar,
    SidebarSectionDef, StyledText, TreeRow, UiEvent, WidgetId,
};

const W: i32 = 360;
const H: i32 = 600;

struct ContentSidebar {
    sidebar: Sidebar,
}

fn row(path: Vec<u16>, text: &str, header: bool) -> TreeRow {
    TreeRow {
        path,
        indent: if header { 0 } else { 1 },
        icon: None,
        text: StyledText::plain(text),
        badge: None,
        is_expanded: header.then_some(true),
        decoration: if header {
            Decoration::Header
        } else {
            Decoration::Normal
        },
        edit: None,
        actions: Vec::new(),
    }
}

/// One milestone header plus `items` child rows.
fn group(milestone: &str, items: &[&str]) -> Vec<TreeRow> {
    let mut rows = vec![row(vec![0], milestone, true)];
    rows.extend(
        items
            .iter()
            .enumerate()
            .map(|(i, text)| row(vec![0, i as u16], text, false)),
    );
    rows
}

impl ContentSidebar {
    fn new(sections: &[(&str, Vec<TreeRow>)]) -> Self {
        let defs: Vec<SidebarSectionDef> = sections
            .iter()
            .map(|(title, _)| {
                let mut def = SidebarSectionDef::new(title.to_lowercase(), *title);
                def.show_chevron = true;
                def.size = SectionSize::Content;
                def
            })
            .collect();
        let mut sidebar = Sidebar::from_defs(WidgetId::new("content-sidebar"), &defs);
        for (i, (_, rows)) in sections.iter().enumerate() {
            sidebar.set_rows(i, rows.clone());
        }
        sidebar.scroll_mode = ScrollMode::WholePanel;
        Self { sidebar }
    }
}

impl AppLogic for ContentSidebar {
    type AreaId = ();

    fn render(&self, backend: &mut dyn Backend, _area: ()) {
        let v = backend.viewport();
        let rect = Rect::new(0.0, 0.0, v.width, v.height);
        let _ = backend.draw_dyn(rect, &self.sidebar, &());
    }

    fn frame_tree(&self, _area: ()) -> FrameTree {
        FrameTree::new()
    }

    fn handle(&mut self, _event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
        Reaction::Continue
    }
}

#[test]
fn a_content_section_with_one_child_paints_that_child_on_gtk() {
    let driver = GtkDriver::new(
        ContentSidebar::new(&[("REPO-A", group("Milestone one", &["#101 the lone issue"]))]),
        W,
        H,
    );
    assert!(
        driver.find_bounds("Milestone one").is_some(),
        "the milestone header row must paint"
    );
    assert!(
        driver.find_bounds("#101 the lone issue").is_some(),
        "the single child row of a content-sized section must paint"
    );
}

#[test]
fn every_row_of_stacked_content_sections_paints_on_gtk() {
    let driver = GtkDriver::new(
        ContentSidebar::new(&[
            ("REPO-A", group("Milestone one", &["#101 the lone issue"])),
            (
                "REPO-B",
                group("Milestone two", &["#201 first issue", "#202 second issue"]),
            ),
            (
                "REPO-C",
                group("Milestone three", &["#301 last lone issue"]),
            ),
        ]),
        W,
        H,
    );
    let mut last_bottom = 0.0_f32;
    for text in [
        "REPO-A",
        "Milestone one",
        "#101 the lone issue",
        "REPO-B",
        "Milestone two",
        "#201 first issue",
        "#202 second issue",
        "REPO-C",
        "Milestone three",
        "#301 last lone issue",
    ] {
        let b = driver
            .find_bounds(text)
            .unwrap_or_else(|| panic!("{text:?} must paint"));
        assert!(
            b.y + 0.5 >= last_bottom,
            "{text:?} at y={} overlaps the row above it (bottom {last_bottom})",
            b.y
        );
        last_bottom = b.y + b.height;
    }
}
