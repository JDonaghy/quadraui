import sys

from quadraui.app import App, Button, Column, Row, Text


class Counter:
    def __init__(self):
        self.count = 0

    def view(self):
        return Column(
            Text(f"Count: {self.count}", id="count"),
            Row(
                Button("-", id="dec", on_click=self.dec),
                Button("+", id="inc", on_click=self.inc),
                size="content",
            ),
        )

    def inc(self):
        self.count += 1

    def dec(self):
        self.count -= 1


if __name__ == "__main__":
    app = App(view=Counter().view)
    if "--gui" in sys.argv:
        app.run_native(title="Counter")
    else:
        app.run_tui()  # q quits
