import "./popover.css";
import { icon } from "../icons";

/** A small rich-content hover popover — CSS-only show/hide (`:hover` /
 * `:focus-within`) around an arbitrary trigger element, as opposed to a
 * native `title` tooltip. Used for the AI panel's suggested-query chips,
 * where the hover content is a title + body, not a line of plain text. */
export interface PopoverOptions {
  trigger: HTMLElement;
  title: string;
  body: string;
  iconName?: Parameters<typeof icon>[0];
}

export function buildPopover(opts: PopoverOptions): HTMLElement {
  const anchor = document.createElement("span");
  anchor.className = "popover-anchor";
  anchor.tabIndex = 0;

  opts.trigger.classList.add("popover-anchor__trigger");
  anchor.appendChild(opts.trigger);

  const bubble = document.createElement("div");
  bubble.className = "popover-bubble";
  bubble.innerHTML = `
    <div class="popover-bubble__title">${opts.iconName ? icon(opts.iconName, "svg-icon svg-icon--sm") : ""}${escapeHtml(opts.title)}</div>
    <div class="popover-bubble__body">${opts.body}</div>
  `;
  anchor.appendChild(bubble);

  return anchor;
}

function escapeHtml(s: string): string {
  const div = document.createElement("div");
  div.textContent = s;
  return div.innerHTML;
}
