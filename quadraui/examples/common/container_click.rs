//! Clickable containers on the app layer: a row of file tiles, each a
//! `column` of an icon, a caption and a star button, addressed by one id.
//!
//! A click anywhere on a tile that its star button does not claim — the
//! icon, the caption, the tile's padding — selects the tile as a whole,
//! reported once under the tile's id through `Node::on_click`. A double
//! click opens it, through `Node::on` and the click's `double_click`
//! flag. The star button inside the tile keeps its own click: pressing it
//! stars the file without selecting the tile.

use quadraui::prelude::*;

/// The files the gallery shows, in tile order.
pub const FILES: [&str; 3] = ["notes.txt", "photo.png", "song.ogg"];

/// The id tile `idx` is addressed by.
pub fn tile_id(idx: usize) -> String {
    format!("tile-{idx}")
}

#[derive(Default)]
pub struct Gallery {
    /// The tile last clicked.
    pub selected: Option<usize>,
    /// The tile last double-clicked.
    pub opened: Option<usize>,
    /// Which files are starred.
    pub starred: [bool; FILES.len()],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Msg {
    Select(usize),
    Open(usize),
    Star(usize),
}

impl Gallery {
    pub fn new() -> Self {
        Self::default()
    }

    fn tile(&self, idx: usize) -> Node<Msg> {
        let name = FILES[idx];
        let star = if self.starred[idx] { "*" } else { " " };
        let marker = if self.selected == Some(idx) { ">" } else { " " };
        column([
            text(format!("{marker}[{}]", &name[name.len() - 3..])).content(),
            text(format!("{star}{name}")).content(),
            button("star").on_click(Msg::Star(idx)).content(),
        ])
        .id(&tile_id(idx))
        .padding(16.0)
        .on_click(Msg::Select(idx))
        .on(move |id, event| match event {
            UiEvent::ContainerClicked {
                container,
                double_click: true,
                ..
            } if *container == id => Some(Msg::Open(idx)),
            _ => None,
        })
    }

    fn status(&self) -> String {
        let name = |idx: Option<usize>| idx.map_or("-", |idx| FILES[idx]);
        format!(
            "Selected: {}  Opened: {}",
            name(self.selected),
            name(self.opened)
        )
    }
}

impl View for Gallery {
    type Msg = Msg;

    fn view(&self) -> Node<Msg> {
        column([
            text("Click a tile to select it, double-click to open; q quits").content(),
            row((0..FILES.len()).map(|idx| self.tile(idx)))
                .gap(16.0)
                .content(),
            text(self.status()).id("status").content(),
        ])
        .gap(16.0)
    }

    fn update(&mut self, msg: Msg) -> Command {
        match msg {
            Msg::Select(idx) => self.selected = Some(idx),
            Msg::Open(idx) => self.opened = Some(idx),
            Msg::Star(idx) => self.starred[idx] = !self.starred[idx],
        }
        Command::None
    }
}
