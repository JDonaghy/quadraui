//! TUI runner for the Rust-native style-classes pilot's second
//! primitive.
//!
//! "Notifications"/"Auto-save" apply an app-defined `"accent-switch"`
//! style class (built with `StyleOverride`'s builder setters) with its
//! own `hover` branch; "Telemetry" stays unclassed for contrast.
//! Tab/click to focus a switch, Enter/Space/click to toggle it, hover
//! "Notifications" or "Auto-save" to see the class's own hover branch
//! tint the bracket colour. q/Esc quits. See
//! `examples/common/switch_style_demo.rs` for the full story.

#[path = "common/mod.rs"]
mod common;

fn main() -> Result<(), quadraui::RunError> {
    quadraui::tui::run(common::switch_style_demo::SwitchStyleDemo::new())
}
