"""Black-box coverage for `QuiApp.waker()` / `QuiAppWaker.post`/`.wake`/
`.post_after`/`.wake_after`/`.request_icon`/`.request_thumbnail`: event
injection from a background thread (or, for the `_after`/`request_*`
variants, a spawned one that delays or does real work first) into the
headless `step`/`run` loop, delivered as a `{"User": value}` event without
crashing or exiting.

`UiEvent::User`'s `Serialize` always errors -- it carries an opaque,
in-process-only payload with no wire shape -- so these tests also exercise
the binding's dedicated `UiEvent::User` dispatch path (matched ahead of the
general `pythonize` call every other event goes through) through the real
compiled extension, not just the in-crate Rust harness.

Run against a built wheel/extension, e.g.:

    maturin develop
    pytest quadraui-py/tests/test_waker.py
"""

import sys
import threading
import time

import pytest

from quadraui import QuiApp


def test_waker_post_from_a_background_thread_is_delivered_as_a_user_event():
    app = QuiApp(40, 20)
    received = []
    app.set_handler(lambda event: received.append(event))

    waker = app.waker()
    done = threading.Event()

    def background():
        waker.post({"job": "finished", "result": 42})
        done.set()

    worker = threading.Thread(target=background)
    worker.start()
    worker.join(timeout=5)
    assert done.is_set(), "the background thread must finish posting"

    still_running = app.run(1)

    assert still_running is True, "a User event must not exit the app"
    assert len(received) == 1
    event = received[0]
    assert "User" in event
    assert event["User"] == {"job": "finished", "result": 42}


def test_waker_wake_with_no_payload_is_delivered_as_user_none():
    app = QuiApp(40, 20)
    received = []
    app.set_handler(lambda event: received.append(event))

    app.waker().wake()
    app.run(1)

    assert len(received) == 1
    assert received[0] == {"User": None}


def test_waker_obtained_before_any_step_still_works():
    # `waker()` must be usable immediately after construction, before the
    # app has ever been stepped/run -- it is not lazily bound to whatever
    # backend happens to be driving at call time.
    app = QuiApp(10, 10)
    waker = app.waker()
    received = []
    app.set_handler(lambda event: received.append(event))

    waker.post("hello")
    app.step()

    assert received == [{"User": "hello"}]


def test_waker_post_with_no_handler_registered_does_not_raise():
    app = QuiApp(10, 10)
    app.waker().post("nobody is listening")

    # No handler registered at all: `PyAppLogic::handle` never reaches the
    # engine, so the event is simply dropped -- `step`/`run` must still
    # report the app as running, not raise or exit.
    still_running = app.step()
    assert still_running is True


def test_multiple_posts_are_delivered_in_order():
    app = QuiApp(10, 10)
    received = []
    app.set_handler(lambda event: received.append(event["User"]))

    waker = app.waker()
    waker.post(1)
    waker.post(2)
    waker.post(3)

    app.run(1)

    assert received == [1, 2, 3]


def test_waker_post_after_does_not_deliver_before_its_delay_elapses():
    app = QuiApp(10, 10)
    received = []
    app.set_handler(lambda event: received.append(event))

    app.waker().post_after(200, "delayed")
    # Nothing has had time to fire the spawned timer thread yet.
    app.step()
    assert received == []

    time.sleep(0.4)
    app.step()
    assert received == [{"User": "delayed"}]


def test_waker_wake_after_delivers_user_none_once_the_delay_elapses():
    app = QuiApp(10, 10)
    received = []
    app.set_handler(lambda event: received.append(event))

    app.waker().wake_after(50)
    time.sleep(0.3)
    app.step()

    assert received == [{"User": None}]


def test_waker_request_icon_returns_immediately_and_delivers_in_background(
    tmp_path,
):
    """`request_icon` must not block the calling thread on the underlying
    lookup (the whole point of it existing alongside the synchronous
    `quadraui.icon_for_path`) -- it returns essentially instantly, and the
    result shows up as a `{"path": ..., "bytes": ...}` `User` event once
    the spawned thread finishes.
    """
    app = QuiApp(10, 10)
    received = []
    app.set_handler(lambda event: received.append(event))

    target = tmp_path / "report.txt"
    target.write_text("hello, deferred icon lookups")

    start = time.monotonic()
    app.waker().request_icon(str(target), 32)
    call_elapsed = time.monotonic() - start
    assert call_elapsed < 1.0, "request_icon must return immediately"

    deadline = time.monotonic() + 10
    while not received and time.monotonic() < deadline:
        app.step()
        time.sleep(0.05)

    assert len(received) == 1
    payload = received[0]["User"]
    assert payload["path"] == str(target)
    assert payload["bytes"] is None or (
        isinstance(payload["bytes"], bytes) and len(payload["bytes"]) > 0
    )


@pytest.mark.skipif(sys.platform != "darwin", reason="macOS qlmanage-specific")
def test_waker_request_thumbnail_for_a_directory_delivers_none_promptly():
    """A directory has no Quick Look content generator on macOS; the
    deferred lookup must still deliver a `{"path": ..., "bytes": None}`
    event instead of hanging the background thread indefinitely -- see
    `quadraui::platform::file_icons`'s own doc for the `qlmanage` leg this
    guards. Not a cross-platform claim: the Linux/BSD `gio` leg a
    non-macOS CI run would exercise instead can have a real folder icon
    to return.
    """
    import tempfile

    app = QuiApp(10, 10)
    received = []
    app.set_handler(lambda event: received.append(event))

    with tempfile.TemporaryDirectory() as directory:
        app.waker().request_thumbnail(directory, 32)

        deadline = time.monotonic() + 10
        while not received and time.monotonic() < deadline:
            app.step()
            time.sleep(0.05)

        assert received == [{"User": {"path": directory, "bytes": None}}]
