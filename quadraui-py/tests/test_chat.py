"""`Chat` is a controlled widget: it paints exactly the fields it is sent, so
`ChatModel` keeps them and stores each write-back event (through the
library's own `Chat::apply`). These tests drive the real event -> handle ->
render path."""

import pytest

from quadraui import QuiApp, markdown_to_styled
from quadraui.app import App, Chat, ChatModel, Column, Text
from quadraui.testing import harness


def _build(model, **options):
    app = App(70, 20, view=lambda: Column(Text("above", size="content"), Chat(model, id="ai", **options)))
    return harness(app)


def _seeded():
    model = ChatModel(status={"spans": [{"text": "AI Assistant", "fg": None, "bg": None}]}, submit_on_enter=True)
    model.push_turn("Assistant", "Hello, ask me anything")
    model.push_turn("User", "What indexes does users have?")
    return model


def test_the_transcript_status_strip_and_a_send_button_paint():
    ui = _build(_seeded())
    ui.assert_text("AI Assistant", "Hello, ask me anything", "What indexes does users have?", "Send")


def test_typing_into_the_chat_is_stored_on_the_model_and_survives_the_next_frame():
    model = _seeded()
    ui = _build(model)
    ui.focus("ai")
    ui.type("show slow queries")
    assert model.input_text == "show slow queries"
    ui.assert_text("show slow queries")


def test_enter_submits_the_whole_input_and_the_app_answers_and_clears_the_composer():
    model = _seeded()
    seen = []

    def on_submit(text):
        seen.append(text)
        model.push_turn("User", text)
        model.clear_input()

    ui = _build(model, on_submit=on_submit)
    ui.focus("ai")
    ui.type("explain this plan")
    ui.press("Enter")
    assert seen == ["explain this plan"]
    assert model.input_text == ""
    ui.assert_text("explain this plan")


def test_stop_reaches_on_stop_only_while_busy():
    model = _seeded()
    stops = []
    ui = _build(model, on_stop=lambda: stops.append(1))
    ui.assert_not_text("Stop")
    model.fields["busy"] = True
    ui.refresh()
    ui.assert_text("Stop")
    ui.click_text("Stop")
    assert stops == [1]


def test_esc_reaches_on_cancel():
    cancelled = []
    ui = _build(_seeded(), on_cancel=lambda: cancelled.append(1))
    ui.focus("ai")
    ui.press("Escape")
    assert cancelled == [1]


def test_folding_a_turn_from_the_keyboard_is_stored_and_reported_to_on_change():
    model = _seeded()
    events = []
    ui = _build(model, on_change=events.append)
    ui.focus("ai")  # the chat's first focus stop is turn 0
    ui.press("Enter")  # fold it
    assert list(model.fields["collapsed_turns"]) == [0]
    assert any("TurnCollapsed" in e for e in events), events
    assert model.fields["focused_turn"] == 0


def test_a_click_on_a_transcript_turn_reaches_on_turn_click():
    clicks = []
    ui = _build(_seeded(), on_turn_click=lambda turn, row: clicks.append((turn, row)))
    ui.click_text("What indexes does users have?")
    assert clicks and clicks[0][0] == 1, clicks


def test_two_chats_keep_separate_state():
    a, b = _seeded(), ChatModel()
    app = App(70, 24, view=lambda: Column(Chat(a, id="chat:a"), Chat(b, id="chat:b")))
    ui = harness(app)
    ui.focus("chat:b")
    ui.type("only in b")
    assert b.input_text == "only in b"
    assert a.input_text == ""


def test_apply_stores_each_write_back_event_and_ignores_semantic_ones():
    model = ChatModel()
    model.push_turn("User", "one")
    model.push_turn("User", "two")
    model.apply({"InputChanged": {"lines": ["a", "b"], "cursor": (1, 1), "anchor": None}})
    assert model.input_text == "a\nb"
    assert tuple(model.fields["input_cursor"]) == (1, 1)
    model.apply({"TranscriptScrolled": {"scroll_top": 4, "stuck_to_bottom": False}})
    assert model.fields["transcript_scroll_top"] == 4
    assert model.fields["stuck_to_bottom"] is False
    model.apply({"FocusedTurnChanged": {"turn": 1}})
    assert model.fields["focused_turn"] == 1
    model.apply({"TurnCollapsed": {"turn_idx": 0, "collapsed": True}})
    assert list(model.fields["collapsed_turns"]) == [0]
    before = repr(model.fields)
    model.apply("StopRequested")
    model.apply({"Submit": {"text": "x"}})
    assert repr(model.fields) == before
    assert len(model.fields["transcript"]) == 2


def test_apply_rejects_an_event_that_is_not_a_chat_event():
    with pytest.raises(Exception, match="chat event"):
        ChatModel().apply({"Nope": {}})


def test_clear_input_empties_the_composer():
    model = ChatModel()
    model.apply({"InputChanged": {"lines": ["draft"], "cursor": (0, 5), "anchor": None}})
    model.clear_input()
    assert model.input_text == ""
    assert tuple(model.fields["input_cursor"]) == (0, 0)


def test_markdown_to_styled_covers_headings_emphasis_code_lists_and_fences():
    # `markdown_to_styled` reuses the library's own `render_markdown_to_styled`
    # adapter (the same one `Chat::push_turn_markdown` uses on the Rust side),
    # not a second parser -- so every construct its module doc table lists
    # keeps its formatting as a `StyledText` span.
    styled = markdown_to_styled(
        "# Title\n**bold** and *italic* and `code`\n- item\n```\nfn f() {}\n```"
    )
    spans = styled["spans"]

    assert any(s["bold"] and s["text"] == "Title" for s in spans), spans
    assert any(s["bold"] and s["text"] == "bold" for s in spans), spans
    assert any(s["italic"] and s["text"] == "italic" for s in spans), spans
    assert any(s["text"] == "code" and s["fg"] is not None for s in spans), spans
    assert any("\u2022" in s["text"] for s in spans), spans
    assert any("fn f() {}" in s["text"] for s in spans), spans
    # Lines are joined with a literal "\n" separator span, the same
    # assembly `Chat::push_turn_markdown` performs.
    assert any(s["text"] == "\n" for s in spans), spans
    # No raw markdown syntax leaks through unconsumed.
    joined = "".join(s["text"] for s in spans)
    assert "# Title" not in joined
    assert "**bold**" not in joined
    assert "```" not in joined


def test_markdown_to_styled_result_feeds_push_turn_and_renders():
    model = ChatModel()
    model.push_turn("Assistant", markdown_to_styled("# Title\n- one\n- two"))
    app = App(70, 20, view=lambda: Chat(model, id="ai"))
    ui = harness(app)
    ui.assert_text("Title", "one", "two")


def test_markdown_to_styled_honours_an_explicit_theme():
    # `theme` takes a whole `Theme` object -- the same shape `QuiApp.theme()`
    # returns -- not a partial override.
    custom_theme = dict(QuiApp(10, 5).theme())
    custom_theme["accent_fg"] = {"r": 1, "g": 2, "b": 3, "a": 255}

    default_code = markdown_to_styled("`code`")["spans"][0]
    custom_code = markdown_to_styled("`code`", theme=custom_theme)["spans"][0]
    assert default_code["fg"] != custom_code["fg"]
    assert custom_code["fg"] == {"r": 1, "g": 2, "b": 3, "a": 255}


def test_markdown_to_styled_rejects_a_malformed_theme():
    with pytest.raises(Exception, match="theme"):
        markdown_to_styled("text", theme={"accent_fg": "not-a-color"})
