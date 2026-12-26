import { app, BrowserWindow, Menu, MenuItemConstructorOptions, dialog } from "electron";

/** Native Electron application menu (File/Edit/View/Query/Help) — a
 * real `Menu`/`MenuItem` tree, not a DOM-drawn menu bar. Every custom
 * item sends a `menu:command` IPC message the renderer already listens
 * for (see `preload.ts`); there is no file system or network access
 * behind any of them — this app has no real backend. */
export function buildAppMenu(getFocusedWindow: () => BrowserWindow | null): Menu {
  const send = (command: string) => {
    getFocusedWindow()?.webContents.send("menu:command", command);
  };

  const isMac = process.platform === "darwin";

  const template: MenuItemConstructorOptions[] = [
    ...(isMac
      ? [
          {
            label: app.getName(),
            submenu: [
              { role: "about" as const },
              { type: "separator" as const },
              { role: "services" as const },
              { type: "separator" as const },
              { role: "hide" as const },
              { role: "hideOthers" as const },
              { role: "unhide" as const },
              { type: "separator" as const },
              { role: "quit" as const },
            ],
          },
        ]
      : []),
    {
      label: "File",
      submenu: [
        { label: "New Query", accelerator: "CmdOrCtrl+T", click: () => send("new-query") },
        { label: "Save Query", accelerator: "CmdOrCtrl+S", click: () => send("save") },
        { type: "separator" },
        { label: "Close Tab", accelerator: "CmdOrCtrl+W", click: () => send("close-tab") },
        ...(isMac ? [] : [{ type: "separator" } as MenuItemConstructorOptions, { role: "quit" as const }]),
      ],
    },
    {
      label: "Edit",
      submenu: [
        { role: "undo" },
        { role: "redo" },
        { type: "separator" },
        { role: "cut" },
        { role: "copy" },
        { role: "paste" },
        { role: "selectAll" },
      ],
    },
    {
      label: "View",
      submenu: [
        { label: "Toggle Sidebar", accelerator: "CmdOrCtrl+B", click: () => send("toggle-sidebar") },
        { label: "Toggle Output Panel", accelerator: "CmdOrCtrl+J", click: () => send("toggle-output") },
        { label: "Toggle AI Assistant", accelerator: "CmdOrCtrl+Shift+A", click: () => send("toggle-ai") },
        { label: "Open Terminal", click: () => send("open-terminal") },
        { type: "separator" },
        { role: "reload" },
        { role: "toggleDevTools" },
        { type: "separator" },
        { role: "togglefullscreen" },
      ],
    },
    {
      label: "Query",
      submenu: [
        { label: "Run Query", accelerator: "CmdOrCtrl+Enter", click: () => send("run-query") },
        { label: "Format SQL", accelerator: "CmdOrCtrl+Shift+F", click: () => send("format-sql") },
        { type: "separator" },
        { label: "New Connection…", accelerator: "CmdOrCtrl+N", click: () => send("new-connection") },
        { type: "separator" },
        { label: "Command Palette…", accelerator: "CmdOrCtrl+K", click: () => send("command-palette") },
      ],
    },
    {
      label: "Help",
      submenu: [
        {
          label: "Documentation",
          click: () => send("documentation"),
        },
        {
          label: "About quadraui Electron Reference",
          click: () => {
            dialog.showMessageBox({
              type: "info",
              title: "About",
              message: "Electron Reference",
              detail:
                "A pure visual/interaction reference for a Beekeeper-Studio-style SQL client.\nAll data is mocked — no real backend or network access.",
            });
          },
        },
      ],
    },
  ];

  return Menu.buildFromTemplate(template);
}
