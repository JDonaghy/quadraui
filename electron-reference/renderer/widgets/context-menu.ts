import "./context-menu.css";
import { icon } from "../icons";

/** A minimal right-click menu: a positioned list of items that
 * dismisses on outside click or Escape. Stands in for quadraui's
 * `ContextMenu` primitive. Used from the sidebar's table rows
 * ("Compare schema..."); any other widget needing a right-click menu
 * reuses this instead of growing its own. */
export interface ContextMenuItem {
  id: string;
  label: string;
  iconName?: Parameters<typeof icon>[0];
  onSelect: () => void;
}

export function showContextMenu(x: number, y: number, items: ContextMenuItem[]): void {
  document.querySelectorAll(".context-menu").forEach((el) => el.remove());

  const menu = document.createElement("div");
  menu.className = "context-menu";
  menu.style.left = `${x}px`;
  menu.style.top = `${y}px`;

  for (const item of items) {
    const row = document.createElement("div");
    row.className = "context-menu__item";
    row.innerHTML = `${item.iconName ? icon(item.iconName, "svg-icon svg-icon--sm") : ""}<span>${escapeHtml(item.label)}</span>`;
    row.addEventListener("click", () => {
      close();
      item.onSelect();
    });
    menu.appendChild(row);
  }

  document.body.appendChild(menu);

  // Keep the menu on-screen if it was opened near the window edge.
  const rect = menu.getBoundingClientRect();
  if (rect.right > window.innerWidth) menu.style.left = `${Math.max(4, window.innerWidth - rect.width - 4)}px`;
  if (rect.bottom > window.innerHeight) menu.style.top = `${Math.max(4, window.innerHeight - rect.height - 4)}px`;

  function close() {
    document.removeEventListener("mousedown", onOutside);
    document.removeEventListener("keydown", onKey);
    menu.remove();
  }
  function onOutside(e: MouseEvent) {
    if (!menu.contains(e.target as Node)) close();
  }
  function onKey(e: KeyboardEvent) {
    if (e.key === "Escape") close();
  }
  // Deferred so the mousedown that opened this menu (contextmenu's
  // companion event) doesn't immediately close it again.
  setTimeout(() => {
    document.addEventListener("mousedown", onOutside);
    document.addEventListener("keydown", onKey);
  }, 0);
}

function escapeHtml(s: string): string {
  const div = document.createElement("div");
  div.textContent = s;
  return div.innerHTML;
}
