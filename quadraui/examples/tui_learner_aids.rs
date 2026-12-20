//! Learner-widgets `AppLogic` + `quadraui::tui::run` example.
//!
//! `g` starts a pending prefix — the pending-keys strip and the
//! which-key popup both appear; `gg`/`g_` run a registered motion, any
//! other key or `Esc` clears the prefix. See
//! `examples/common/learner_aids_demo.rs`'s module doc for the full
//! control list.
//!
//! ```sh
//! cargo run --example tui_learner_aids --features tui
//! ```

#[path = "common/mod.rs"]
mod common;

fn main() -> Result<(), quadraui::RunError> {
    quadraui::tui::run(common::LearnerAidsDemo::new())
}
