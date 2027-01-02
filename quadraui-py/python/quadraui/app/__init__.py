"""A thin app layer over `quadraui.QuiApp`'s render/handle seam: typed
*nodes* instead of raw wire dicts, *callbacks* on those nodes instead of
one app-wide event switch, and *components* that bundle a node tree with
its own local state. Builds on `QuiApp`'s MVU discipline (state -> view ->
update, via `render`/`handle`) rather than replacing it -- this is not
MVVM: nothing here binds a value two ways, and nothing here hides which
direction data flows. #2331's TypeScript app layer mirrors every concept
below one for one.

**Nodes.** `Split`, `Column`, `Tree`, `Table`, `Button`, and friends
(`quadraui.app.nodes`) are small functions that build a `Node` -- the same
information a raw `{"tree": {...}}` wire dict carries, plus whichever
`on_*` callbacks that element's constructor accepts. A `view()` returns a
tree of these (mixed freely with raw wire dicts, `None`, and lists, for
escaping to the lower-level API wherever convenient); `App` walks it once
per render into the wire shape `QuiApp` already expects. Every id-bearing
constructor's `id=` is optional (`Column`/`Row` have no `id` at all --
there's nothing on the wire to address): a node whose caller didn't give
it an explicit `id=` gets a stable one derived from its position in the
tree -- stable, that is, as long as the tree's own shape (sibling count,
slot names) doesn't change between renders, the same assumption a bare
list index relies on anywhere else. `Toolbar` is the one exception --
see its own docstring for why it falls back to a weaker, call-order-based
default instead.

**Layout.** `Column`/`Row` share their space equally between children
unless a child says otherwise: every node constructor except `Slider`
(whose `min`/`max` are its value range) takes `size=` (an `int` fixed size
in portable pixels, where a TUI cell is 8x16, `"30%"`, `"2fr"` or
`"content"`) and `min=`/`max=` in the same pixels. `Text("...")` is a
one-line label sized to its content.

**Quitting.** `App.quit()` ends the run from any callback. `q`/Escape
quit unless the focused widget takes the key (a text field types `q`, a
list keeps it), and Ctrl-C quits unless a focused text field takes it;
`App(quit_keys=False)` turns that off.

**Callbacks.** `Button("Save", on_click=self.save)`, `Tree(rows,
on_select=self.select, on_activate=self.open)` -- each node's own
constructor documents which raw `UiEvent` shape each `on_*` keyword
answers (a tree row click, a double-click, …). `App` rebuilds an
id -> callback registry on every render and dispatches a later event by
looking its own widget id up in whichever registry the render that
preceded it produced; a single `App._handle` does the looking up, so an
app's own code never pattern-matches `UiEvent` by hand for anything a node
callback already covers (one still works, via `on_event=`, for truly
global input like an app-wide keyboard shortcut no single widget owns).

**Components.** Subclass `Component`, override `initial_state()` and
`view(state)`, and use an instance of it as a node anywhere one is
accepted. A fresh instance is typically built every frame, the same way a
`Node` constructor is called every frame -- but its *state* lives in a
dict `App` keys by this component's position in the tree (or its explicit
`key=`) and threads back into every later `view(state)` call unchanged, so
state a callback mutates survives to the component's next render exactly
like a plain app's own instance attributes would.

**Widgets.** Reach for `Component` first -- it covers reusable view +
state built from the nodes already listed above. When a shape truly can't
be composed from them (its own hit regions, its own painting, its own
accessibility), subclass `Widget` (`quadraui.app.widget`) instead: override
`measure`/`paint`, and `on_event`/`a11y` for interaction/accessibility. It
degrades to TUI the same way every other primitive does, through the same
`DrawOp`/`CanvasRegion` display-list vocabulary a plain `Canvas` descriptor
already paints through. See `quadraui-py/examples/rating.py` for a worked
example.

**Redraw.** Nothing here schedules one explicitly, because nothing needs
to: `QuiApp` already repaints once per `step()` whenever a render callback
is registered (see `QuiApp`'s own module doc), so a callback mutating
app/component state has already made that state visible by the time the
`step()` that ran it returns. There is no `Reaction` value to return and
no manual "mark dirty" call in the common case.

**Hot reload.** `App.enable_hot_reload(module, ...)` re-imports edited
source modules while the app runs and keeps component state, the state on
a bound-method view's own object, and framework widget state; a broken
edit leaves the last good code running and is reported on
`App.reload_error`. `quadraui.app.hot_reload` documents exactly what
survives a reload.

**Testing.** `quadraui.testing.harness(app)` wraps an `App` for a test
that queries by widget id/role/text, synthesises the clicks and keys a
user performs, and asserts on the rendered frame -- without a test ever
spelling out a wire event or a coordinate. See that module's own doc.
"""

from .code_editor import CodeEditor, Document
from .component import Component
from .nodes import (
    Breadcrumbs,
    ToolbarStrip,
    Chart,
    Chat,
    ChatModel,
    Button,
    CellGrid,
    CellGridCheckbox,
    Checkbox,
    Column,
    ComboBox,
    CommandCenter,
    DiffView,
    Form,
    IconGrid,
    Image,
    List,
    Menu,
    MenuBar,
    MenuItem,
    MenuSeparator,
    MsvSection,
    MultiSectionView,
    Node,
    NumberField,
    Palette,
    Password,
    PasswordField,
    Progress,
    RadioField,
    Row,
    Scroll,
    Select,
    SelectField,
    SidebarPanel,
    Slider,
    SliderField,
    Split,
    SplitTree,
    SplitTreeLeaf,
    SplitTreeSplit,
    StatusBar,
    Tab,
    Table,
    TableBody,
    TabBar,
    Tabs,
    Terminal,
    Workspace,
    WorkspaceDoc,
    TextArea,
    TextAreaField,
    Text,
    TextDisplay,
    TextField,
    TextInputField,
    ToggleField,
    Toolbar,
    Tree,
    TreeTable,
)
from .runtime import App, ShellApp, key_name
from .widget import Widget

__all__ = [
    "App",
    "ShellApp",
    "Node",
    "Component",
    "Widget",
    "key_name",
    "Split",
    "Column",
    "Row",
    "SidebarPanel",
    "Scroll",
    "Tab",
    "Tabs",
    "TabBar",
    "SplitTree",
    "SplitTreeLeaf",
    "SplitTreeSplit",
    "Breadcrumbs",
    "ToolbarStrip",
    "Chat",
    "ChatModel",
    "Tree",
    "Table",
    "TableBody",
    "MsvSection",
    "MultiSectionView",
    "TreeTable",
    "CellGrid",
    "CellGridCheckbox",
    "List",
    "IconGrid",
    "StatusBar",
    "TextDisplay",
    "Text",
    "Button",
    "Toolbar",
    "MenuBar",
    "Menu",
    "MenuItem",
    "MenuSeparator",
    "Form",
    "ToggleField",
    "TextInputField",
    "SliderField",
    "PasswordField",
    "TextAreaField",
    "SelectField",
    "RadioField",
    "NumberField",
    "Checkbox",
    "Slider",
    "Select",
    "ComboBox",
    "Password",
    "TextArea",
    "TextField",
    "Image",
    "CodeEditor",
    "Document",
    "CommandCenter",
    "Palette",
    "Terminal",
    "Chart",
    "DiffView",
    "Progress",
    "Workspace",
    "WorkspaceDoc",
]
