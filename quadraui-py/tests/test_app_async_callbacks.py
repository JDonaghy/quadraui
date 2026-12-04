"""Headless coverage for the three narrow async gaps `quadraui.app.runtime`
closes on top of `quadraui.aio`'s existing background-work primitives:

- `App._dispatch` scheduling an `async def` on-node callback (`on_activate`,
  `on_click`, ...) instead of handing back an unawaited coroutine --
  `App._invoke_callback`'s own doc.
- `App.drain(timeout)`, the deterministic "wait for background work, then
  check the screen" a headless test needs instead of a hand-rolled retry
  loop around `step()`.
- `quadraui.aio.progress(waker, cb)`, a thread-safe, at-most-one-per-frame
  coalescing reporter for a worker that posts many values in quick
  succession, and that cancelling the task driving it actually stops.

Run against a built wheel/extension, e.g.:

    maturin develop
    pytest quadraui-py/tests/test_app_async_callbacks.py
"""

import asyncio
from typing import Any, Dict

import pytest

from quadraui import aio
from quadraui.app import App, Column, List, Text


@pytest.mark.asyncio
async def test_async_on_activate_renders_its_awaited_result_after_drain():
    """`List(..., on_activate=async def ...)` -- the issue's own headline
    shape: the callback awaits `asyncio.to_thread(work)` and only then
    mutates model state. `_invoke_callback` must schedule that coroutine
    (not call it expecting a plain return value) for `work` to ever run at
    all, and `App.drain` must step again once it finishes so the mutation
    actually renders."""
    state: Dict[str, Any] = {"result": None}

    def work() -> str:
        return "loaded"

    async def on_activate(idx: int) -> None:
        state["result"] = await asyncio.to_thread(work)

    def view():
        return Column(
            List(
                items=[{"text": {"spans": [{"text": "a", "fg": None, "bg": None}]}}],
                id="t:list",
                on_activate=on_activate,
            ),
            Text(state["result"] or "(pending)", id="t:result"),
        )

    app = App(20, 5, view=view)
    app.push_event({"List": ["t:list", {"ItemActivated": {"idx": 0}}]})
    assert app.screen_contains("(pending)")

    assert await app.drain(2)
    assert state["result"] == "loaded"
    assert app.screen_contains("loaded")


@pytest.mark.asyncio
async def test_async_on_activate_never_runs_without_being_scheduled():
    """Without going through `_invoke_callback`, calling an `async def`
    callback directly just hands back a coroutine and never runs its
    body -- this asserts the dispatch path actually drives it, not merely
    that `state["result"]` ends up set some other way."""
    ran = []

    async def on_activate(idx: int) -> None:
        ran.append(idx)

    def view():
        return List(
            items=[{"text": {"spans": [{"text": "a", "fg": None, "bg": None}]}}],
            id="t:list",
            on_activate=on_activate,
        )

    app = App(20, 5, view=view)
    app.push_event({"List": ["t:list", {"ItemActivated": {"idx": 0}}]})
    assert await app.drain(2)
    assert ran == [0]


@pytest.mark.asyncio
async def test_drain_times_out_and_reports_false_for_a_task_that_never_finishes():
    """`timeout` is a real deadline, not a best-effort hint: a callback
    awaiting something that never completes makes `drain` give up and
    report `False` rather than hang."""

    async def on_activate(idx: int) -> None:
        await asyncio.sleep(10)

    def view():
        return List(
            items=[{"text": {"spans": [{"text": "a", "fg": None, "bg": None}]}}],
            id="t:list",
            on_activate=on_activate,
        )

    app = App(20, 5, view=view)
    app.push_event({"List": ["t:list", {"ItemActivated": {"idx": 0}}]})
    assert await app.drain(0.05) is False
    # The still-running task is cleaned up so pytest-asyncio doesn't warn
    # about a task pending at loop close.
    for task in list(app._pending_tasks):
        task.cancel()


@pytest.mark.asyncio
async def test_progress_coalesces_a_flood_of_values_and_ends_on_the_final_one():
    """A worker (here, a background thread via `asyncio.to_thread`)
    reporting 1000 values in a tight loop must not deliver anywhere near
    1000 times -- `report` coalesces every value posted between two
    deliveries down to the latest -- and once it's done, the delivered
    value (and the screen `cb` renders from it) is the final one, 999."""
    delivered = []

    def cb(value):
        delivered.append(value)

    def view():
        return Text(str(delivered[-1]) if delivered else "(none)", id="t:value")

    app = App(20, 5, view=view)
    report = aio.progress(app.qui.waker(), cb)

    def worker() -> None:
        for i in range(1000):
            report(i)

    await asyncio.to_thread(worker)

    # Flushes whatever delivery the worker's last `report()` call
    # scheduled but the loop hadn't gotten to yet while the thread ran.
    for _ in range(50):
        await asyncio.sleep(0)
    app.step()

    assert 0 < len(delivered) < 1000
    assert delivered[-1] == 999
    assert app.screen_contains("999")


@pytest.mark.asyncio
async def test_cancelling_the_task_stops_further_progress_delivery():
    """`report` only ever reacts to a call that already happened -- so
    cancelling whatever task is driving the worker (here an `async def`
    loop, rather than a thread, to cancel it directly) is all it takes to
    stop delivery: no more values arrive once the task is done."""
    delivered = []

    def cb(value):
        delivered.append(value)

    def view():
        return Text("", id="t:value")

    app = App(20, 5, view=view)
    report = aio.progress(app.qui.waker(), cb)

    async def worker() -> None:
        i = 0
        while True:
            report(i)
            i += 1
            await asyncio.sleep(0)

    task = asyncio.create_task(worker())
    await asyncio.sleep(0.01)
    task.cancel()
    with pytest.raises(asyncio.CancelledError):
        await task

    # Lets any single delivery `report`'s last call before cancellation
    # already scheduled actually run, so it isn't mistaken for "delivery
    # kept going after cancellation" below.
    await asyncio.sleep(0)
    count_at_cancel = len(delivered)

    await asyncio.sleep(0.05)
    assert len(delivered) == count_at_cancel
