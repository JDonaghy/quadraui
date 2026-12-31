// Unit tests for `js/app/`: id auto-assignment stability across re-render,
// callback dispatch (`Tree`, `Table`, `List`, `Tabs`, `Button`), component
// state survival, and redraw-on-mutation -- the four properties the app layer's
// own module doc (`js/app/index.ts`) promises and `examples/file_manager_app.ts`
// relies on wholesale. Mirrors `quadraui-py/tests/test_app_layer.py` 1:1.
//
// Run with `npm run build:debug` (or `npm run build`) then `npm test`.
const { test } = require("node:test");
const assert = require("node:assert/strict");

const {
  App,
  Button,
  Checkbox,
  Column,
  ComboBox,
  Component,
  DropdownField,
  Form,
  List,
  NumberField,
  Password,
  PasswordField,
  RadioField,
  Select,
  SidebarPanel,
  Slider,
  SliderField,
  Split,
  StatusBar,
  Table,
  Tabs,
  Tab,
  Text,
  TextArea,
  TextAreaField,
  TextDisplay,
  TextField,
  TextInputField,
  ToggleField,
  Toolbar,
  Tree,
} = require("@quadraui/node/app");

const NO_MODS = { shift: false, ctrl: false, alt: false, cmd: false };

function keyEvent(key: unknown) {
  return { KeyPressed: { key, modifiers: NO_MODS, repeat: false } };
}

// --- id auto-assignment -----------------------------------------------------

test("auto-assigned ids are stable across a re-render at the same position", () => {
  const calls: number[] = [];
  const app = new App(20, 5, { view: () => Button("Save", { onClick: () => calls.push(1) }) });

  const idsBefore = new Set(Object.keys(app._registry));
  assert.ok(app.screenContains("Save"));
  app.step();
  const idsAfter = new Set(Object.keys(app._registry));
  assert.deepEqual(idsBefore, idsAfter);
  assert.equal(idsBefore.size, 1);
});

test("auto ids differ by structural position", () => {
  const app = new App(20, 5, {
    view: () => Column([Button("A", { onClick: () => {} }), Button("B", { onClick: () => {} })]),
  });
  assert.ok(app.screenContains("A"));
  const ids = Object.keys(app._registry).sort();
  assert.equal(ids.length, 2);
  assert.notEqual(ids[0], ids[1]);
});

test("every id-bearing node constructor accepts an omitted id", () => {
  const app = new App(20, 5, {
    view: () => {
      const tree = Tree([], { onActivate: () => {} });
      const table = Table([], []);
      const lst = List([], { onSelect: () => {} });
      const status = StatusBar([], []);
      const text = TextDisplay([]);
      const tabs = Tabs([Tab(text, { title: "one" })]);
      const panel = SidebarPanel(Column([tree, table, lst, status, tabs]));
      return Split(panel, text);
    },
  });
  assert.notEqual(app._render(), null);
});

test("auto ids from every node constructor are stable across re-render", () => {
  const app = new App(20, 5, {
    view: () =>
      Split(Tree([], { onClick: () => {} }), Table([], [], { onSelect: () => {} })),
  });
  const idsBefore = Object.keys(app._registry).sort();
  app.step();
  const idsAfter = Object.keys(app._registry).sort();
  assert.deepEqual(idsBefore, idsAfter);
  assert.equal(idsBefore.length, 2);
});

test("Toolbar without an explicit id still builds a wire object", () => {
  const toolbar = Toolbar([{ Action: { id: "a", label: "Go" } }]);
  assert.equal(typeof toolbar.id, "string");
  assert.deepEqual(toolbar.buttons, [{ Action: { id: "a", label: "Go" } }]);

  const other = Toolbar([]);
  assert.notEqual(other.id, toolbar.id);
});

// --- callback dispatch -------------------------------------------------------

test("tree row click and toggle-expand dispatch to their own callback", () => {
  const clicked: unknown[] = [];
  const toggled: unknown[] = [];

  const app = new App(20, 5, {
    view: () =>
      Tree(
        [{ path: [0], indent: 0, icon: null, text: { spans: [] }, badge: null, is_expanded: false }],
        {
          id: "t:tree",
          onClick: (path: unknown, button: unknown) => clicked.push([path, button]),
          onToggleExpand: (path: unknown) => toggled.push(path),
        },
      ),
  });

  app.pushEvent({ Tree: ["t:tree", { RowClicked: { path: [0], button: "Left", modifiers: NO_MODS } }] });
  app.step();
  assert.deepEqual(clicked, [[[0], "Left"]]);
  assert.deepEqual(toggled, []);

  app.pushEvent({ Tree: ["t:tree", { RowToggleExpand: { path: [0] } }] });
  app.step();
  assert.deepEqual(toggled, [[0]]);
});

test("tree row action dispatches to onRowAction, not onClick or onToggleExpand", () => {
  const clicked: unknown[] = [];
  const toggled: unknown[] = [];
  const acted: unknown[] = [];

  const app = new App(20, 5, {
    view: () =>
      Tree(
        [
          {
            path: [0],
            indent: 0,
            icon: null,
            text: { spans: [{ text: "alpha" }] },
            badge: null,
            is_expanded: false,
          },
        ],
        {
          id: "t:tree",
          rowActions: [
            { path: [0], actions: [{ id: "pin", icon: { glyph: "p", fallback: "PIN" }, visibility: "Always" }] },
          ],
          onClick: (path: unknown, button: unknown) => clicked.push([path, button]),
          onToggleExpand: (path: unknown) => toggled.push(path),
          onRowAction: (path: unknown, actionId: string) => acted.push([path, actionId]),
        },
      ),
  });

  app.step();
  // The action paints from the `row_action_tree` wire kind and the real
  // hit-test resolves a press on it to `RowAction`.
  const rows: string[] = app.screen().split("\n");
  const y = rows.findIndex((line) => line.includes("PIN"));
  assert.ok(y >= 0, `PIN painted:\n${rows.join("\n")}`);
  app.pushEvent({ MouseDown: { button: "Left", position: { x: rows[y].indexOf("PIN") + 0.5, y }, modifiers: {} } });
  app.step();
  assert.deepEqual(acted, [[[0], "pin"]]);
  assert.deepEqual(clicked, []);
  assert.deepEqual(toggled, []);
});

test("table row double-clicked dispatches onActivate, not onSelect", () => {
  const activated: unknown[] = [];
  const selected: unknown[] = [];

  const app = new App(20, 5, {
    view: () =>
      Table(
        [{ title: "Name", width: { Flex: 1.0 }, align: "Left" }],
        [{ cells: [{ spans: [{ text: "a", fg: null, bg: null }] }] }],
        {
          id: "t:grid",
          onActivate: (idx: unknown) => activated.push(idx),
          onSelect: (idx: unknown) => selected.push(idx),
        },
      ),
  });

  app.pushEvent({ DataTable: ["t:grid", { RowSelected: { idx: 0 } }] });
  app.step();
  assert.deepEqual(selected, [0]);
  assert.deepEqual(activated, []);

  app.pushEvent({ DataTable: ["t:grid", { RowDoubleClicked: { idx: 0 } }] });
  app.step();
  assert.deepEqual(activated, [0]);
});

test("list selection changed dispatches onSelect, not onActivate", () => {
  const selected: unknown[] = [];
  const activated: unknown[] = [];

  const app = new App(20, 5, {
    view: () =>
      List([{ text: { spans: [{ text: "a", fg: null, bg: null }] } }], {
        id: "t:list",
        onSelect: (idx: unknown) => selected.push(idx),
        onActivate: (idx: unknown) => activated.push(idx),
      }),
  });

  app.pushEvent({ List: ["t:list", { SelectionChanged: { idx: 0 } }] });
  app.step();
  assert.deepEqual(selected, [0]);
  assert.deepEqual(activated, []);
});

test("list item double-clicked and item activated both dispatch onActivate", () => {
  const activated: unknown[] = [];

  const app = new App(20, 5, {
    view: () =>
      List([{ text: { spans: [{ text: "a", fg: null, bg: null }] } }], {
        id: "t:list",
        onActivate: (idx: unknown) => activated.push(idx),
      }),
  });

  app.pushEvent({ List: ["t:list", { ItemDoubleClicked: { idx: 0 } }] });
  app.step();
  assert.deepEqual(activated, [0]);

  app.pushEvent({ List: ["t:list", { ItemActivated: { idx: 0 } }] });
  app.step();
  assert.deepEqual(activated, [0, 0]);
});

test("list without selected defaults selected_idx to zero", () => {
  const app = new App(20, 5, { view: () => List([], { id: "t:list" }) });
  const wire = app._render() as Record<string, Record<string, unknown>>;
  assert.equal(wire.list.selected_idx, 0);
});

test("list selected/title/bordered reach the payload when passed", () => {
  const app = new App(20, 5, {
    view: () =>
      List([], {
        id: "t:list",
        selected: 2,
        title: { spans: [{ text: "Files", fg: null, bg: null }] },
        bordered: true,
      }),
  });
  const payload = (app._render() as Record<string, Record<string, unknown>>).list;
  assert.equal(payload.selected_idx, 2);
  assert.deepEqual(payload.title, { spans: [{ text: "Files", fg: null, bg: null }] });
  assert.equal(payload.bordered, true);
});

test("list title and bordered are omitted when not passed", () => {
  const app = new App(20, 5, { view: () => List([], { id: "t:list" }) });
  const payload = (app._render() as Record<string, Record<string, unknown>>).list;
  assert.ok(!("title" in payload));
  assert.ok(!("bordered" in payload));
});

test("list KeyPressed falls through to onEvent", () => {
  // A focus-scoped `{List: [id, {KeyPressed: ...}]}` is not one of `List`'s
  // own callback variants (`SelectionChanged`/`ItemDoubleClicked`/
  // `ItemActivated`), so it must still reach the global `onEvent` escape
  // hatch rather than being silently swallowed.
  const fallenThrough: unknown[] = [];

  const app = new App(20, 5, {
    view: () => List([], { id: "t:list", onSelect: () => {} }),
    onEvent: (event: unknown) => fallenThrough.push(event),
  });
  app.pushEvent({ List: ["t:list", { KeyPressed: { key: "j", modifiers: NO_MODS } }] });
  app.step();
  assert.equal(fallenThrough.length, 1);
  const [widgetId, activation] = (fallenThrough[0] as Record<string, unknown>).List as [string, unknown];
  assert.equal(widgetId, "t:list");
  assert.deepEqual(activation, { KeyPressed: { key: "j", modifiers: NO_MODS } });
});

test("list SelectionChanged with no onSelect falls through to onEvent", () => {
  const fallenThrough: unknown[] = [];

  const app = new App(20, 5, {
    view: () => List([], { id: "t:list" }),
    onEvent: (event: unknown) => fallenThrough.push(event),
  });
  app.pushEvent({ List: ["t:list", { SelectionChanged: { idx: 0 } }] });
  app.step();
  assert.equal(fallenThrough.length, 1);
  const [widgetId, activation] = (fallenThrough[0] as Record<string, unknown>).List as [string, unknown];
  assert.equal(widgetId, "t:list");
  assert.deepEqual(activation, { SelectionChanged: { idx: 0 } });
});

// --- scroll position (Table / List / Tree) ----------------------------

test("Table/List/Tree scrollOffset and scrollPx reach the descriptor and are omitted when unset", () => {
  const app = new App(20, 5, {
    view: () =>
      Column([
        Table([], [], { id: "t:table", scrollOffset: 3, scrollPx: 3.5 }),
        List([], { id: "t:list", scrollOffset: 4, scrollPx: 4.5 }),
        Tree([], { id: "t:tree", scrollOffset: 5, scrollPx: 5.5 }),
      ]),
  });
  const wire = app._render() as Record<string, unknown>;
  const [table, list, tree] = wire.column as Record<string, Record<string, unknown>>[];
  assert.equal(table.data_table.scroll_offset, 3);
  assert.equal(table.data_table.scroll_px, 3.5);
  assert.equal(list.list.scroll_offset, 4);
  assert.equal(list.list.scroll_px, 4.5);
  assert.equal(tree.tree.scroll_offset, 5);
  assert.equal(tree.tree.scroll_px, 5.5);

  const plain = new App(20, 5, {
    view: () =>
      Column([Table([], [], { id: "t:table" }), List([], { id: "t:list" }), Tree([], { id: "t:tree" })]),
  });
  const plainWire = plain._render() as Record<string, unknown>;
  const [plainTable, plainList, plainTree] = plainWire.column as Record<string, Record<string, unknown>>[];
  assert.ok(!("scroll_offset" in plainTable.data_table) && !("scroll_px" in plainTable.data_table));
  assert.ok(!("scroll_offset" in plainList.list) && !("scroll_px" in plainList.list));
  assert.ok(!("scroll_offset" in plainTree.tree) && !("scroll_px" in plainTree.tree));
});

test("DataTable/Tree ScrollChanged dispatches onScroll with the new offset", () => {
  const tableSeen: number[] = [];
  const treeSeen: number[] = [];
  const app = new App(20, 5, {
    view: () =>
      Column([
        Table([], [], { id: "t:table", onScroll: (offset: number) => tableSeen.push(offset) }),
        Tree([], { id: "t:tree", onScroll: (offset: number) => treeSeen.push(offset) }),
      ]),
  });
  app.pushEvent({ DataTable: ["t:table", { ScrollChanged: { scroll_offset: 7 } }] });
  app.step();
  app.pushEvent({ Tree: ["t:tree", { ScrollChanged: { scroll_offset: 9 } }] });
  app.step();
  assert.deepEqual(tableSeen, [7]);
  assert.deepEqual(treeSeen, [9]);
});

test("DataTable/Tree ScrollChanged with no onScroll falls through to onEvent", () => {
  const fallenThrough: unknown[] = [];
  const app = new App(20, 5, {
    view: () => Column([Table([], [], { id: "t:table" }), Tree([], { id: "t:tree" })]),
    onEvent: (event: unknown) => fallenThrough.push(event),
  });
  app.pushEvent({ DataTable: ["t:table", { ScrollChanged: { scroll_offset: 7 } }] });
  app.step();
  assert.deepEqual(fallenThrough, [{ DataTable: ["t:table", { ScrollChanged: { scroll_offset: 7 } }] }]);
});

test("a List's uncontrolled ScrollOffsetChanged dispatches onScroll with the new offset", () => {
  const seen: number[] = [];
  const app = new App(20, 5, {
    view: () => List([], { id: "t:list", onScroll: (offset: number) => seen.push(offset) }),
  });
  app.pushEvent({ ScrollOffsetChanged: { widget: "t:list", new_offset: 6 } });
  app.step();
  assert.deepEqual(seen, [6]);
});

test("ScrollOffsetChanged for a widget with no onScroll falls through to onEvent", () => {
  const fallenThrough: unknown[] = [];
  const app = new App(20, 5, {
    view: () => List([], { id: "t:list" }),
    onEvent: (event: unknown) => fallenThrough.push(event),
  });
  app.pushEvent({ ScrollOffsetChanged: { widget: "t:list", new_offset: 6 } });
  app.step();
  assert.deepEqual(fallenThrough, [{ ScrollOffsetChanged: { widget: "t:list", new_offset: 6 } }]);
});

// --- form / form fields -----------------------------------------------

test("TextInputField dispatches onChange per keystroke and onSubmit on commit", () => {
  const changes: string[] = [];
  const submits: string[] = [];

  const app = new App(40, 5, {
    view: () =>
      Form(
        [
          TextInputField("Name", "Alice", {
            id: "f:name",
            onChange: (value: string) => changes.push(value),
            onSubmit: (value: string) => submits.push(value),
          }),
        ],
        { id: "t:settings" },
      ),
  });

  // The outer tuple id is the `Form`'s own id (`t:settings`), never the
  // field's -- `FormEvent`'s own `id` (here `f:name`) carries the field.
  app.pushEvent({ Form: ["t:settings", { TextInputChanged: { id: "f:name", value: "Alicia" } }] });
  app.step();
  app.pushEvent({ Form: ["t:settings", { TextInputCommitted: { id: "f:name", value: "Alicia" } }] });
  app.step();
  assert.deepEqual(changes, ["Alicia"]);
  assert.deepEqual(submits, ["Alicia"]);
});

test("ToggleField dispatches onChange with the new value", () => {
  const changes: boolean[] = [];

  const app = new App(40, 5, {
    view: () =>
      Form([ToggleField("Enabled", false, { id: "f:enabled", onChange: (value: boolean) => changes.push(value) })], {
        id: "t:settings",
      }),
  });

  app.pushEvent({ Form: ["t:settings", { ToggleChanged: { id: "f:enabled", value: true } }] });
  app.step();
  assert.deepEqual(changes, [true]);
});

test("DropdownField dispatches onChange with the selected index", () => {
  const changes: number[] = [];
  const choices = [{ spans: [{ text: "A", fg: null, bg: null }] }, { spans: [{ text: "B", fg: null, bg: null }] }];

  const app = new App(40, 5, {
    view: () =>
      Form([DropdownField("Role", choices, 0, { id: "f:role", onChange: (idx: number) => changes.push(idx) })], {
        id: "t:settings",
      }),
  });

  app.pushEvent({ Form: ["t:settings", { DropdownChanged: { id: "f:role", selected_idx: 1 } }] });
  app.step();
  assert.deepEqual(changes, [1]);
});

test("SliderField dispatches onChange with the new value", () => {
  const changes: number[] = [];

  const app = new App(40, 5, {
    view: () =>
      Form([SliderField("Volume", 5, 0, 10, { id: "f:vol", onChange: (value: number) => changes.push(value) })], {
        id: "t:settings",
      }),
  });

  app.pushEvent({ Form: ["t:settings", { SliderChanged: { id: "f:vol", value: 7 } }] });
  app.step();
  assert.deepEqual(changes, [7]);
});

test("RadioField dispatches onChange with the selected index", () => {
  const changes: number[] = [];

  const app = new App(40, 5, {
    view: () =>
      Form(
        [RadioField("Type", ["SQLite", "Postgres", "MySQL"], 1, { id: "f:type", onChange: (idx: number) => changes.push(idx) })],
        { id: "t:settings" },
      ),
  });

  app.pushEvent({ Form: ["t:settings", { RadioChanged: { id: "f:type", selected: 2 } }] });
  app.step();
  assert.deepEqual(changes, [2]);
});

test("NumberField dispatches onChange with the new value", () => {
  const changes: number[] = [];

  const app = new App(40, 5, {
    view: () =>
      Form([NumberField("Port", 5432, 1, 65535, { id: "f:port", onChange: (value: number) => changes.push(value) })], {
        id: "t:settings",
      }),
  });

  app.pushEvent({ Form: ["t:settings", { NumberChanged: { id: "f:port", value: 5433 } }] });
  app.step();
  assert.deepEqual(changes, [5433]);
});

test("PasswordField dispatches onChange per keystroke and onSubmit on commit", () => {
  const changes: string[] = [];
  const submits: string[] = [];

  const app = new App(40, 5, {
    view: () =>
      Form(
        [
          PasswordField("Secret", "", {
            id: "f:pwd",
            onChange: (value: string) => changes.push(value),
            onSubmit: (value: string) => submits.push(value),
          }),
        ],
        { id: "t:settings" },
      ),
  });

  app.pushEvent({ Form: ["t:settings", { TextInputChanged: { id: "f:pwd", value: "s3cr3t" } }] });
  app.step();
  app.pushEvent({ Form: ["t:settings", { TextInputCommitted: { id: "f:pwd", value: "s3cr3t" } }] });
  app.step();
  assert.deepEqual(changes, ["s3cr3t"]);
  assert.deepEqual(submits, ["s3cr3t"]);
});

test("TextAreaField dispatches onChange but never onSubmit (Enter inserts a newline, not a commit)", () => {
  const changes: string[] = [];

  const app = new App(40, 5, {
    view: () =>
      Form([TextAreaField("Notes", "hi", { id: "f:notes", onChange: (value: string) => changes.push(value) })], {
        id: "t:settings",
      }),
  });

  app.pushEvent({ Form: ["t:settings", { TextInputChanged: { id: "f:notes", value: "hi\nthere" } }] });
  app.step();
  assert.deepEqual(changes, ["hi\nthere"]);
  // No `FORM_FIELD_EVENT_MAP` entry claims `TextInputCommitted` under
  // `on_submit` for this field -- `TextAreaField` never registers one --
  // so sending it anyway must fall through rather than throw.
  app.pushEvent({ Form: ["t:settings", { TextInputCommitted: { id: "f:notes", value: "hi\nthere" } }] });
  app.step();
  assert.deepEqual(changes, ["hi\nthere"]);
});

test("Form resolves an unlabeled field's own id from its position, like Tabs' own tabs", () => {
  const changes: boolean[] = [];

  const app = new App(40, 5, {
    view: () =>
      Form(
        [
          TextInputField("Name", "Alice"),
          ToggleField("Enabled", false, { onChange: (value: boolean) => changes.push(value) }),
        ],
        { id: "t:form" },
      ),
  });

  const wire = app._render() as Record<string, Record<string, unknown>>;
  const fields = wire.form.fields as Array<Record<string, unknown>>;
  assert.equal(fields[0].id, "t:form:field:0");
  assert.equal(fields[1].id, "t:form:field:1");

  app.pushEvent({ Form: ["t:form", { ToggleChanged: { id: "t:form:field:1", value: true } }] });
  app.step();
  assert.deepEqual(changes, [true]);
});

test("a Form field with no onChange falls through to onEvent", () => {
  const fallenThrough: unknown[] = [];

  const app = new App(40, 5, {
    view: () => Form([ToggleField("Enabled", false, { id: "f:enabled" })], { id: "t:settings" }),
    onEvent: (event: unknown) => fallenThrough.push(event),
  });

  app.pushEvent({ Form: ["t:settings", { ToggleChanged: { id: "f:enabled", value: true } }] });
  app.step();
  assert.equal(fallenThrough.length, 1);
});

test("standalone Checkbox/Slider/Select/Password/TextArea leaves dispatch onChange the same way a Form field does", () => {
  const changes: Record<string, unknown[]> = { checkbox: [], slider: [], select: [], password: [], textarea: [] };

  const app = new App(40, 5, {
    view: () =>
      Column([
        Checkbox(false, { id: "l:checkbox", onChange: (v: boolean) => changes.checkbox.push(v) }),
        Slider(0, 0, 10, { id: "l:slider", onChange: (v: number) => changes.slider.push(v) }),
        Select(["One", "Two"], { id: "l:select", onChange: (v: number) => changes.select.push(v) }),
        Password("", { id: "l:password", onChange: (v: string) => changes.password.push(v) }),
        TextArea("", { id: "l:textarea", onChange: (v: string) => changes.textarea.push(v) }),
      ]),
  });

  app.pushEvent({ Form: ["l:checkbox", { ToggleChanged: { id: "l:checkbox", value: true } }] });
  app.step();
  app.pushEvent({ Form: ["l:slider", { SliderChanged: { id: "l:slider", value: 3 } }] });
  app.step();
  app.pushEvent({ Form: ["l:select", { DropdownChanged: { id: "l:select", selected_idx: 1 } }] });
  app.step();
  app.pushEvent({ Form: ["l:password", { TextInputChanged: { id: "l:password", value: "hi" } }] });
  app.step();
  app.pushEvent({ Form: ["l:textarea", { TextInputChanged: { id: "l:textarea", value: "hi" } }] });
  app.step();

  assert.deepEqual(changes, {
    checkbox: [true],
    slider: [3],
    select: [1],
    password: ["hi"],
    textarea: ["hi"],
  });
});

test("standalone ComboBox dispatches onTextChange, onCommit and onCancel", () => {
  const textChanges: string[] = [];
  const commits: string[] = [];
  const cancels: number[] = [];

  const app = new App(40, 5, {
    view: () =>
      ComboBox(["Apple", "Apricot", "Banana"], "", {
        id: "l:fruit",
        onTextChange: (text: string) => textChanges.push(text),
        onCommit: (value: string) => commits.push(value),
        onCancel: () => cancels.push(1),
      }),
  });

  app.pushEvent({ Form: ["l:fruit", { ComboBoxTextChanged: { id: "l:fruit", value: "ap" } }] });
  app.step();
  app.pushEvent({ Form: ["l:fruit", { ComboBoxCommitted: { id: "l:fruit", value: "Apricot" } }] });
  app.step();
  app.pushEvent({ Form: ["l:fruit", { ComboBoxCancelled: { id: "l:fruit" } }] });
  app.step();

  assert.deepEqual(textChanges, ["ap"]);
  assert.deepEqual(commits, ["Apricot"]);
  assert.deepEqual(cancels, [1]);
});

test("standalone Password dispatches onSubmit on TextInputCommitted", () => {
  const submits: string[] = [];

  const app = new App(40, 5, {
    view: () => Password("", { id: "l:password", onSubmit: (v: string) => submits.push(v) }),
  });

  app.pushEvent({ Form: ["l:password", { TextInputCommitted: { id: "l:password", value: "hi" } }] });
  app.step();
  assert.deepEqual(submits, ["hi"]);
});

test("a Form field's on_change is keyed off the field's own id, not the wrapping Form's", () => {
  // `FormEvent`'s own `id` is the field's, never the wrapping `Form`'s
  // (see `quadraui::primitives::form::FormEvent`'s own doc) -- so a
  // field's `onChange` must be looked up by its own id, and a payload
  // naming the `Form`'s id instead must not accidentally match it.
  const seen: boolean[] = [];

  const app = new App(20, 5, {
    view: () => Form([ToggleField("Enabled", true, { id: "f:toggle", onChange: (v: boolean) => seen.push(v) })], { id: "t:form" }),
  });

  app.pushEvent({ Form: ["t:form", { ToggleChanged: { id: "t:form", value: false } }] });
  app.step();
  assert.deepEqual(seen, [], "the Form's own id must not be mistaken for the field's");

  app.pushEvent({ Form: ["t:form", { ToggleChanged: { id: "f:toggle", value: false } }] });
  app.step();
  assert.deepEqual(seen, [false]);
});

test("Checkbox onChange fires on a real hit-tested click, through the engine's own dispatch", () => {
  // End-to-end, through the real engine's own hit-test and semantic
  // dispatch -- not a hand-built `Form` event -- the same way "button
  // onClick fires on a hit-tested MouseDown" proves `Button`'s own
  // wiring.
  const seen: boolean[] = [];

  const app = new App(20, 5, {
    view: () => Checkbox(true, { id: "t:cb", onChange: (v: boolean) => seen.push(v) }),
  });

  clickAt(app);
  assert.deepEqual(seen, [false]);
});

test("DropdownField opens its popup over the content below on a real click with zero app focus plumbing; picking an option fires onChange and closes it", () => {
  // The issue's own acceptance scenario (#3223): a click opens the list
  // with no app round-trip through `focusedField`/`hasFocus`, the popup
  // paints over the row below rather than pushing it down, and picking a
  // different option both fires `onChange` and closes the list again.
  const changes: number[] = [];
  const choices = [
    { spans: [{ text: "Admin", fg: null, bg: null }] },
    { spans: [{ text: "User", fg: null, bg: null }] },
    { spans: [{ text: "Guest", fg: null, bg: null }] },
  ];

  const app = new App(40, 10, {
    view: () =>
      Column([
        Form([DropdownField("Role", choices, 0, { id: "f:role", onChange: (idx: number) => changes.push(idx) })], {
          id: "t:settings",
        }),
        Text("below", { id: "t:below" }),
      ]),
  });
  app.step();

  const belowRowBefore = locateText(app, "below")[0];
  assert.ok(app.screenContains("Admin"), "the field's current value paints before any click");
  assert.ok(!app.screenContains("Guest"), "the closed list's other options are not painted yet");

  clickText(app, "Admin");
  assert.equal(locateText(app, "below")[0], belowRowBefore, "the row below must not move once the popup opens");
  assert.ok(app.screenContains("Guest"), "opening the list paints every option over the content below");

  clickText(app, "User");
  assert.deepEqual(changes, [1]);
  assert.equal(locateText(app, "below")[0], belowRowBefore, "the row below must still not have moved");
  assert.ok(!app.screenContains("Guest"), "picking an option closes the list again");
});

test("standalone Select changes its value on a real click with zero app focus plumbing, and the content below doesn't move", () => {
  const changes: number[] = [];

  const app = new App(40, 10, {
    view: () =>
      Column([
        Select(["Admin", "User", "Guest"], { id: "l:role", size: 1, onChange: (idx: number) => changes.push(idx) }),
        Text("below", { id: "t:below" }),
      ]),
  });
  app.step();

  const belowRowBefore = locateText(app, "below")[0];
  clickText(app, "Admin");
  assert.deepEqual(changes, [1]);
  assert.equal(locateText(app, "below")[0], belowRowBefore, "the row below must not move on a plain click");
});

test("ComboBox opens its popup on a real click once the app applies its controlled state, and picking an option fires onCommit and closes it", () => {
  // Unlike DropdownField/Select, ComboBox is a controlled component: the
  // widget only reads `open`/`text`, so this view feeds them back from
  // `onTextChange`/`onCommit` the way the builder's own doc requires. A
  // `pushEvent` of a synthetic `FormEvent` wouldn't prove the builder's
  // payload actually decodes and routes through a real click -- this
  // drives the field with `clickText` instead. The initial text "ap"
  // filters to "Apple"/"Apricot" (not "Banana") so the field itself has
  // a unique lowercase string to click that never collides with a
  // dropdown row's own capitalised label.
  let text = "ap";
  let open = false;
  const commits: string[] = [];

  const app = new App(40, 10, {
    view: () =>
      Column([
        ComboBox(["Apple", "Apricot", "Banana"], text, {
          id: "l:fruit",
          open,
          onTextChange: (value: string) => {
            text = value;
            open = true;
          },
          onCommit: (value: string) => {
            text = value;
            open = false;
            commits.push(value);
          },
        }),
        Text("below", { id: "t:below" }),
      ]),
  });
  app.step();

  const belowRowBefore = locateText(app, "below")[0];
  assert.ok(!app.screenContains("Apricot"), "the closed list's other options are not painted yet");

  clickText(app, "ap");
  assert.equal(locateText(app, "below")[0], belowRowBefore, "the row below must not move once the popup opens");
  assert.ok(app.screenContains("Apricot"), "applying ComboBoxTextChanged's open=true paints the filtered options over the content below");

  clickText(app, "Apple");
  assert.deepEqual(commits, ["Apple"]);
  assert.equal(text, "Apple");
  assert.equal(locateText(app, "below")[0], belowRowBefore, "the row below must still not have moved");
  assert.ok(!app.screenContains("Apricot"), "picking an option closes the list again");
});

test("Tabs forwards scrollOffset/focusedIndex/chrome/showTabClose to the layout tabs wire payload", () => {
  const node = Tabs([Tab(TextDisplay([], { id: "t:c0" }), { title: "one" })], {
    id: "t:tabs",
    scrollOffset: 1,
    focusedIndex: 0,
    chrome: { active_frame: "Brackets" },
    showTabClose: false,
  });
  const built = node.build("t:tabs", { tabs: [{ text_display: { id: "t:c0", lines: [] } }] }) as {
    tabs: Record<string, unknown>;
  };
  assert.equal(built.tabs.scroll_offset, 1);
  assert.equal(built.tabs.focused_index, 0);
  assert.deepEqual(built.tabs.chrome, { active_frame: "Brackets" });
  assert.equal(built.tabs.closable, false, "showTabClose forwards onto the same wire key closable already does");
});

test("Tabs' closable wins over showTabClose when both are set", () => {
  const node = Tabs([Tab(TextDisplay([], { id: "t:c0" }), { title: "one" })], {
    id: "t:tabs",
    closable: true,
    showTabClose: false,
  });
  const built = node.build("t:tabs", { tabs: [{ text_display: { id: "t:c0", lines: [] } }] }) as {
    tabs: Record<string, unknown>;
  };
  assert.equal(built.tabs.closable, true);
});

test("a Tabs node with scrollOffset/focusedIndex/chrome/showTabClose set renders through a real App with no decode error", () => {
  const app = new App(20, 5, {
    view: () =>
      Tabs([Tab(TextDisplay([], { id: "t:c0" }), { title: "one" })], {
        id: "t:tabs",
        scrollOffset: 0,
        focusedIndex: 0,
        chrome: { active_frame: "Brackets" },
        showTabClose: false,
      }),
  });
  app.step();
  assert.ok(app.screenContains("one"), "the tab's own title still paints with chrome/showTabClose set");
});

test("tabs closed dispatches onClose with the index", () => {
  const closed: unknown[] = [];

  const app = new App(20, 5, {
    view: () =>
      Tabs([Tab(TextDisplay([], { id: "t:c0" }), { title: "one" })], {
        id: "t:tabs",
        onClose: (idx: unknown) => closed.push(idx),
      }),
  });

  app.pushEvent({ TabBar: ["t:tabs", { TabClosed: { index: 0 } }] });
  app.step();
  assert.deepEqual(closed, [0]);
});

test("tabs reordered dispatches onReorder with the from/to indices", () => {
  const reordered: unknown[][] = [];

  const app = new App(20, 5, {
    view: () =>
      Tabs(
        [
          Tab(TextDisplay([], { id: "t:c0" }), { title: "one" }),
          Tab(TextDisplay([], { id: "t:c1" }), { title: "two" }),
          Tab(TextDisplay([], { id: "t:c2" }), { title: "three" }),
        ],
        {
          id: "t:tabs",
          onReorder: (fromIndex: unknown, toIndex: unknown) => reordered.push([fromIndex, toIndex]),
        },
      ),
  });

  app.pushEvent({ TabBar: ["t:tabs", { TabReordered: { from_index: 1, to_index: 0 } }] });
  app.step();
  assert.deepEqual(reordered, [[1, 0]]);
});

test("a rightSegments button click dispatches onButtonClick with its own id, and never activates or closes a tab", () => {
  const clicked: unknown[] = [];
  const activated: unknown[] = [];
  const closed: unknown[] = [];

  const app = new App(20, 5, {
    view: () =>
      Tabs([Tab(TextDisplay([], { id: "t:c0" }), { title: "one" })], {
        id: "t:tabs",
        rightSegments: [{ id: "t:tabs:add", text: "+", width_cells: 1 }],
        onButtonClick: (id: unknown) => clicked.push(id),
        onActivate: (idx: unknown) => activated.push(idx),
        onClose: (idx: unknown) => closed.push(idx),
      }),
  });

  clickText(app, "+");
  assert.deepEqual(clicked, ["t:tabs:add"]);
  assert.deepEqual(activated, [], "a right-segment click must not also activate a tab");
  assert.deepEqual(closed, [], "a right-segment click must not also close a tab");
});

test("a tab right-click dispatches onContextMenu with the index and position, not onActivate", () => {
  const menu: unknown[][] = [];
  const activated: unknown[] = [];

  const app = new App(20, 5, {
    view: () =>
      Tabs(
        [
          Tab(TextDisplay([], { id: "t:c0" }), { title: "one" }),
          Tab(TextDisplay([], { id: "t:c1" }), { title: "two" }),
        ],
        {
          id: "t:tabs",
          onContextMenu: (index: unknown, position: unknown) => menu.push([index, position]),
          onActivate: (idx: unknown) => activated.push(idx),
        },
      ),
  });

  app.pushEvent({
    TabBar: ["t:tabs", { ContextMenuRequested: { index: 1, position: { x: 7, y: 0 } } }],
  });
  app.step();
  assert.deepEqual(menu, [[1, { x: 7, y: 0 }]]);
  assert.deepEqual(activated, [], "a right-click must not also activate the tab");
});

test("a tab middle-click dispatches onMiddleClick with the index, not onActivate or onClose", () => {
  const middle: unknown[] = [];
  const activated: unknown[] = [];
  const closed: unknown[] = [];

  const app = new App(20, 5, {
    view: () =>
      Tabs([Tab(TextDisplay([], { id: "t:c0" }), { title: "one" })], {
        id: "t:tabs",
        onMiddleClick: (idx: unknown) => middle.push(idx),
        onActivate: (idx: unknown) => activated.push(idx),
        onClose: (idx: unknown) => closed.push(idx),
      }),
  });

  app.pushEvent({ TabBar: ["t:tabs", { TabMiddleClicked: { index: 0 } }] });
  app.step();
  assert.deepEqual(middle, [0]);
  assert.deepEqual(activated, []);
  assert.deepEqual(closed, []);
});

function clickAt(app: any, x = 0, y = 0) {
  app.pushEvent({ MouseDown: { button: "Left", position: { x, y }, modifiers: {} } });
  app.step();
}

test("button onClick fires on a hit-tested MouseDown", () => {
  const clicks: number[] = [];
  const app = new App(20, 5, { view: () => Button("Save", { id: "t:save", onClick: () => clicks.push(1) }) });
  clickAt(app);
  assert.deepEqual(clicks, [1]);
});

test("button onClick fires on Enter while focused", () => {
  const clicks: number[] = [];
  const app = new App(20, 5, {
    view: () => Button("Save", { id: "t:save", onClick: () => clicks.push(1), focused: true }),
  });
  app.pushEvent({ FocusChanged: "t:save" });
  app.step();
  app.pushEvent(keyEvent({ Named: "Enter" }));
  app.step();
  assert.deepEqual(clicks, [1]);
});

test("button onClick fires on Enter after a click moved real focus to it", () => {
  // A click leaves the *backend's* own focus on the button, not just this
  // layer's `_focusedId`, so the Enter that follows resolves to the button's
  // semantic `ButtonActivated` instead of a raw `KeyPressed`. Both routes
  // must reach the same `onClick`.
  const clicks: number[] = [];
  const fallback: unknown[] = [];
  const app = new App(20, 5, {
    view: () => Button("Save", { id: "t:save", onClick: () => clicks.push(1) }),
    onEvent: (event: unknown) => fallback.push(event),
  });

  clickAt(app);
  assert.deepEqual(clicks, [1], "the click itself must fire onClick exactly once");
  assert.ok(
    !fallback.some(
      (event) => typeof event === "object" && event !== null && "ButtonActivated" in event,
    ),
    "a button's own activation must never reach the onEvent escape hatch",
  );

  app.pushEvent(keyEvent({ Named: "Enter" }));
  app.step();
  assert.deepEqual(clicks, [1, 1], "Enter on the clicked (and so really focused) button must fire too");
});

// --- confirm / alert ---------------------------------------------------------

function locateText(app: any, needle: string): [number, number] {
  const lines = app.screen().split("\n");
  for (let row = 0; row < lines.length; row++) {
    const col = lines[row].indexOf(needle);
    if (col !== -1) {
      return [row, col];
    }
  }
  throw new Error(`${JSON.stringify(needle)} not found on screen`);
}

function clickText(app: any, needle: string) {
  const [row, col] = locateText(app, needle);
  clickAt(app, col, row);
}

test("confirm resolves with the id of whichever button is clicked", async () => {
  const app = new App(40, 10, { view: () => TextDisplay([], { id: "t:text" }) });
  const pending = app.confirm("Unsaved changes", "Do you want to save?", [
    { id: "save", label: "Save", is_default: true },
    { id: "discard", label: "Discard" },
    { id: "cancel", label: "Cancel", is_cancel: true },
  ]);
  app.step();
  assert.ok(app.screenContains("Save"), "the dialog must be painted once step() applies the queued action");

  clickText(app, "Discard");
  assert.equal(await pending, "discard");
});

test("confirm resolves the default button on Enter", async () => {
  const app = new App(40, 10, { view: () => TextDisplay([], { id: "t:text" }) });
  const pending = app.confirm("Unsaved changes", "Do you want to save?", [
    { id: "save", label: "Save", is_default: true },
    { id: "cancel", label: "Cancel", is_cancel: true },
  ]);
  app.step();
  app.pushEvent(keyEvent({ Named: "Enter" }));
  app.step();
  assert.equal(await pending, "save");
});

test("confirm resolves the cancel button on Escape", async () => {
  const app = new App(40, 10, { view: () => TextDisplay([], { id: "t:text" }) });
  const pending = app.confirm("Unsaved changes", "Do you want to save?", [
    { id: "save", label: "Save", is_default: true },
    { id: "cancel", label: "Cancel", is_cancel: true },
  ]);
  app.step();
  app.pushEvent(keyEvent({ Named: "Escape" }));
  app.step();
  assert.equal(await pending, "cancel");
});

test("alert resolves with ok (its default button id) from any dismissal route", async () => {
  const app = new App(40, 10, { view: () => TextDisplay([], { id: "t:text" }) });
  const pending = app.alert("Heads up", "Something happened.");
  app.step();
  assert.ok(app.screenContains("OK"));
  app.pushEvent(keyEvent({ Named: "Enter" }));
  app.step();
  assert.equal(await pending, "ok");
});

test("alert's button id/label are overridable", async () => {
  const app = new App(40, 10, { view: () => TextDisplay([], { id: "t:text" }) });
  const pending = app.alert("Heads up", "Something happened.", { id: "dismiss", label: "Got it" });
  app.step();
  assert.ok(app.screenContains("Got it"));
  clickText(app, "Got it");
  assert.equal(await pending, "dismiss");
});

test("a MessageDialogResolved with no pending confirm/alert falls through to onEvent", () => {
  const seen: unknown[] = [];
  const app = new App(40, 10, {
    view: () => TextDisplay([], { id: "t:text" }),
    onEvent: (event: unknown) => seen.push(event),
  });
  // Opened through the lower-level `actions` escape hatch directly, not
  // through `confirm`/`alert` -- its resolution must not be swallowed.
  app.actions.showOverlay(
    "message_dialog",
    { title: "Title", body: "Body", buttons: [{ id: "ok", label: "OK", is_default: true }] },
    null,
  );
  app.step();
  app.pushEvent(keyEvent({ Named: "Enter" }));
  app.step();
  assert.deepEqual(seen, [{ MessageDialogResolved: "ok" }]);
});

// --- showDialog ---------------------------------------------------------------

test("showDialog delivers a Form field's onChange and a footer Button's onClick", () => {
  // The issue's own two headline shapes in one dialog: a `Form` field's
  // `onChange` fires on every keystroke (across more than one render, so
  // this also covers the content's callbacks surviving `_renderOnce`'s
  // own registry rebuild), and a standalone footer `Button`'s `onClick`
  // fires on a real hit-tested click, exactly as either would in the
  // main tree.
  const changes: string[] = [];
  const clicks: number[] = [];
  const app = new App(40, 20, { view: () => TextDisplay([], { id: "t:text" }) });
  const content = Column([
    Form([TextInputField("Name", "", { id: "f:name", onChange: (v: string) => changes.push(v) })], {
      focusedField: "f:name",
    }),
    Button("Apply", { id: "b:apply", onClick: () => clicks.push(1) }),
  ]);
  app.showDialog(content, { title: "New Connection" });
  app.step();
  assert.ok(app.screenContains("New Connection"));
  assert.ok(app.screenContains("Apply"));

  app.pushKeyEvent("h".charCodeAt(0));
  app.step();
  app.pushKeyEvent("i".charCodeAt(0));
  app.step();
  assert.deepEqual(changes, ["h", "i"]);

  clickText(app, "Apply");
  assert.deepEqual(clicks, [1]);
  // Neither fired `onClose` or closed the dialog -- it has no chrome
  // buttons of its own (`buttons` omitted) and `Apply` is a plain
  // `Button`, not one that resolves it.
  assert.ok(app.screenContains("New Connection"));
});

test("showDialog width/height size the dialog and must come together", () => {
  const dialogRows = (size: { width?: number; height?: number }): string[] => {
    const app = new App(80, 40, { view: () => TextDisplay([], { id: "t:text" }) });
    app.showDialog(Form([TextInputField("Name", "", { id: "f:name" })]), { title: "Sized", ...size });
    app.step();
    assert.ok(app.screenContains("Sized"));
    return app.screen().split("\n").filter((line: string) => line.trim() !== "");
  };

  const fallback = dialogRows({});
  const tall = dialogRows({ width: 50, height: 20 });
  assert.ok(tall.length > fallback.length, `sized ${tall.length} rows vs default ${fallback.length}`);

  const app = new App(80, 40, { view: () => TextDisplay([], { id: "t:text" }) });
  assert.throws(() => app.showDialog(Form([]), { title: "Sized", width: 50 }), RangeError);
  assert.throws(() => app.showDialog(Form([]), { title: "Sized", height: 20 }), RangeError);
});

test("showDialog's chrome button resolves and calls onClose", () => {
  const closed: string[] = [];
  const app = new App(40, 20, { view: () => TextDisplay([], { id: "t:text" }) });
  const content = Form([TextInputField("Name", "", { id: "f:name" })]);
  app.showDialog(content, {
    title: "New Connection",
    buttons: [
      { id: "save", label: "Save", is_default: true },
      { id: "discard", label: "Discard" },
      { id: "cancel", label: "Cancel", is_cancel: true },
    ],
    onClose: (id: string) => closed.push(id),
  });
  app.step();
  assert.ok(app.screenContains("New Connection"));

  clickText(app, "Discard");
  assert.deepEqual(closed, ["discard"]);
  assert.ok(!app.screenContains("New Connection"));
});

test("showDialog's Escape resolves the cancel button", () => {
  const closed: string[] = [];
  const app = new App(20, 10, { view: () => TextDisplay([], { id: "t:text" }) });
  const content = Form([TextInputField("Name", "", { id: "f:name" })]);
  app.showDialog(content, {
    title: "New Connection",
    buttons: [
      { id: "save", label: "Save", is_default: true },
      { id: "cancel", label: "Cancel", is_cancel: true },
    ],
    onClose: (id: string) => closed.push(id),
  });
  app.step();

  app.pushEvent(keyEvent({ Named: "Escape" }));
  app.step();
  assert.deepEqual(closed, ["cancel"]);
  assert.ok(!app.screenContains("New Connection"));
});

test("closeDialog closes without calling onClose", () => {
  const closed: string[] = [];
  const app = new App(40, 20, {
    view: () => TextDisplay([], { id: "t:text" }),
  });
  const content = Column([
    Form([TextInputField("Name", "", { id: "f:name" })]),
    Button("Cancel", { id: "b:cancel", onClick: () => app.closeDialog() }),
  ]);
  app.showDialog(content, { title: "New Connection", onClose: (id: string) => closed.push(id) });
  app.step();
  assert.ok(app.screenContains("New Connection"));

  clickText(app, "Cancel");
  assert.deepEqual(closed, []);
  assert.ok(!app.screenContains("New Connection"));
});

test("showDialog opened from inside a Button onClick", () => {
  // `showDialog` is safe to call from inside a dispatched callback, the
  // same reentrancy concern `confirm`'s own equivalent test covers.
  const app = new App(40, 20, {
    view: () =>
      Button("New", {
        id: "t:new",
        onClick: () => app.showDialog(Form([TextInputField("Name", "", { id: "f:name" })]), {
          title: "New Connection",
        }),
      }),
  });
  clickAt(app);
  assert.ok(app.screenContains("New Connection"));
});

class ValidatedName extends Component {
  // A dialog's own content: a validation line derived from this
  // component's current state, which only `TextInputField`'s `onChange`
  // ever mutates -- re-evaluated by `App._renderOnce`'s dialog-content
  // branch on every render, which also pushes the resulting wire onto
  // what the overlay actually paints (`setLayoutDialogContent`), not
  // just into the callback registry.
  initialState() {
    return { name: "" };
  }
  view(state: Record<string, unknown>) {
    const rows = [
      Form(
        [
          TextInputField("Name", state.name as string, {
            id: "f:name",
            onChange: (value: string) => {
              state.name = value;
            },
          }),
        ],
        { focusedField: "f:name" },
      ),
    ];
    if (!state.name) {
      rows.push(Text("Name is required", { id: "t:error" }));
    }
    return Column(rows);
  }
}

test("showDialog content repaints live as app state changes", () => {
  // The painted overlay, not just the callback registry, must track a
  // later render's content: a validation line the dialog itself derives
  // from a field's current value has to disappear from the screen the
  // moment that field's onChange fires, with the dialog never closed and
  // reopened.
  const app = new App(40, 20, { view: () => TextDisplay([], { id: "t:text" }) });
  app.showDialog(new ValidatedName(), { title: "New Connection" });
  app.step();
  assert.ok(app.screenContains("Name is required"));

  app.pushKeyEvent("h".charCodeAt(0));
  app.step();
  assert.ok(!app.screenContains("Name is required"));
});

function confirmOverForm(closed: string[]): { app: any; pending: Promise<string> } {
  const app = new App(40, 20, { view: () => TextDisplay([], { id: "t:text" }) });
  app.showDialog(Form([TextInputField("Name", "", { id: "f:name" })]), {
    title: "New Connection",
    buttons: [{ id: "close", label: "Close", is_cancel: true }],
    onClose: (id: string) => closed.push(id),
  });
  app.step();
  assert.ok(app.screenContains("New Connection"));

  const pending = app.confirm("Unsaved changes", "Do you want to save?", [
    { id: "save", label: "Save", is_default: true },
    { id: "discard", label: "Discard" },
    { id: "cancel", label: "Cancel", is_cancel: true },
  ]);
  app.step();
  assert.ok(app.screenContains("Discard"));
  return { app, pending };
}

test("confirm stacks over showDialog and answering it returns to the dialog", async () => {
  const closed: string[] = [];
  const { app, pending } = confirmOverForm(closed);
  assert.ok(!app.screenContains("New Connection"));

  clickText(app, "Discard");
  assert.equal(await pending, "discard");
  assert.deepEqual(closed, []);
  app.step();
  assert.ok(app.screenContains("New Connection"));
  assert.ok(!app.screenContains("Discard"));

  // The dialog beneath is live again: its own button still reports.
  clickText(app, "Close");
  app.step();
  assert.deepEqual(closed, ["close"]);
  assert.ok(!app.screenContains("New Connection"));
});

test("closeDialog under a stacked confirm closes only the dialog", async () => {
  const closed: string[] = [];
  const { app, pending } = confirmOverForm(closed);

  app.closeDialog();
  app.step();
  assert.ok(app.screenContains("Discard"));

  clickText(app, "Discard");
  assert.equal(await pending, "discard");
  app.step();
  assert.deepEqual(closed, []);
  assert.ok(!app.screenContains("New Connection"));
});

// --- showPopover ---------------------------------------------------------------

const POPOVER_ANCHOR = { rect: { x: 0, y: 0, width: 1, height: 1 }, preferred: "Bottom", margin: 0 };

test("showPopover paints a TextField and a List with no dialog chrome; typing fires onChange; a later render repaints changed content", () => {
  const changes: string[] = [];
  const app = new App(40, 20, { view: () => TextDisplay([], { id: "t:text" }) });
  const content = Column([
    TextField("", { id: "f:query", hasFocus: true, onChange: (v: string) => changes.push(v) }),
    List([{ text: { spans: [{ text: "apple", fg: null, bg: null }] } }], { id: "l:results" }),
  ]);
  app.showPopover(content, { anchor: POPOVER_ANCHOR, width: 30, height: 8 });
  app.step();
  assert.ok(app.screenContains("apple"));
  // No dialog chrome at all: `showDialog`'s own `title`/`buttons` keys
  // don't exist on `PopoverOptions`, so there is nothing resembling a
  // title bar or a button row to assert the absence of beyond this.
  assert.ok(!app.screenContains("OK"));
  assert.ok(!app.screenContains("Cancel"));

  app.pushKeyEvent("x".charCodeAt(0));
  app.step();
  assert.deepEqual(changes, ["x"]);

  // A later render repaints changed content -- not just a static snapshot
  // taken at `showPopover`'s own call.
  app.pushKeyEvent("y".charCodeAt(0));
  app.step();
  assert.deepEqual(changes, ["x", "y"]);
});

test("showPopover's Escape closes it and fires onClose, once nothing in its content claims it first", () => {
  const closed: number[] = [];
  const app = new App(40, 20, { view: () => TextDisplay([], { id: "t:text" }) });
  const content = Column([
    TextField("", { id: "f:query", hasFocus: true }),
    List([{ text: { spans: [{ text: "apple", fg: null, bg: null }] } }], { id: "l:results" }),
  ]);
  app.showPopover(content, {
    anchor: POPOVER_ANCHOR,
    width: 30,
    height: 8,
    onClose: () => closed.push(1),
  });
  app.step();
  assert.ok(app.screenContains("apple"));

  app.pushEvent(keyEvent({ Named: "Escape" }));
  app.step();
  assert.deepEqual(closed, [1]);
  assert.ok(!app.screenContains("apple"));
});

test("closePopover closes without calling onClose", () => {
  const closed: number[] = [];
  const app = new App(40, 20, { view: () => TextDisplay([], { id: "t:text" }) });
  const content = List([{ text: { spans: [{ text: "apple", fg: null, bg: null }] } }], { id: "l:results" });
  app.showPopover(content, {
    anchor: POPOVER_ANCHOR,
    width: 30,
    height: 8,
    onClose: () => closed.push(1),
  });
  app.step();
  assert.ok(app.screenContains("apple"));

  app.closePopover();
  app.step();
  assert.deepEqual(closed, []);
  assert.ok(!app.screenContains("apple"));
});

test("a PopoverDismissed with no open showPopover falls through to onEvent", () => {
  const fallback: unknown[] = [];
  const app = new App(40, 20, {
    view: () => TextDisplay([], { id: "t:text" }),
    onEvent: (event: unknown) => fallback.push(event),
  });
  app.pushEvent({ PopoverDismissed: "popover:raw" });
  app.step();
  assert.deepEqual(fallback, [{ PopoverDismissed: "popover:raw" }]);
});

test("an unmatched event falls through to onEvent", () => {
  const seen: unknown[] = [];
  const { keyName } = require("@quadraui/node/app");
  const app = new App(20, 5, {
    view: () => TextDisplay([], { id: "t:text" }),
    onEvent: (event: unknown) => seen.push(event),
  });
  app.pushEvent(keyEvent({ Named: "Down" }));
  app.step();
  assert.equal(seen.length, 1);
  assert.equal(keyName(seen[0]), "Down");
});

// --- strict / onUnknownKey ----------------------------------------------------

test("strict:true raises on a typo'd optional key in view()'s own tree", () => {
  const { UnknownKeyError } = require("@quadraui/node");
  // `App`'s constructor already forces one real render (see its own doc),
  // so the typo is caught there, not on a later `step()`.
  assert.throws(
    () =>
      new App(20, 5, {
        strict: true,
        // "focussed" is a typo for "focused_index" on a tabs descriptor.
        view: () => ({ tabs: { id: "frm", tabs: [], focussed: 0 } }),
      }),
    (err: unknown) => {
      assert.ok(err instanceof UnknownKeyError);
      assert.match((err as Error).message, /focussed/);
      return true;
    },
  );
});

test("onUnknownKey reports a typo'd optional key once, without strict", () => {
  const calls: Array<{ key: string; path: string }> = [];
  const app = new App(20, 5, {
    onUnknownKey: (info) => calls.push(info),
    view: () => ({ tabs: { id: "frm", tabs: [], focussed: 0 } }),
  });
  app.step();
  app.step();
  assert.deepEqual(calls, [{ key: "focussed", path: "render › tabs#frm" }]);
});

// --- components --------------------------------------------------------------

class Counter extends Component {
  initialState() {
    return { count: 0 };
  }
  view(state: Record<string, unknown>) {
    return Button(`count=${state.count}`, {
      focused: true,
      onClick: () => {
        state.count = (state.count as number) + 1;
      },
    });
  }
}

function label(app: any): string {
  return app._render().button.label;
}

test("component state survives re-render and a mutation is visible next render", () => {
  const app = new App(20, 5, { view: () => new Counter() });
  assert.equal(label(app), "count=0");

  const buttonId = Object.keys(app._registry)[0];
  app.pushEvent({ FocusChanged: buttonId });
  app.step();

  for (const expected of ["count=1", "count=2", "count=3"]) {
    app.pushEvent(keyEvent({ Named: "Enter" }));
    app.step();
    assert.equal(label(app), expected);
    assert.ok(app.screenContains(expected));
  }
});

test("two components in a list keep independent state by position", () => {
  const app = new App(20, 5, { view: () => Column([new Counter(), new Counter()]) });
  const ids = Object.keys(app._registry).sort();
  assert.equal(ids.length, 2);

  app._registry[ids[0]].on_click();
  app.step();

  const screen = app.screen();
  assert.ok(screen.includes("count=1"));
  assert.ok(screen.includes("count=0"));
});

test("closing and reopening a row does not resurrect the old state", () => {
  let counters = [new Counter(), new Counter()];
  const app = new App(20, 5, { view: () => Column(counters) });
  const ids = Object.keys(app._registry).sort();
  assert.equal(ids.length, 2);

  for (let i = 0; i < 2; i++) {
    app._registry[ids[1]].on_click();
  }
  assert.ok(app.screen().includes("count=2"));
  assert.equal(app._componentStates.size, 2);

  // Render with only position 0 present -- position 1's slot must be
  // pruned, since nothing visited it this render.
  counters = [counters[0]];
  app.screen();
  assert.equal(app._componentStates.size, 1);

  // A brand-new `Counter` rendered back at position 1 starts fresh.
  counters = [counters[0], new Counter()];
  const screen = app.screen();
  assert.ok(!screen.includes("count=2"));
  assert.equal(screen.split("count=0").length - 1, 2);
});

// --- wire_version --------------------------------------------------------

test("rendered tree carries the current wire_version", () => {
  // Every tree this layer renders gets a `"wire_version"` sibling key added
  // automatically (see `runtime.ts`'s `_renderOnce`) -- a plain `Button`
  // tree with no version opinion of its own still decodes and renders, the
  // same way a hand-built wire object carrying the current
  // `runtime.WIRE_VERSION` already does for `QuiApp` directly.
  const runtime = require("@quadraui/node/app/runtime");
  const app = new App(20, 5, { view: () => Button("OK", { onClick: () => {} }) });
  assert.ok(app.screenContains("OK"));
  assert.equal((app._render() as Record<string, unknown>).wire_version, runtime.WIRE_VERSION);
});

test("a raw escape-hatch object that sets its own wire_version wins", () => {
  // A `view()` that returns a raw wire object (the escape hatch `Node`
  // constructors bypass) and already set its own `"wire_version"` is left
  // untouched -- this layer only fills the key in when it's missing.
  const app = new App(20, 5, {
    view: () => ({ wire_version: 1, button: { id: "b", label: "OK" } }),
  });
  assert.equal((app._render() as Record<string, unknown>).wire_version, 1);
});

test("forcing a wire_version newer than this host understands raises", () => {
  // Bumping `runtime.WIRE_VERSION` past what the native extension's own
  // `quadraui_binding_core::WIRE_VERSION` accepts makes the host's version gate
  // reject the next render with `VersionMismatchError`, exactly as it
  // would for a hand-built wire object carrying the same inflated value.
  const runtime = require("@quadraui/node/app/runtime");
  const { VersionMismatchError } = require("@quadraui/node");
  const app = new App(20, 5, { view: () => Button("OK", { onClick: () => {} }) });
  try {
    runtime.WIRE_VERSION = 999;
    assert.throws(
      () => app.screen(),
      (err: unknown) => {
        assert.ok(err instanceof VersionMismatchError);
        assert.match((err as Error).message, /wire_version/);
        return true;
      },
    );
  } finally {
    runtime.WIRE_VERSION = 1;
  }
});

// --- onTick / tickInterval --------------------------------------------------

test("onTick fires once per real tick interval, not once per step", () => {
  // A rapid burst of real `step()` calls with no event queued -- each one
  // reaching `AppLogic::tick` -- only runs `onTick` once: the throttle
  // holds even though nothing advanced the virtual clock, since the real
  // wall clock has not moved far enough between calls to be `tickInterval`
  // apart either.
  let calls = 0;
  const app = new App(20, 5, { view: () => Text("hi"), onTick: () => { calls += 1; }, tickInterval: 10.0 });
  // A no-op waker, so the 10s wake `_tick` arms is never a real timer
  // thread outliving the test.
  (app as unknown as { _quitWaker: { postAfter(delayMs: number, value: unknown): void } })._quitWaker = {
    postAfter() {},
  };
  for (let i = 0; i < 5; i += 1) {
    app.step();
  }
  assert.equal(calls, 1);
});

test("_tick arms a precise wake through the waker, not just the idle poll", () => {
  // `_tick` schedules a `TICK_WAKE` via `_quitWaker.postAfter` for the next
  // due boundary every time it actually runs `onTick` -- the Node-level
  // stand-in for `Reaction::RedrawAfter`/`Backend::requestFrameIn` (neither
  // reachable from here) that lets a live `runTui()`/`runNative()` session
  // honour a sub-250ms `tickInterval` instead of being rounded up to
  // `AppLogic::tick`'s own idle-poll ceiling. Replaces the app's own waker
  // with a recorder rather than exercising a real live session, since
  // nothing here needs the wake to actually be observed -- only that it
  // was asked for, with the right delay.
  const runtime = require("@quadraui/node/app/runtime");
  const app = new App(20, 5, { view: () => Text("hi"), onTick: () => {}, tickInterval: 0.1 });

  const scheduled: Array<[number, unknown]> = [];
  (app as unknown as { _quitWaker: { postAfter(delayMs: number, value: unknown): void } })._quitWaker = {
    postAfter(delayMs: number, value: unknown) {
      scheduled.push([delayMs, value]);
    },
  };
  app.step();
  assert.deepEqual(scheduled, [[100, runtime.TICK_WAKE]]);

  // A second step before the real clock has moved `tickInterval` forward
  // finds `onTick` not due yet -- and a wake already outstanding, so it
  // schedules nothing further.
  app.step();
  assert.deepEqual(scheduled, [[100, runtime.TICK_WAKE]]);
});

test("onTick with no registered handler never runs", () => {
  // `tickInterval` with no `onTick` is a no-op: nothing is registered with
  // the underlying `QuiApp` at all, so a step costs nothing extra.
  const app = new App(20, 5, { view: () => Text("hi"), tickInterval: 0.01 });
  assert.equal(app.step(), true);
});

test("Harness.tick fires onTick exactly n times with no real sleep", () => {
  // `Harness.tick(n)` advances a virtual clock by `n` whole
  // `tickInterval`s and steps once per advance, so `onTick` runs exactly
  // `n` times -- the deterministic way a toast's countdown/an export's
  // progress bar/a spinner's frame is tested.
  const { harness } = require("@quadraui/node/testing");
  const state = { n: 0 };
  const app = new App(20, 5, {
    view: () => Text(`n=${state.n}`),
    onTick: () => { state.n += 1; },
    tickInterval: 0.1,
  });
  const h = harness(app);
  assert.equal(state.n, 0);
  h.tick(3);
  assert.equal(state.n, 3);
  h.assertText("n=3");
});

test("Harness.tick throws without a registered onTick", () => {
  // `Harness.tick` needs a tick throttle to advance; an `App` built with
  // no `onTick` has none, so this throws rather than silently stepping
  // with nothing to fire.
  const { harness } = require("@quadraui/node/testing");
  const app = new App(20, 5, { view: () => Text("hi") });
  const h = harness(app);
  assert.throws(() => h.tick(1), /onTick/);
});

test("onTick can quit the app", () => {
  // `quit()` called from inside `onTick` ends the run, the same as from
  // any other node callback -- `onTick`'s own return value is ignored.
  const { harness } = require("@quadraui/node/testing");
  const state = { n: 0 };
  let app: InstanceType<typeof App>;
  app = new App(20, 5, {
    view: () => Text(`n=${state.n}`),
    onTick: () => {
      state.n += 1;
      if (state.n >= 2) {
        app.quit();
      }
    },
    tickInterval: 0.1,
  });
  const h = harness(app);
  const running = h.tick(5);
  assert.equal(running, false);
  assert.equal(state.n, 2);
});

test("a Promise-returning onTick is scheduled and mutates before drain returns", async () => {
  // An `onTick` that returns a `Promise` runs through the same scheduling
  // `_invokeCallback` gives any other node callback: its mutation is
  // visible once `drain()` returns, not necessarily by the time `step()`
  // that triggered it does.
  const state = { n: 0 };
  const app = new App(20, 5, {
    view: () => Text(`n=${state.n}`),
    onTick: async () => {
      await Promise.resolve();
      state.n += 1;
    },
    tickInterval: 0.05,
  });
  app.setTestClockMs(1000);
  app.step();
  assert.equal(await app.drain(), true);
  assert.equal(state.n, 1);
});
