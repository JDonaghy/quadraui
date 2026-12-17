// `Chat` is a controlled widget: it paints exactly the fields it is sent, so
// `ChatModel` keeps them and stores each write-back event (through the
// library's own `Chat::apply`). These tests drive the real event -> handle ->
// render path.
const { test } = require("node:test");
const assert = require("node:assert/strict");

const { App, Chat, ChatModel, Column, Text } = require("@quadraui/node/app");
const { harness } = require("@quadraui/node/testing");

function build(model: any, options: Record<string, unknown> = {}) {
  const app = new App(70, 20, {
    view: () => Column([Text("above", { size: "content" }), Chat(model, { id: "ai", ...options })]),
  });
  return harness(app);
}

function seeded() {
  const model = new ChatModel({ status: { spans: [{ text: "AI Assistant", fg: null, bg: null }] }, submit_on_enter: true });
  model.pushTurn("Assistant", "Hello, ask me anything");
  model.pushTurn("User", "What indexes does users have?");
  return model;
}

test("the transcript, status strip and a Send button paint", () => {
  const h = build(seeded());
  h.assertText("AI Assistant", "Hello, ask me anything", "What indexes does users have?", "Send");
});

test("typing into the chat is stored on the model and survives the next frame", () => {
  const model = seeded();
  const h = build(model);
  h.focus("ai");
  h.type("show slow queries");
  assert.equal(model.inputText, "show slow queries");
  h.assertText("show slow queries");
});

test("Enter submits the whole input; the app answers and clears the composer", () => {
  const model = seeded();
  const seen: string[] = [];
  const h = build(model, {
    onSubmit: (text: string) => {
      seen.push(text);
      model.pushTurn("User", text);
      model.clearInput();
    },
  });
  h.focus("ai");
  h.type("explain this plan");
  h.press("Enter");
  assert.deepEqual(seen, ["explain this plan"]);
  assert.equal(model.inputText, "");
  h.assertText("explain this plan");
});

test("Stop reaches onStop only while busy", () => {
  const model = seeded();
  let stops = 0;
  const h = build(model, { onStop: () => stops++ });
  h.assertNotText("Stop");
  model.fields.busy = true;
  h.refresh();
  h.assertText("Stop");
  h.clickText("Stop");
  assert.equal(stops, 1);
});

test("Esc reaches onCancel", () => {
  let cancelled = 0;
  const h = build(seeded(), { onCancel: () => cancelled++ });
  h.focus("ai");
  h.press("Escape");
  assert.equal(cancelled, 1);
});

test("folding a turn from the keyboard is stored on the model and reported to onChange", () => {
  const model = seeded();
  const events: any[] = [];
  const h = build(model, { onChange: (e: unknown) => events.push(e) });
  h.focus("ai"); // the chat's first focus stop is turn 0
  h.press("Enter"); // fold it
  assert.deepEqual(model.fields.collapsed_turns, [0]);
  assert.ok(events.some((e) => "TurnCollapsed" in e), JSON.stringify(events));
  assert.equal(model.fields.focused_turn, 0);
});

test("a click on a transcript turn reaches onTurnClick", () => {
  const clicks: Array<[number, number]> = [];
  const h = build(seeded(), { onTurnClick: (turn: number, row: number) => clicks.push([turn, row]) });
  h.clickText("What indexes does users have?");
  assert.ok(clicks.length >= 1 && clicks[0][0] === 1, JSON.stringify(clicks));
});

test("two chats keep separate state", () => {
  const a = seeded();
  const b = new ChatModel();
  const app = new App(70, 24, {
    view: () => Column([Chat(a, { id: "chat:a" }), Chat(b, { id: "chat:b" })]),
  });
  const h = harness(app);
  h.focus("chat:b");
  h.type("only in b");
  assert.equal(b.inputText, "only in b");
  assert.equal(a.inputText, "");
});

test("ChatModel.apply stores each write-back event and ignores semantic ones", () => {
  const model = new ChatModel();
  model.pushTurn("User", "one");
  model.pushTurn("User", "two");
  model.apply({ InputChanged: { lines: ["a", "b"], cursor: [1, 1], anchor: null } });
  assert.equal(model.inputText, "a\nb");
  assert.deepEqual(model.fields.input_cursor, [1, 1]);
  model.apply({ TranscriptScrolled: { scroll_top: 4, stuck_to_bottom: false } });
  assert.equal(model.fields.transcript_scroll_top, 4);
  assert.equal(model.fields.stuck_to_bottom, false);
  model.apply({ FocusedTurnChanged: { turn: 1 } });
  assert.equal(model.fields.focused_turn, 1);
  model.apply({ TurnCollapsed: { turn_idx: 0, collapsed: true } });
  assert.deepEqual(model.fields.collapsed_turns, [0]);
  const before = JSON.stringify(model.fields);
  model.apply("StopRequested");
  model.apply({ Submit: { text: "x" } });
  assert.equal(JSON.stringify(model.fields), before);
  assert.equal(model.fields.transcript.length, 2, "the transcript the app owns is untouched");
});

test("ChatModel.apply rejects an event that is not a ChatEvent", () => {
  assert.throws(() => new ChatModel().apply({ Nope: {} } as never), /chat event/);
});

test("clearInput empties the composer", () => {
  const model = new ChatModel();
  model.apply({ InputChanged: { lines: ["draft"], cursor: [0, 5], anchor: null } });
  model.clearInput();
  assert.equal(model.inputText, "");
  assert.deepEqual(model.fields.input_cursor, [0, 0]);
});
