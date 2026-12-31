// A TypeScript consumer of `@quadraui/node/app`, type-checked by
// `../package_exports.test.ts` under `tsc --strict --module node16`. The
// `@ts-expect-error` lines fail the check if `App` or `Button` ever lose
// their declared types (an `any` accepts every call, so the expected error
// would go missing).
import { App, Button, Tab, progress } from "@quadraui/node/app";
import type { Renderable, ShellOptions, TabSpec } from "@quadraui/node/app";
import { harness } from "@quadraui/node/testing";
import { QuadrauiError } from "@quadraui/node";

let clicks = 0;
const view = (): Renderable => Button("Go", { id: "go", onClick: () => clicks++ });
const app = new App(20, 3, { view });
const h = harness(app);
h.clickText("Go");
const count: number = clicks;
const isError: boolean = new QuadrauiError("x") instanceof Error;

// @ts-expect-error -- `App` takes (width, height, options).
new App("wide", 3, { view });
// @ts-expect-error -- `Button`'s label is a string.
Button(42);

// `Tab` returns a typed `TabSpec`, importable alongside `App`/`Button`
// rather than only inferable from `Tabs`'s own parameter type.
const tab: TabSpec = Tab(Button("One"), { title: "One" });
const tabTitle: string = tab.title;

// `ShellOptions.config` is `ShellConfigDescriptor`, not an arbitrary record,
// so a typo'd field is a compile error rather than a runtime one.
const shellOptions: ShellOptions = { config: { title: "Demo" } };
// @ts-expect-error -- `panels` is misspelt; `ShellConfigDescriptor` has no `panel` field.
const badShellOptions: ShellOptions = { config: { panel: [] } };

// `progress` is importable from `@quadraui/node/app` itself, not only the
// deep `@quadraui/node/app/runtime` path.
const waker = app.qui.waker();
const report: (value: number) => void = progress<number>(waker, (value) => value);

export { count, isError, tabTitle, shellOptions, badShellOptions, report };
