import { app, BrowserWindow, Menu } from "electron";
import * as path from "path";
import { buildAppMenu } from "./menu";

/**
 * Single-window Electron main process. No real IPC/backend logic lives
 * here: the window just loads the static renderer bundle, and the
 * native menu (see `menu.ts`) forwards a handful of mocked commands to
 * it over one IPC channel.
 */
let mainWindow: BrowserWindow | null = null;

function createWindow(): void {
  mainWindow = new BrowserWindow({
    width: 1360,
    height: 860,
    minWidth: 860,
    minHeight: 560,
    backgroundColor: "#1f1f1f",
    title: "quadraui SQL — Electron Reference",
    webPreferences: {
      preload: path.join(__dirname, "preload.js"),
      contextIsolation: true,
      nodeIntegration: false,
      sandbox: true,
    },
    show: false,
  });

  mainWindow.once("ready-to-show", () => {
    mainWindow?.show();
  });

  mainWindow.loadFile(path.join(__dirname, "..", "renderer", "index.html"));

  mainWindow.on("closed", () => {
    mainWindow = null;
  });
}

app.whenReady().then(() => {
  Menu.setApplicationMenu(buildAppMenu(() => mainWindow));
  createWindow();

  app.on("activate", () => {
    if (BrowserWindow.getAllWindows().length === 0) createWindow();
  });
});

app.on("window-all-closed", () => {
  if (process.platform !== "darwin") app.quit();
});
