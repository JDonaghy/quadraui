"""`Text`/`TextDisplay` `padding` + `valign`, and `ComboBox` `padding_x`,
asserted on the painted TUI screen: a label starts inset from its slot's
edge and sits vertically centred in a taller slot, and a combo box's value
stays clear of its field edge."""

import pytest

from quadraui.app import App, Column, ComboBox, Text, TextDisplay
from quadraui.testing import harness


def _locate(ui, needle):
    for row, line in enumerate(ui.screen_lines()):
        col = line.find(needle)
        if col != -1:
            return row, col
    raise AssertionError(f"{needle!r} not on screen:\n{ui.screen()}")


def test_unpadded_text_sits_flush_at_the_top_left_of_its_slot():
    ui = harness(App(30, 8, view=lambda: Column(Text("HDR", size=80), Text("below"))))
    assert _locate(ui, "HDR") == (0, 0)


def test_padding_x_insets_the_label_from_the_slot_edge():
    # 16 portable px is two 8px-wide cells.
    ui = harness(App(30, 8, view=lambda: Column(Text("HDR", padding={"x": 16}), Text("below"))))
    row, col = _locate(ui, "HDR")
    assert (row, col) == (0, 2)
    assert ui.screen_lines()[0][:2] == "  "
    # A content-sized padded label still takes just its own row.
    assert _locate(ui, "below") == (1, 0)


def test_padding_y_grows_a_content_sized_label_by_its_padding():
    ui = harness(App(30, 8, view=lambda: Column(Text("HDR", padding={"x": 8, "y": 16}), Text("below"))))
    assert _locate(ui, "HDR") == (1, 1)
    assert _locate(ui, "below") == (3, 0)


def test_valign_center_centres_the_label_in_a_taller_slot():
    ui = harness(
        App(30, 10, view=lambda: Column(Text("HDR", padding={"x": 16}, valign="Center", size=80), Text("below")))
    )
    slot_rows, _ = _locate(ui, "below")
    row, col = _locate(ui, "HDR")
    assert slot_rows == 5
    assert row == (slot_rows - 1) // 2
    assert col == 2


def test_valign_bottom_puts_the_label_on_the_slots_last_row():
    ui = harness(App(30, 10, view=lambda: Column(Text("HDR", valign="Bottom", size=80), Text("below"))))
    slot_rows, _ = _locate(ui, "below")
    assert _locate(ui, "HDR") == (slot_rows - 1, 0)


def test_text_display_accepts_padding_and_valign():
    lines = [{"spans": [{"text": "one"}]}, {"spans": [{"text": "two"}]}]
    ui = harness(
        App(
            30,
            10,
            view=lambda: Column(
                TextDisplay(lines, padding={"x": 8}, valign="Center", size=96), Text("below")
            ),
        )
    )
    slot_rows, _ = _locate(ui, "below")
    one_row, one_col = _locate(ui, "one")
    assert one_col == 1
    assert one_row == (slot_rows - 2) // 2
    assert _locate(ui, "two") == (one_row + 1, 1)


def test_an_unknown_valign_is_rejected():
    with pytest.raises(ValueError, match="valign"):
        Text("x", valign="Middle")


def test_combo_box_padding_x_insets_its_value_inside_the_border():
    def view(pad):
        return lambda: Column(
            ComboBox(["Local Postgres"], "Local Postgres", padding_x=pad, size="content"), Text("x")
        )

    flush = harness(App(40, 6, view=view(None)))
    padded = harness(App(40, 6, view=view(2)))
    _, flush_col = _locate(flush, "Local Postgres")
    _, padded_col = _locate(padded, "Local Postgres")
    assert padded_col == flush_col + 2
