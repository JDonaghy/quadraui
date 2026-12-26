"""`Button` `height`/`valign`/`padding`, asserted on the painted TUI
screen: a button placed in a slot taller than its own natural height
keeps its pill at `height` rows and positions it per `valign`, the same
`Column`-wrapping trick `Text`'s own `padding`/`valign` already use (see
`test_text_padding_valign.py`)."""

import pytest

from quadraui.app import App, Column, Button, Text
from quadraui.testing import harness


def _locate(ui, needle):
    for row, line in enumerate(ui.screen_lines()):
        col = line.find(needle)
        if col != -1:
            return row, col
    raise AssertionError(f"{needle!r} not on screen:\n{ui.screen()}")


def test_unsized_button_centres_in_a_taller_slot_by_default():
    # A bare `Button` with no `height`/`valign`/`padding` is unaffected:
    # it still fills its slot and `cell_paint` still centres the one
    # painted text row within it, today's behaviour.
    ui = harness(App(30, 10, view=lambda: Column(Button("OK", id="btn", size=80), Text("below"))))
    slot_rows, _ = _locate(ui, "below")
    row, _ = _locate(ui, "[ OK ]")
    assert slot_rows == 5
    assert row == (slot_rows - 1) // 2


def test_height_and_valign_top_pins_the_pill_to_the_slots_first_row():
    # `height=16` (one portable-pixel row) with `valign="Top"` anchors
    # the button's own pill at the top of the 80px (five-row) slot,
    # instead of the slot-wide centring the unsized case above gets.
    ui = harness(
        App(30, 10, view=lambda: Column(Button("OK", id="btn", height=16, valign="Top", size=80), Text("below")))
    )
    slot_rows, _ = _locate(ui, "below")
    row, _ = _locate(ui, "[ OK ]")
    assert slot_rows == 5
    assert row == 0


def test_height_and_valign_bottom_pins_the_pill_to_the_slots_last_row():
    ui = harness(
        App(
            30,
            10,
            view=lambda: Column(Button("OK", id="btn", height=16, valign="Bottom", size=80), Text("below")),
        )
    )
    slot_rows, _ = _locate(ui, "below")
    row, _ = _locate(ui, "[ OK ]")
    assert row == slot_rows - 1


def test_height_and_valign_center_centres_the_fixed_height_pill():
    ui = harness(
        App(
            30,
            10,
            view=lambda: Column(Button("OK", id="btn", height=16, valign="Center", size=80), Text("below")),
        )
    )
    slot_rows, _ = _locate(ui, "below")
    row, _ = _locate(ui, "[ OK ]")
    assert row == (slot_rows - 1) // 2


def test_padding_insets_the_button_leaf_horizontally():
    # 16 portable px is two 8px-wide cells.
    ui = harness(
        App(30, 6, view=lambda: Column(Button("OK", id="btn", padding={"x": 16}, size="content"), Text("below")))
    )
    _, col = _locate(ui, "[ OK ]")
    assert col == 2


def test_an_unknown_valign_is_rejected():
    with pytest.raises(ValueError, match="valign"):
        Button("OK", id="btn", valign="Middle")
