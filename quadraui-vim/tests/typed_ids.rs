//! Every mode change and host command `VimEngine` emits carries a typed
//! [`ModeId`]/[`CommandId`] (read back through [`Effect::mode_id`] /
//! [`Effect::command_id`]) that agrees with its string payload.

use quadraui_text::{CommandId, Effect, Key, ModeId, Modifiers, NamedKey, TextBuffer, VecBuffer};
use quadraui_vim::{HostContext, Mode, VimEngine, VisualKind};

fn ctrl() -> Modifiers {
    Modifiers {
        ctrl: true,
        ..Modifiers::default()
    }
}

fn esc(engine: &mut VimEngine, buf: &mut VecBuffer, ctx: &HostContext) -> Vec<Effect> {
    engine.handle_key(buf, ctx, Key::Named(NamedKey::Escape))
}

/// The typed mode of the last `ModeChanged` in `effects`, asserting its
/// string payload is that mode's own name.
fn last_mode(effects: &[Effect]) -> Option<ModeId> {
    effects.iter().rev().find_map(|e| match e {
        Effect::ModeChanged(name) => {
            let id = e.mode_id().expect("a ModeChanged name ModeId knows");
            assert_eq!(name, id.as_str());
            Some(id)
        }
        _ => None,
    })
}

#[test]
fn every_mode_change_reports_its_typed_mode() {
    let mut buf = VecBuffer::from_text("one two\nthree four\n");
    let ctx = HostContext::default();
    let mut engine = VimEngine::new();

    let cases: [(Key, Modifiers, ModeId); 5] = [
        (Key::Char('i'), Modifiers::default(), ModeId::Insert),
        (Key::Char('R'), Modifiers::default(), ModeId::Replace),
        (Key::Char('v'), Modifiers::default(), ModeId::Visual),
        (Key::Char('V'), Modifiers::default(), ModeId::VisualLine),
        (Key::Char('v'), ctrl(), ModeId::VisualBlock),
    ];
    for (key, mods, expected) in cases {
        let effects = engine.handle_key_mod(&mut buf, &ctx, key, mods);
        assert_eq!(last_mode(&effects), Some(expected), "entering {expected}");
        assert_eq!(engine.mode().id(), expected);
        let effects = esc(&mut engine, &mut buf, &ctx);
        assert_eq!(
            last_mode(&effects),
            Some(ModeId::Normal),
            "leaving {expected}"
        );
    }
}

#[test]
fn gn_reports_visual_as_a_typed_mode() {
    let mut buf = VecBuffer::from_text("foo bar foo\n");
    let ctx = HostContext::default();
    let mut engine = VimEngine::new();
    for c in "/bar".chars() {
        engine.handle_key(&mut buf, &ctx, Key::Char(c));
    }
    engine.handle_key(&mut buf, &ctx, Key::Named(NamedKey::Enter));
    engine.handle_key(&mut buf, &ctx, Key::Char('0'));
    engine.handle_key(&mut buf, &ctx, Key::Char('g'));
    let effects = engine.handle_key(&mut buf, &ctx, Key::Char('n'));
    assert_eq!(effects, vec![Effect::mode_changed(ModeId::Visual)]);
    assert_eq!(last_mode(&effects), Some(ModeId::Visual));
}

#[test]
fn mode_ids_match_every_vim_mode_name() {
    for mode in [
        Mode::Normal,
        Mode::Insert,
        Mode::Replace,
        Mode::Visual(VisualKind::Char),
        Mode::Visual(VisualKind::Line),
        Mode::Visual(VisualKind::Block),
    ] {
        assert_eq!(mode.id().as_str(), mode.to_string());
        assert_eq!(ModeId::from(mode), mode.id());
    }
}

/// The one `HostCommand` in `effects`, as its typed id and arguments.
fn command(effects: &[Effect]) -> (CommandId, Vec<String>) {
    let [effect] = effects else {
        panic!("expected one effect, got {effects:?}");
    };
    let id = effect.command_id().expect("a HostCommand");
    let args = effect.command_args().expect("a HostCommand").to_vec();
    assert_eq!(effect, &Effect::host_command(id.clone(), args.clone()));
    (id, args)
}

#[test]
fn every_host_command_reports_its_typed_id() {
    let mut buf = VecBuffer::from_text("abc\ndef\n");
    let ctx = HostContext::default();
    let mut engine = VimEngine::new();

    engine.handle_key(&mut buf, &ctx, Key::Char('g'));
    let effects = engine.handle_key(&mut buf, &ctx, Key::Char('d'));
    assert_eq!(command(&effects), (CommandId::GO_TO_DEFINITION, vec![]));

    engine.handle_key(&mut buf, &ctx, Key::Char('g'));
    let effects = engine.handle_key(&mut buf, &ctx, Key::Char('r'));
    assert_eq!(command(&effects), (CommandId::GO_TO_REFERENCES, vec![]));

    engine.handle_key_mod(&mut buf, &ctx, Key::Char('w'), ctrl());
    let effects = engine.handle_key(&mut buf, &ctx, Key::Char('s'));
    assert_eq!(
        command(&effects),
        (CommandId::WINDOW, vec!["s".to_string()])
    );

    engine.handle_key(&mut buf, &ctx, Key::Char('g'));
    engine.handle_key(&mut buf, &ctx, Key::Char('@'));
    let effects = engine.handle_key(&mut buf, &ctx, Key::Char('w'));
    assert_eq!(
        command(&effects),
        (CommandId::OPERATOR_FUNC, vec!["w".to_string()])
    );

    engine.handle_key(&mut buf, &ctx, Key::Char('='));
    let effects = engine.handle_key(&mut buf, &ctx, Key::Char('j'));
    assert_eq!(
        command(&effects),
        (CommandId::INDENT, vec!["0".to_string(), "1".to_string()])
    );

    engine.handle_key(&mut buf, &ctx, Key::Char('A'));
    let effects = engine.handle_key_mod(&mut buf, &ctx, Key::Char('n'), ctrl());
    assert_eq!(
        command(&effects),
        (CommandId::new("completion.next"), vec![])
    );
    esc(&mut engine, &mut buf, &ctx);

    assert_eq!(buf.text(), "abc\ndef\n");
}
