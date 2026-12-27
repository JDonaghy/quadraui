// `Chat` is a controlled widget: it paints exactly the fields it is sent, so
// `ChatModel` keeps them and stores each write-back event (through the
// library's own `Chat::apply`). These tests drive the real event -> handle ->
// render path.
const { test } = require("node:test");
const assert = require("node:assert/strict");

const { App, Chat, ChatModel, Column, Text } = require("@quadraui/node/app");
const { harness } = require("@quadraui/node/testing");
const { QuiApp, markdownToStyled } = require("@quadraui/node");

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

test("markdownToStyled covers headings, emphasis, inline code, lists and fences", () => {
  // `markdownToStyled` reuses the library's own `render_markdown_to_styled`
  // adapter (the same one `Chat::push_turn_markdown` uses on the Rust side),
  // not a second parser -- so every construct its module doc table lists
  // keeps its formatting as a `StyledText` span.
  const styled = markdownToStyled("# Title\n**bold** and *italic* and `code`\n- item\n```\nfn f() {}\n```");
  const spans: Array<{ text: string; bold: boolean; italic: boolean; fg: unknown }> = styled.spans;

  assert.ok(spans.some((s) => s.bold && s.text === "Title"), JSON.stringify(spans));
  assert.ok(spans.some((s) => s.bold && s.text === "bold"), JSON.stringify(spans));
  assert.ok(spans.some((s) => s.italic && s.text === "italic"), JSON.stringify(spans));
  assert.ok(spans.some((s) => s.text === "code" && s.fg !== null), JSON.stringify(spans));
  assert.ok(spans.some((s) => s.text.includes("\u2022")), JSON.stringify(spans));
  assert.ok(spans.some((s) => s.text.includes("fn f() {}")), JSON.stringify(spans));
  // Lines are joined with a literal "\n" separator span, the same assembly
  // `Chat::push_turn_markdown` performs.
  assert.ok(spans.some((s) => s.text === "\n"), JSON.stringify(spans));
  // No raw markdown syntax leaks through unconsumed.
  const joined = spans.map((s) => s.text).join("");
  assert.ok(!joined.includes("# Title"));
  assert.ok(!joined.includes("**bold**"));
  assert.ok(!joined.includes("```"));
});

test("markdownToStyled's result feeds ChatModel.pushTurn and renders", () => {
  const model = new ChatModel();
  model.pushTurn("Assistant", markdownToStyled("# Title\n- one\n- two"));
  const app = new App(70, 20, { view: () => Chat(model, { id: "ai" }) });
  const h = harness(app);
  h.assertText("Title", "one", "two");
});

test("markdownToStyled honours an explicit theme", () => {
  // `theme` takes a whole `Theme` object -- the same shape `QuiApp.theme()`
  // returns -- not a partial override.
  const customTheme = new QuiApp(10, 5).theme();
  customTheme.accent_fg = { r: 1, g: 2, b: 3, a: 255 };

  const defaultCode = markdownToStyled("`code`").spans[0];
  const customCode = markdownToStyled("`code`", customTheme).spans[0];
  assert.notDeepEqual(defaultCode.fg, customCode.fg);
  assert.deepEqual(customCode.fg, { r: 1, g: 2, b: 3, a: 255 });
});

test("markdownToStyled rejects a malformed theme", () => {
  assert.throws(() => markdownToStyled("text", { accent_fg: "not-a-color" }), /theme/);
});
