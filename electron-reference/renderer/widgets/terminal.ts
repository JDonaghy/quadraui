import "./terminal.css";
import { TERMINAL_WELCOME, fakeResponseFor } from "../mock/terminal";

/** A mock `psql`-style CLI embedded in the bottom panel's Terminal
 * tab: a scrollback of canned prior output plus a live input line.
 * Enter echoes the command and prints a plausible fake response — no
 * real command parsing or process anywhere behind it. Scrollback is
 * kept as the widget's own state, the same way `ComboBox` keeps its
 * open/closed flag locally rather than in `AppState`. */
export class Terminal {
  readonly el: HTMLElement;
  private scrollbackEl: HTMLElement;
  private inputEl: HTMLInputElement;
  private lines: { text: string; isCommand: boolean }[] = [];

  constructor() {
    this.el = document.createElement("div");
    this.el.className = "mock-terminal";

    this.scrollbackEl = document.createElement("div");
    this.scrollbackEl.className = "mock-terminal__scrollback";
    this.el.appendChild(this.scrollbackEl);

    const inputRow = document.createElement("div");
    inputRow.className = "mock-terminal__input-row";
    const prompt = document.createElement("span");
    prompt.className = "mock-terminal__prompt";
    prompt.textContent = "psql=#";
    inputRow.appendChild(prompt);

    this.inputEl = document.createElement("input");
    this.inputEl.type = "text";
    this.inputEl.className = "mock-terminal__input";
    this.inputEl.spellcheck = false;
    this.inputEl.placeholder = "Type a command and press Enter";
    this.inputEl.addEventListener("keydown", (e) => {
      if (e.key === "Enter") {
        e.preventDefault();
        this.runCommand(this.inputEl.value);
        this.inputEl.value = "";
      }
    });
    inputRow.appendChild(this.inputEl);
    this.el.appendChild(inputRow);

    for (const line of TERMINAL_WELCOME) this.lines.push({ text: line, isCommand: false });
    this.renderScrollback();
  }

  focus() {
    this.inputEl.focus();
  }

  private runCommand(command: string) {
    this.lines.push({ text: command, isCommand: true });
    const response = fakeResponseFor(command);
    for (const line of response) this.lines.push({ text: line, isCommand: false });
    if (this.lines.length > 400) this.lines = this.lines.slice(this.lines.length - 400);
    this.renderScrollback();
  }

  private renderScrollback() {
    this.scrollbackEl.innerHTML = "";
    for (const line of this.lines) {
      const row = document.createElement("div");
      row.className = `mock-terminal__line ${line.isCommand ? "mock-terminal__line--command" : ""}`;
      row.textContent = line.text;
      this.scrollbackEl.appendChild(row);
    }
    this.scrollbackEl.scrollTop = this.scrollbackEl.scrollHeight;
  }
}
