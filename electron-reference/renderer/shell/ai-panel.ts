import "./ai-panel.css";
import { icon } from "../icons";
import { renderMarkdown } from "../widgets/markdown";
import { buildPopover } from "../widgets/popover";
import type { AiMessage, AiChip } from "../mock/ai-chat";

export interface AiPanelOptions {
  messages: AiMessage[];
  pending: boolean;
  draft: string;
  onDraftChange: (value: string) => void;
  onSend: () => void;
  onChipSelect: (chip: AiChip) => void;
}

/** The docked AI assistant panel: a scrollable chat transcript (user
 * messages right-aligned, assistant left-aligned, both with a small
 * avatar), markdown-rendered assistant replies, and a composer at the
 * bottom. Stands in for quadraui's `ChatPanel` compose primitive. */
export class AiPanel {
  readonly el: HTMLElement;
  private opts: AiPanelOptions;
  private messagesEl: HTMLElement;
  private inputEl: HTMLTextAreaElement;
  private sendBtn: HTMLButtonElement;

  constructor(opts: AiPanelOptions) {
    this.opts = opts;
    this.el = document.createElement("div");
    this.el.className = "ai-panel";

    const title = document.createElement("div");
    title.className = "ai-panel__title";
    title.innerHTML = `${icon("sparkle", "svg-icon svg-icon--sm")}<span>AI ASSISTANT</span>`;
    this.el.appendChild(title);

    this.messagesEl = document.createElement("div");
    this.messagesEl.className = "ai-panel__messages";
    this.el.appendChild(this.messagesEl);

    const composer = document.createElement("div");
    composer.className = "ai-panel__composer";

    this.inputEl = document.createElement("textarea");
    this.inputEl.className = "ai-panel__input";
    this.inputEl.placeholder = "Ask about this schema or query...";
    this.inputEl.rows = 1;
    this.inputEl.addEventListener("input", () => this.opts.onDraftChange(this.inputEl.value));
    this.inputEl.addEventListener("keydown", (e) => {
      if (e.key === "Enter" && !e.shiftKey) {
        e.preventDefault();
        this.opts.onSend();
      }
    });
    composer.appendChild(this.inputEl);

    this.sendBtn = document.createElement("button");
    this.sendBtn.type = "button";
    this.sendBtn.className = "ai-panel__send";
    this.sendBtn.title = "Send";
    this.sendBtn.innerHTML = icon("send", "svg-icon svg-icon--sm");
    this.sendBtn.addEventListener("click", () => this.opts.onSend());
    composer.appendChild(this.sendBtn);

    this.el.appendChild(composer);

    this.render();
  }

  update(opts: Partial<AiPanelOptions>) {
    // Only force the textarea's value when it disagrees with the
    // incoming draft — not merely whenever the draft changed — so a
    // same-value round-trip from this panel's own `input` listener
    // doesn't reset the caret to the end while the user is typing.
    const needsSync = opts.draft !== undefined && opts.draft !== this.inputEl.value;
    this.opts = { ...this.opts, ...opts };
    if (needsSync) this.inputEl.value = this.opts.draft;
    this.render();
  }

  focusInput() {
    this.inputEl.focus();
  }

  private render() {
    const wasScrolledToBottom =
      this.messagesEl.scrollHeight - this.messagesEl.scrollTop - this.messagesEl.clientHeight < 24;

    this.messagesEl.innerHTML = "";
    for (const msg of this.opts.messages) {
      this.messagesEl.appendChild(this.buildMessage(msg));
    }
    if (this.opts.pending) {
      const typingRow = document.createElement("div");
      typingRow.className = "ai-message ai-message--assistant";
      typingRow.innerHTML = `
        <div class="ai-message__avatar">${icon("bot", "svg-icon svg-icon--sm")}</div>
        <div class="ai-message__bubble"><div class="ai-panel__typing"><span></span><span></span><span></span></div></div>
      `;
      this.messagesEl.appendChild(typingRow);
    }

    if (wasScrolledToBottom) this.messagesEl.scrollTop = this.messagesEl.scrollHeight;

    this.sendBtn.disabled = this.opts.draft.trim().length === 0 || this.opts.pending;
  }

  private buildMessage(msg: AiMessage): HTMLElement {
    const row = document.createElement("div");
    row.className = `ai-message ai-message--${msg.role}`;

    const avatar = document.createElement("div");
    avatar.className = "ai-message__avatar";
    avatar.innerHTML = icon(msg.role === "assistant" ? "bot" : "user", "svg-icon svg-icon--sm");
    row.appendChild(avatar);

    const bubble = document.createElement("div");
    bubble.className = "ai-message__bubble";
    bubble.innerHTML = renderMarkdown(msg.markdown);

    if (msg.chips && msg.chips.length > 0) {
      const chipsRow = document.createElement("div");
      chipsRow.className = "ai-panel__chips";
      for (const chip of msg.chips) {
        const chipBtn = document.createElement("button");
        chipBtn.type = "button";
        chipBtn.className = "ai-chip";
        chipBtn.textContent = chip.label;
        chipBtn.addEventListener("click", () => this.opts.onChipSelect(chip));
        chipsRow.appendChild(
          buildPopover({ trigger: chipBtn, title: chip.title, body: chip.body, iconName: "sparkle" }),
        );
      }
      bubble.appendChild(chipsRow);
    }

    row.appendChild(bubble);
    return row;
  }
}
