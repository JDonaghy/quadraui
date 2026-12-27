//! Black-box coverage of `:map`/`:unmap`/`:Keymaps` and the
//! `MappingTable` they drive against `ExState::mappings` — the mapping
//! table lives in `quadraui-editor` itself rather than in any one app's
//! settings store, so every host that embeds `quadraui_editor::ex` gets
//! the same `:map`-family commands and storage format.
//!
//! This crate doesn't intercept key input on a host's behalf (see
//! `keymap::mapping`'s module doc): a host presses a key through its own
//! active `Keymap`, and only consults `ExState::mappings` itself, exactly
//! the way these tests do.

use quadraui_editor::keymap::mapping::{
    MapMode, MappingTable, Resolution, Rhs, KEYMAPS_EDIT_COMMAND,
};
use quadraui_editor::keymap::VimHostContext;
use quadraui_editor::{execute_line, Document, ExState, Keymap, Registers, UndoKind, VimKeymap};
use quadraui_text::{Effect, Key, Modifiers, Selections};

fn press(state: &ExState, mode: MapMode, key: char) -> Resolution {
    state
        .mappings
        .resolve(mode, &[(Key::Char(key), Modifiers::default())])
}

#[test]
fn a_mapped_key_runs_its_command_until_unmap_clears_it() {
    let mut doc = Document::from_text("a\nb\nc", UndoKind::Linear);
    let mut state = ExState::new();

    assert_eq!(
        execute_line(":map n K :d", &mut doc, &mut state),
        Vec::new()
    );

    match press(&state, MapMode::Normal, 'K') {
        Resolution::Matched(Rhs::Ex(line)) => {
            execute_line(&line, &mut doc, &mut state);
        }
        other => panic!("expected K to resolve to an ex command, got {other:?}"),
    }
    assert_eq!(doc.text(), "b\nc", "mapped K ran :d once");

    assert_eq!(execute_line(":unmap n K", &mut doc, &mut state), Vec::new());
    assert_eq!(press(&state, MapMode::Normal, 'K'), Resolution::None);
    // Pressing the now-unmapped key again does nothing: the document is
    // unchanged, and there is nothing left to run.
    assert_eq!(doc.text(), "b\nc");
}

#[test]
fn unmapping_an_undefined_key_is_an_error_message() {
    let mut doc = Document::from_text("x", UndoKind::Linear);
    let mut state = ExState::new();
    assert_eq!(
        execute_line(":unmap n K", &mut doc, &mut state),
        vec![Effect::Message("E31: No such mapping".to_string())]
    );
}

#[test]
fn map_with_no_args_lists_every_mapping_as_its_storage_line() {
    let mut doc = Document::from_text("x", UndoKind::Linear);
    let mut state = ExState::new();
    execute_line(":map n K :d", &mut doc, &mut state);
    execute_line(":map i jk <Esc>", &mut doc, &mut state);
    assert_eq!(
        execute_line(":map", &mut doc, &mut state),
        vec![
            Effect::Message("n K :d".to_string()),
            Effect::Message("i jk <Esc>".to_string()),
        ]
    );
}

#[test]
fn an_any_mode_mapping_fires_regardless_of_which_mode_its_queried_in() {
    // `a` applies "regardless of which keymap or mode is driving the
    // view" -- the mode a non-modal keymap's own mappings use (since it
    // has no Insert/Visual state of its own to pick `n`/`i`/`v` from),
    // and the one a keymap-switch binding itself needs so it works no
    // matter which keymap is currently active.
    let mut doc = Document::from_text("x", UndoKind::Linear);
    let mut state = ExState::new();
    execute_line(":map a <C-k> :Keymaps", &mut doc, &mut state);

    let chord = [(
        Key::Char('k'),
        Modifiers {
            ctrl: true,
            ..Modifiers::default()
        },
    )];
    for mode in [MapMode::Normal, MapMode::Insert, MapMode::Command] {
        assert_eq!(
            state.mappings.resolve(mode, &chord),
            Resolution::Matched(Rhs::Ex("Keymaps".to_string()))
        );
    }
}

#[test]
fn keymaps_ex_command_surfaces_the_hosts_edit_command_id() {
    let mut doc = Document::from_text("x", UndoKind::Linear);
    let mut state = ExState::new();
    assert_eq!(
        execute_line(":Keymaps", &mut doc, &mut state),
        vec![Effect::HostCommand(
            KEYMAPS_EDIT_COMMAND.to_string(),
            Vec::new()
        )]
    );
}

#[test]
fn keymaps_buffer_round_trips_a_hosts_edit_and_save() {
    // What a host does on `:Keymaps`: seed a scratch buffer from
    // `to_text`, let the user edit it, and on `:w` hand the buffer's
    // text back to `load_from_text` -- this crate builds neither the
    // buffer nor the save route itself.
    let mut state = ExState::new();
    state.mappings.add(MapMode::Normal, "K", ":d").unwrap();
    let mut buffer_text = state.mappings.to_text();
    buffer_text.push_str("n L :m0\n");

    let mut reloaded = MappingTable::new();
    reloaded.load_from_text(&buffer_text).unwrap();
    assert_eq!(
        reloaded.lines(),
        vec!["n K :d".to_string(), "n L :m0".to_string()]
    );
}

#[test]
fn a_keys_rhs_replays_through_a_live_vim_keymap_without_recursing() {
    let mut doc = Document::from_text("hello", UndoKind::Linear);
    let mut state = ExState::new();
    execute_line(":map i jk <Esc>", &mut doc, &mut state);

    let mut vim = VimKeymap::new(VimHostContext::default());
    let mut selections = Selections::default();
    let mut registers = Registers::new();
    // Entering Insert mode for real, through the live keymap -- a host
    // only consults `state.mappings` once it already knows which mode
    // the keymap it's driving is in.
    vim.handle_key(
        Key::Char('i'),
        Modifiers::default(),
        &mut doc,
        &mut selections,
        &mut registers,
    );
    assert_eq!(vim.mode(), quadraui_vim::Mode::Insert);

    assert_eq!(
        press(&state, MapMode::Insert, 'j'),
        Resolution::Pending,
        "a lone j is a strict prefix of the \"jk\" mapping"
    );

    let chord = [
        (Key::Char('j'), Modifiers::default()),
        (Key::Char('k'), Modifiers::default()),
    ];
    let Resolution::Matched(rhs) = state.mappings.resolve(MapMode::Insert, &chord) else {
        panic!("expected jk to resolve to a mapping");
    };
    quadraui_editor::keymap::mapping::replay_keys(
        &rhs,
        &mut vim,
        &mut doc,
        &mut selections,
        &mut registers,
    );
    assert_eq!(
        vim.mode(),
        quadraui_vim::Mode::Normal,
        "<Esc> returns to Normal -- replayed literally, not re-looked-up"
    );
}
