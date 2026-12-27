import { contextBridge, ipcRenderer } from "electron";

/**
 * Minimal preload: `contextIsolation: true`, no Node integration exposed
 * to the page. The only bridge this app needs is a one-way channel for
 * the native application menu (File/Edit/View/Query/Help, built in
 * `menu.ts`) to tell the renderer which mocked command was chosen —
 * there is no real backend or file-system access behind it.
 */
contextBridge.exposeInMainWorld("api", {
  onMenuCommand: (callback: (command: string) => void) => {
    ipcRenderer.on("menu:command", (_event, command: string) => callback(command));
  },
});
