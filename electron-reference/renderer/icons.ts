/**
 * Inline SVG glyphs shared across shell chrome and widgets. Kept as plain
 * strings (not a component library) so every consumer can drop one into
 * `innerHTML` without an extra build step — this app has no icon font.
 */

type IconName =
  | "database"
  | "folder"
  | "folder-open"
  | "table"
  | "search"
  | "history"
  | "extensions"
  | "settings-gear"
  | "chevron-left"
  | "chevron-right"
  | "chevron-down"
  | "chevron-right-small"
  | "play"
  | "save"
  | "format"
  | "plug"
  | "close"
  | "dot"
  | "ssl-lock"
  | "command"
  | "plus"
  | "sparkle"
  | "send"
  | "grid"
  | "list"
  | "terminal"
  | "bot"
  | "user"
  | "download"
  | "chevron-up"
  | "minus";

const PATHS: Record<IconName, string> = {
  database:
    '<path d="M8 1C4.7 1 2 1.9 2 3v10c0 1.1 2.7 2 6 2s6-.9 6-2V3c0-1.1-2.7-2-6-2zm0 1.5c2.9 0 4.5.8 4.5 1 0 .2-1.6 1-4.5 1S3.5 3.7 3.5 3.5c0-.2 1.6-1 4.5-1zM3.5 5.4C4.5 5.8 6.1 6 8 6s3.5-.2 4.5-.6v2.2C11.5 7.98 9.9 8.2 8 8.2s-3.5-.22-4.5-.6zm0 3.7c1 .4 2.6.6 4.5.6s3.5-.2 4.5-.6v2.2c-1 .4-2.6.6-4.5.6s-3.5-.2-4.5-.6zm0 3.7c1 .4 2.6.6 4.5.6s3.5-.2 4.5-.6v.7c0 .2-1.6 1-4.5 1s-4.5-.8-4.5-1z"/>',
  folder:
    '<path d="M1.5 3h4.2l1 1.5H14.5c.3 0 .5.2.5.5v8c0 .3-.2.5-.5.5h-13a.5.5 0 0 1-.5-.5V3.5c0-.3.2-.5.5-.5z"/>',
  "folder-open":
    '<path d="M1.5 3h4.2l1 1.5H14c.3 0 .5.2.5.5v1H4.3a1 1 0 0 0-.95.68L1.8 11.9 1.5 13V3z"/><path d="M2.2 13.5l1.6-5a1 1 0 0 1 .95-.7h10.2a.6.6 0 0 1 .57.8l-1.5 4.6a1 1 0 0 1-.95.7H2.75a.6.6 0 0 1-.55-.4z"/>',
  table:
    '<path d="M2 2.5h12a.5.5 0 0 1 .5.5v10a.5.5 0 0 1-.5.5H2a.5.5 0 0 1-.5-.5V3a.5.5 0 0 1 .5-.5zm.5 1v2.5h11V3.5zm0 3.5v2h4v-2zm5 0v2h6v-2zm-5 3v2.5h4V10zm5 0v2.5h6V10z"/>',
  search:
    '<path d="M10.3 9.6a4.3 4.3 0 1 0-.7.7l3.15 3.15.7-.7zM3 6.5a3.5 3.5 0 1 1 7 0 3.5 3.5 0 0 1-7 0z"/>',
  history:
    '<path d="M8 2a6 6 0 1 0 5.66 8H12.2A4.7 4.7 0 1 1 12.7 8h-1.9l3 3 3-3h-1.9A6 6 0 0 0 8 2zm-.6 2.6v3.7l3 1.8.55-.9-2.45-1.45V4.6z"/>',
  extensions:
    '<path d="M6 1.8h2.4v2a1.2 1.2 0 1 0 0 2.2v2H14v3.6a1.2 1.2 0 1 1-2.2 0H10v2.4H6v-2a1.2 1.2 0 1 0 0-2.2v-2H2V4.2h2.2a1.2 1.2 0 1 1 0-2.2H6z"/>',
  "settings-gear":
    '<path d="M9.1 1.5l.3 1.6a5 5 0 0 1 1.5.9l1.6-.5 1 1.7-1.3 1.1c.1.3.1.6.1 1s0 .7-.1 1l1.3 1.1-1 1.7-1.6-.5a5 5 0 0 1-1.5.9l-.3 1.6H6.9l-.3-1.6a5 5 0 0 1-1.5-.9l-1.6.5-1-1.7 1.3-1.1a4.6 4.6 0 0 1 0-2L2.5 6.2l1-1.7 1.6.5a5 5 0 0 1 1.5-.9l.3-1.6zM8 10.3A2.3 2.3 0 1 0 8 5.7a2.3 2.3 0 0 0 0 4.6z"/>',
  "chevron-left":
    '<path d="M10.3 3.3 11.4 4.4 7.8 8l3.6 3.6-1.1 1.1L5.6 8z"/>',
  "chevron-right":
    '<path d="M5.7 3.3 4.6 4.4 8.2 8l-3.6 3.6 1.1 1.1L10.4 8z"/>',
  "chevron-down": '<path d="M3.3 5.7 4.4 4.6 8 8.2l3.6-3.6 1.1 1.1L8 10.4z"/>',
  "chevron-right-small": '<path d="M5.7 3.3 4.6 4.4 8.2 8l-3.6 3.6 1.1 1.1L10.4 8z"/>',
  play: '<path d="M4 2.5v11l10-5.5z"/>',
  save:
    '<path d="M3 2h8l3 3v8a1 1 0 0 1-1 1H3a1 1 0 0 1-1-1V3a1 1 0 0 1 1-1zm1.5 1.5v3h6v-3zM3 8.5v5h10v-5z"/>',
  format:
    '<path d="M2 3h12v1.4H2zm0 3.8h8V8.2H2zm0 3.8h12V12H2zm3.5-3.8v0z"/>',
  plug: '<path d="M5 1.5h1.5V5H5zm4.5 0H11V5H9.5zM4 5h8v3a4 4 0 0 1-3.3 3.94V14.5H7.3v-2.56A4 4 0 0 1 4 8z"/>',
  close: '<path d="M4 4l8 8M12 4l-8 8" stroke="currentColor" stroke-width="1.4" fill="none" stroke-linecap="round"/>',
  dot: '<circle cx="8" cy="8" r="3"/>',
  "ssl-lock":
    '<path d="M4.5 7V5.2a3.5 3.5 0 1 1 7 0V7h.6a.9.9 0 0 1 .9.9v5.2a.9.9 0 0 1-.9.9H3.9a.9.9 0 0 1-.9-.9V7.9a.9.9 0 0 1 .9-.9zM6 7h4V5.2a2 2 0 1 0-4 0z"/>',
  command:
    '<path d="M5.5 2.5a2 2 0 1 0 2 2V6h1V4.5a2 2 0 1 0 2-2 2 2 0 0 0-2 2V6H6V4.5a2 2 0 0 0-2-2zm0 1.3c.4 0 .7.3.7.7V6h-.7a.7.7 0 1 1 0-1.3zm5 0a.7.7 0 1 1 0 1.3h-.7V4.5c0-.4.3-.7.7-.7zM5.5 10a2 2 0 1 0 2 2v-1.5h1V12a2 2 0 1 0 2-2 2 2 0 0 0-2 2v-1.5H6V12a2 2 0 0 0-2-2zm0 1.3c.4 0 .7.3.7.7v.6a.7.7 0 1 1-.7-1.3zm5 0a.7.7 0 1 1-.7 1.3v-.6c0-.4.3-.7.7-.7z"/>',
  plus: '<path d="M7.25 2.5h1.5v5.25H14v1.5H8.75V14.5h-1.5V9.25H2v-1.5h5.25z"/>',
  sparkle:
    '<path d="M6.5 1.5l1 2.8 2.8 1-2.8 1-1 2.8-1-2.8-2.8-1 2.8-1zM12 8.5l.7 1.9L14.6 11l-1.9.7-.7 1.9-.7-1.9-1.9-.7 1.9-.6zM3.2 10l.6 1.6L5.4 12l-1.6.6-.6 1.6-.6-1.6L1 12l1.6-.4z"/>',
  send: '<path d="M2 2.3L14 8 2 13.7l1.9-5.1L9 8l-5.1-.6z"/>',
  grid: '<path d="M2 2h5.2v5.2H2zm6.8 0H14v5.2H8.8zM2 8.8h5.2V14H2zm6.8 0H14V14H8.8z"/>',
  list: '<path d="M2 3h2v2H2zm3.5 0H14v2H5.5zM2 7h2v2H2zm3.5 0H14v2H5.5zM2 11h2v2H2zm3.5 0H14v2H5.5z"/>',
  terminal:
    '<path d="M2 3.5c0-.3.2-.5.5-.5h11c.3 0 .5.2.5.5v9c0 .3-.2.5-.5.5h-11a.5.5 0 0 1-.5-.5zM3.6 6l2.3 2-2.3 2 .8 1 3.1-3-3.1-3zM7.6 10.5h3.8v1.2H7.6z"/>',
  bot: '<path d="M8 1.6a1 1 0 0 1 1 1V4h2.3A1.7 1.7 0 0 1 13 5.7v5.1a1.7 1.7 0 0 1-1.7 1.7H4.7A1.7 1.7 0 0 1 3 10.8V5.7A1.7 1.7 0 0 1 4.7 4H7V2.6a1 1 0 0 1 1-1zm-2.3 5a1 1 0 1 0 0 2 1 1 0 0 0 0-2zm4.6 0a1 1 0 1 0 0 2 1 1 0 0 0 0-2zM5 13.4h6v1H5z"/>',
  user: '<path d="M8 2a3 3 0 1 1 0 6 3 3 0 0 1 0-6zm0 7c3 0 6 1.5 6 4v1H2v-1c0-2.5 3-4 6-4z"/>',
  download: '<path d="M7.25 1.5h1.5v6.4l2-2 1.1 1.1-3.85 3.85-3.85-3.85 1.1-1.1 2 2zM2.5 13h11v1.5h-11z"/>',
  "chevron-up": '<path d="M3.3 10.3 4.4 11.4 8 7.8l3.6 3.6 1.1-1.1L8 5.6z"/>',
  minus: '<path d="M2.5 7.25h11v1.5h-11z"/>',
};

export function icon(name: IconName, className = "svg-icon"): string {
  return `<svg class="${className}" viewBox="0 0 16 16" aria-hidden="true">${PATHS[name]}</svg>`;
}
