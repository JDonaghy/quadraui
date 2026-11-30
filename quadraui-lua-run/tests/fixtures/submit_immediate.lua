-- Decides from app.input alone, no interaction needed -- never touches
-- /dev/tty at all, which this fixture's own test relies on to assert the
-- "stdout carries only the JSON" pipe contract without a real terminal.
app.submit({ doubled = app.input.n * 2 })
