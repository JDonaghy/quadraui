//! Black-box coverage of the keymap switch routes: the `:set keymap=` ex
//! form and the `keymap.toggle` / `keymap.set` command ids both reach
//! `Editor::set_keymap` through the same `KeymapCommand`, the way a host
//! wires them.

use quadraui_editor::keymap::{
    KeymapCommand, VimHostContext, VsCodeHostContext, KEYMAP_SET_COMMAND, KEYMAP_TOGGLE_COMMAND,
    VIM_KEYMAP_NAME,
};
use quadraui_editor::{
    execute_line, Editor, EditorHost, ExState, Keymap, UndoKind, ViewId, VimKeymap, VsCodeKeymap,
};
use quadraui_text::Effect;

struct NullHost;
impl EditorHost for NullHost {}

/// The app's default (non-vim) keymap name in these tests.
const DEFAULT: &str = "vscode";

fn build(name: &str) -> Option<Box<dyn Keymap>> {
    match name {
        VIM_KEYMAP_NAME => Some(Box::new(VimKeymap::new(VimHostContext::default()))),
        DEFAULT => Some(Box::new(VsCodeKeymap::new(VsCodeHostContext::default()))),
        _ => None,
    }
}

/// What a host does with one keymap command: switch, or report the
/// current keymap for a query / unknown name.
fn apply(editor: &mut Editor, view: ViewId, cmd: &KeymapCommand) -> Option<String> {
    let current = editor.view(view).unwrap().keymap_name().to_string();
    let Some(target) = cmd.target(&current, DEFAULT) else {
        return Some(format!("keymap={current}"));
    };
    let Some(keymap) = build(target) else {
        return Some(format!("E474: Invalid argument: keymap={target}"));
    };
    editor.set_keymap(&mut NullHost, view, keymap);
    None
}

/// Runs one `:` line and applies every keymap command it surfaces,
/// returning any message the host would show.
fn ex(editor: &mut Editor, view: ViewId, line: &str) -> Vec<String> {
    let doc = editor.view(view).unwrap().document();
    let mut state = ExState::new();
    let effects = execute_line(line, editor.document_mut(doc).unwrap(), &mut state);
    let mut messages = Vec::new();
    for effect in effects {
        match effect {
            Effect::HostCommand(name, args) => {
                let cmd = KeymapCommand::from_command(&name, &args)
                    .unwrap_or_else(|| panic!("not a keymap command: {name} {args:?}"));
                messages.extend(apply(editor, view, &cmd));
            }
            Effect::Message(m) => messages.push(m),
            other => panic!("unexpected effect {other:?}"),
        }
    }
    messages
}

fn setup() -> (Editor, ViewId) {
    let mut editor = Editor::new();
    let doc = editor.open_document("hello", UndoKind::Linear);
    let view = editor.new_view(doc, build(DEFAULT).unwrap());
    (editor, view)
}

fn keymap(editor: &Editor, view: ViewId) -> &'static str {
    editor.view(view).unwrap().keymap_name()
}

#[test]
fn set_keymap_ex_form_switches_the_views_keymap() {
    let (mut editor, view) = setup();
    assert!(ex(&mut editor, view, ":set keymap=vim").is_empty());
    assert_eq!(keymap(&editor, view), "vim");
    assert!(ex(&mut editor, view, ":set keymap=vscode").is_empty());
    assert_eq!(keymap(&editor, view), "vscode");
}

#[test]
fn set_keymap_toggle_form_flips_both_ways() {
    let (mut editor, view) = setup();
    ex(&mut editor, view, ":set keymap!");
    assert_eq!(keymap(&editor, view), "vim");
    ex(&mut editor, view, ":se invkeymap");
    assert_eq!(keymap(&editor, view), "vscode");
}

#[test]
fn set_keymap_query_reports_without_switching() {
    let (mut editor, view) = setup();
    assert_eq!(ex(&mut editor, view, ":set keymap?"), vec!["keymap=vscode"]);
    assert_eq!(keymap(&editor, view), "vscode");
}

#[test]
fn an_unknown_keymap_name_leaves_the_view_alone() {
    let (mut editor, view) = setup();
    let messages = ex(&mut editor, view, ":set keymap=emacs");
    assert_eq!(messages, vec!["E474: Invalid argument: keymap=emacs"]);
    assert_eq!(keymap(&editor, view), "vscode");
}

#[test]
fn palette_command_ids_reach_the_same_switch() {
    let (mut editor, view) = setup();
    let toggle = KeymapCommand::from_command(KEYMAP_TOGGLE_COMMAND, &[]).unwrap();
    apply(&mut editor, view, &toggle);
    assert_eq!(keymap(&editor, view), "vim");

    let set = KeymapCommand::from_command(KEYMAP_SET_COMMAND, &["vscode".to_string()]).unwrap();
    apply(&mut editor, view, &set);
    assert_eq!(keymap(&editor, view), "vscode");
}
