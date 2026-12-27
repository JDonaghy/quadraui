//! A layout-tree `"tabs"` node's optional `"chrome"` dict decodes onto
//! `LayoutTabs::tab_bar.chrome` (absent means `TabChrome::default()`),
//! and `paint_layout` keeps that frame on the painted bar while applying
//! the node's own `"focused_index"` for the focus ring.
#![cfg(feature = "tui")]

use quadraui::tui::TuiBackend;
use quadraui::{Rect, TabBar, TabChrome, TabFrame, TabSeparator, WidgetId};
use quadraui_binding_core::{decode_layout_node, paint_layout, LayoutNode, PaintedHit};
use serde_json::{json, Value};

fn tabs_value(extra: Value) -> Value {
    let mut tabs = json!({
        "id": "t1",
        "tabs": [{
            "id": "one",
            "title": "One",
            "content": {"id": "one-leaf", "text_display": {"id": "one-leaf", "lines": []}},
        }],
    });
    for (k, v) in extra.as_object().unwrap() {
        tabs[k] = v.clone();
    }
    json!({ "tabs": tabs })
}

fn decode(value: &Value) -> LayoutNode {
    decode_layout_node("test", value).expect("valid tabs node")
}

#[test]
fn tabs_node_decodes_chrome_onto_its_tab_bar() {
    let node = decode(&tabs_value(
        json!({"chrome": {"active_frame": "Brackets", "separator": "None"}}),
    ));
    let LayoutNode::Tabs(tabs) = node else {
        panic!("expected a tabs node");
    };
    assert_eq!(tabs.tab_bar.chrome.active_frame, TabFrame::Brackets);
    assert_eq!(tabs.tab_bar.chrome.separator, TabSeparator::None);
}

#[test]
fn tabs_node_chrome_defaults_to_tab_chrome_default() {
    let LayoutNode::Tabs(tabs) = decode(&tabs_value(json!({}))) else {
        panic!("expected a tabs node");
    };
    assert_eq!(tabs.tab_bar.chrome, TabChrome::default());
}

#[test]
fn painted_tab_bar_keeps_chrome_frame_and_applies_focused_index() {
    let node = decode(&tabs_value(json!({
        "chrome": {"active_frame": "Brackets"},
        "focused_index": 0,
    })));
    let mut backend = TuiBackend::new();
    let mut hits = Vec::new();
    paint_layout(
        &mut backend,
        Rect::new(0.0, 0.0, 40.0, 10.0),
        &node,
        &mut hits,
    );
    let painted = hits
        .iter()
        .find_map(|hit| match hit {
            PaintedHit::Widget { id, widget, .. } if *id == WidgetId::new("t1") => {
                widget.as_any().downcast_ref::<TabBar>()
            }
            _ => None,
        })
        .expect("the tab bar painted a PaintedHit::Widget");
    assert_eq!(painted.chrome.active_frame, TabFrame::Brackets);
    assert_eq!(painted.chrome.focused_index, Some(0));
}
