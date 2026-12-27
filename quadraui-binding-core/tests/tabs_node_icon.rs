//! A layout-tree `"tabs"` node's per-tab `"icon"` dict decodes onto
//! `LayoutTabs::tab_bar.icons`, a list parallel to `tab_bar.tabs`: slot `i`
//! decorates tab `i`, and a tab with no `"icon"` key leaves its slot `None`.

use quadraui::{Color, TabIcon};
use quadraui_binding_core::{decode_layout_node, DecodeError, LayoutNode};
use serde_json::{json, Value};

/// Decodes a `"tabs"` node whose tabs carry the given `"icon"` values
/// (`Value::Null` means "no `"icon"` key on that tab").
fn decode_icons(icons: &[Value]) -> Result<Vec<Option<TabIcon>>, DecodeError> {
    let tabs: Vec<Value> = icons
        .iter()
        .enumerate()
        .map(|(i, icon)| {
            let leaf = format!("leaf-{i}");
            let mut tab = json!({
                "id": format!("tab-{i}"),
                "title": format!("Tab {i}"),
                "content": {"id": leaf, "text_display": {"id": leaf, "lines": []}},
            });
            if !icon.is_null() {
                tab["icon"] = icon.clone();
            }
            tab
        })
        .collect();
    let node = decode_layout_node("test", json!({"tabs": {"id": "t1", "tabs": tabs}}))?;
    let LayoutNode::Tabs(tabs) = node else {
        panic!("expected a tabs node");
    };
    Ok(tabs.tab_bar.icons)
}

#[test]
fn tab_icons_decode_parallel_to_tabs() {
    let black = json!({"r": 0, "g": 0, "b": 0, "a": 255});
    let icons = decode_icons(&[
        json!({"glyph": "R", "fallback": "R", "color": {"r": 222, "g": 165, "b": 132, "a": 255}}),
        Value::Null,
        // An icon with no "color" of its own paints white.
        json!({"glyph": "W", "fallback": "W"}),
        // The bundled-codicon shape resolves the same way `TabIcon::codicon` does.
        json!({"codicon": "file-code", "fallback": "F", "color": black}),
    ])
    .expect("valid tabs");
    assert_eq!(
        icons,
        vec![
            Some(TabIcon {
                glyph: "R".into(),
                color: Color::rgba(222, 165, 132, 255),
            }),
            None,
            Some(TabIcon {
                glyph: "W".into(),
                color: Color::rgb(255, 255, 255),
            }),
            Some(TabIcon::codicon("file-code", Color::rgba(0, 0, 0, 255)).expect("known codicon")),
        ]
    );
}

#[test]
fn tabs_with_no_icons_decode_to_a_list_of_nones() {
    assert_eq!(
        decode_icons(&[Value::Null]).expect("valid tabs"),
        vec![None]
    );
}

#[test]
fn a_tab_icon_rejects_an_unknown_codicon_name() {
    let icon = json!({"codicon": "not-a-real-codicon", "fallback": "F"});
    assert!(decode_icons(&[icon]).is_err());
}
