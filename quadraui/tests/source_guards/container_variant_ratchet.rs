//! Phase 0 of the container decision (issue #4105): pins the variant counts
//! of the host widgets most likely to grow a one-off child-kind variant
//! instead of hosting a general widget — [`ToolbarButton`], [`FieldKind`],
//! [`SectionBody`], [`SidebarBody`] — plus the re-wrapped child-event family
//! a host adds alongside a new child kind ([`ToolbarEvent`]'s `Combo*`
//! variants, which exist only because [`crate::ComboBox`]'s own events are
//! re-wrapped rather than reused).
//!
//! A PR that raises any count here needs either a narrower change (compose
//! the existing child widget instead of adding a variant — see CLAUDE.md's
//! "North star: extend, don't fork") or an operator-approved exemption line
//! in the issue body; see `docs/decisions/DECISIONS.md` D-040.
//!
//! Every test parses real source with [`syn`] rather than grepping line
//! counts (mirrors `backend_method_ratchet.rs`'s approach).

use std::collections::HashSet;
use std::path::PathBuf;

use syn::{Item, ItemEnum};

use crate::syn_source::parse_rust_file;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// Find a top-level `enum <name> { ... }` item in a parsed file.
fn find_enum<'a>(file: &'a syn::File, name: &str) -> &'a ItemEnum {
    file.items
        .iter()
        .find_map(|item| match item {
            Item::Enum(e) if e.ident == name => Some(e),
            _ => None,
        })
        .unwrap_or_else(|| panic!("enum `{name}` not found"))
}

/// Every variant name declared in an enum, in source order.
fn variant_names(e: &ItemEnum) -> Vec<String> {
    e.variants.iter().map(|v| v.ident.to_string()).collect()
}

/// Asserts `actual` (an enum's real variant names) exactly matches
/// `expected` (the pinned baseline) — order-independent, but reports any
/// name added as well as any name removed/renamed, so a rename shows up as
/// both rather than silently matching on count alone.
fn assert_variant_set(enum_name: &str, actual: &[String], expected: &[&str]) {
    let found: HashSet<&str> = actual.iter().map(String::as_str).collect();
    let wanted: HashSet<&str> = expected.iter().copied().collect();
    let mut extra: Vec<&str> = found.difference(&wanted).copied().collect();
    let mut missing: Vec<&str> = wanted.difference(&found).copied().collect();
    extra.sort_unstable();
    missing.sort_unstable();

    assert_eq!(
        actual.len(),
        expected.len(),
        "`{enum_name}` has {} variant(s), not the pinned {} (quadraui#4105): a new one-off \
         child-kind variant is a container-decision smell — compose the existing child widget \
         through its own `Primitive`/`Interactive` instead of adding a variant here, or get an \
         operator-approved exemption line in the issue body and update this baseline \
         deliberately. Not in the pinned list: {extra:?}; pinned but missing: {missing:?}.",
        actual.len(),
        expected.len(),
    );
    assert!(
        extra.is_empty() && missing.is_empty(),
        "`{enum_name}`'s variant set differs from the pinned baseline: added {extra:?}, \
         removed/renamed {missing:?} (quadraui#4105)."
    );
}

/// Every variant name sharing a leading-word prefix with `prefix` — the
/// shape a host uses to re-wrap one child widget's own events instead of
/// reusing them (`ToolbarEvent::Combo*` re-wrapping
/// [`crate::ComboBox`]'s events). Used to pin a *family* inside a larger
/// enum, not just the enum's total count, so a new re-wrapped child added
/// under a fresh prefix is still free to land without widening an existing
/// family's pin — and growing an existing family (a new `Combo*` arm) still
/// trips this ratchet even though the full-enum ratchet right next to it
/// would also catch it.
fn variants_with_prefix<'a>(names: &'a [String], prefix: &str) -> Vec<&'a str> {
    names
        .iter()
        .filter(|n| n.starts_with(prefix))
        .map(String::as_str)
        .collect()
}

/// `ToolbarButton`'s exact child-kind set (`src/primitives/toolbar.rs`).
/// `Combo` is the most recent addition; a new one-off visual (rather than
/// an existing primitive hosted through `Surface::Widget`) needs the
/// exemption line above.
const TOOLBAR_BUTTON_VARIANTS: &[&str] = &[
    "Action",
    "Separator",
    "Label",
    "Spacer",
    "Group",
    "Stack",
    "Field",
    "MenuButton",
    "SplitButton",
    "Combo",
];

/// `FieldKind`'s exact input-kind set (`src/primitives/form.rs`).
const FIELD_KIND_VARIANTS: &[&str] = &[
    "Label",
    "Toggle",
    "TextInput",
    "Button",
    "ReadOnly",
    "Slider",
    "ColorPicker",
    "Dropdown",
    "TextArea",
    "PasswordInput",
    "SegmentedControl",
    "ToggleGroup",
    "ButtonRow",
    "Toolbar",
    "DatePicker",
    "ComboBox",
    "NumberInput",
    "RadioGroup",
];

/// `SectionBody`'s exact body-kind set (`src/primitives/multi_section_view.rs`).
const SECTION_BODY_VARIANTS: &[&str] = &[
    "Tree",
    "List",
    "Table",
    "Form",
    "Terminal",
    "MessageList",
    "Text",
    "Chart",
    "Empty",
    "Custom",
];

/// `SidebarBody`'s exact body-kind set (`src/compose/sidebar.rs`).
const SIDEBAR_BODY_VARIANTS: &[&str] = &["Tree", "Form"];

/// `ToolbarEvent`'s exact variant set (`src/primitives/toolbar.rs`) — the
/// full enum, not just the `Combo*` family below.
const TOOLBAR_EVENT_VARIANTS: &[&str] = &[
    "ButtonClicked",
    "GroupSelected",
    "FieldChanged",
    "FieldCommitted",
    "FieldCleared",
    "MenuRequested",
    "OverflowRequested",
    "ComboOpened",
    "ComboChanged",
    "ComboHighlighted",
    "ComboCommitted",
    "ComboCancelled",
];

/// The `Combo*` family inside [`TOOLBAR_EVENT_VARIANTS`] — re-wrapping
/// [`crate::ComboBox`]'s own events rather than reusing them. Pinned
/// separately so a PR that adds a sixth `Combo*` arm trips this ratchet by
/// name, not just by the enum's overall count.
const TOOLBAR_EVENT_COMBO_FAMILY: &[&str] = &[
    "ComboOpened",
    "ComboChanged",
    "ComboHighlighted",
    "ComboCommitted",
    "ComboCancelled",
];

#[test]
fn toolbar_button_variant_set_is_pinned() {
    let file = parse_rust_file(&repo_root().join("src/primitives/toolbar.rs"));
    let names = variant_names(find_enum(&file, "ToolbarButton"));
    assert_variant_set("ToolbarButton", &names, TOOLBAR_BUTTON_VARIANTS);
}

#[test]
fn field_kind_variant_set_is_pinned() {
    let file = parse_rust_file(&repo_root().join("src/primitives/form.rs"));
    let names = variant_names(find_enum(&file, "FieldKind"));
    assert_variant_set("FieldKind", &names, FIELD_KIND_VARIANTS);
}

#[test]
fn section_body_variant_set_is_pinned() {
    let file = parse_rust_file(&repo_root().join("src/primitives/multi_section_view.rs"));
    let names = variant_names(find_enum(&file, "SectionBody"));
    assert_variant_set("SectionBody", &names, SECTION_BODY_VARIANTS);
}

#[test]
fn sidebar_body_variant_set_is_pinned() {
    let file = parse_rust_file(&repo_root().join("src/compose/sidebar.rs"));
    let names = variant_names(find_enum(&file, "SidebarBody"));
    assert_variant_set("SidebarBody", &names, SIDEBAR_BODY_VARIANTS);
}

#[test]
fn toolbar_event_variant_set_is_pinned() {
    let file = parse_rust_file(&repo_root().join("src/primitives/toolbar.rs"));
    let names = variant_names(find_enum(&file, "ToolbarEvent"));
    assert_variant_set("ToolbarEvent", &names, TOOLBAR_EVENT_VARIANTS);
}

#[test]
fn toolbar_event_combo_family_is_pinned() {
    let file = parse_rust_file(&repo_root().join("src/primitives/toolbar.rs"));
    let names = variant_names(find_enum(&file, "ToolbarEvent"));
    let combo: Vec<String> = variants_with_prefix(&names, "Combo")
        .into_iter()
        .map(str::to_string)
        .collect();
    assert_variant_set("ToolbarEvent::Combo*", &combo, TOOLBAR_EVENT_COMBO_FAMILY);
}

mod tests {
    use super::*;

    #[test]
    fn variant_names_reads_every_variant_in_order() {
        let e: ItemEnum = syn::parse_str("enum Foo { A, B(u8), C { x: u8 } }").unwrap();
        assert_eq!(
            variant_names(&e),
            vec!["A".to_string(), "B".to_string(), "C".to_string()]
        );
    }

    #[test]
    fn variants_with_prefix_finds_the_family() {
        let names: Vec<String> = ["ComboOpened", "ComboChanged", "ButtonClicked"]
            .into_iter()
            .map(str::to_string)
            .collect();
        assert_eq!(
            variants_with_prefix(&names, "Combo"),
            vec!["ComboOpened", "ComboChanged"]
        );
    }

    #[test]
    #[should_panic(expected = "not the pinned")]
    fn assert_variant_set_fails_on_a_synthetic_added_variant() {
        // The acceptance shape for quadraui#4105: a variant added beyond
        // the pinned baseline must fail, not pass vacuously.
        let actual = vec![
            "Action".to_string(),
            "Separator".to_string(),
            "BespokeOneOff".to_string(),
        ];
        assert_variant_set("ToolbarButton", &actual, &["Action", "Separator"]);
    }

    #[test]
    fn assert_variant_set_passes_when_sets_match_regardless_of_order() {
        let actual = vec!["B".to_string(), "A".to_string()];
        assert_variant_set("Foo", &actual, &["A", "B"]);
    }
}
