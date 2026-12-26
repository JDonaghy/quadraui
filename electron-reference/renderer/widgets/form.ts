import "./form.css";

/** Stands in for quadraui's `Form` primitive (the field layout the New
 * Connection dialog's `FormDialog` embeds): a label/control row per
 * field, with real CSS row spacing — the quadraui port's own form
 * can't add outer padding without clipping its last row (a measured
 * quadraui `Dialog` limitation noted in `db_client_app.rs`), a
 * constraint that simply doesn't apply to a real stylesheet. */
export type FormFieldKind =
  | { type: "text"; value: string; placeholder?: string }
  | { type: "password"; value: string }
  | { type: "number"; value: number; min?: number; max?: number }
  | { type: "radio"; options: string[]; selectedIndex: number }
  | { type: "checkbox"; checked: boolean; checkboxLabel?: string }
  | { type: "select"; value: string; options: { value: string; label: string }[] }
  | { type: "switch"; checked: boolean }
  | { type: "textarea"; value: string; placeholder?: string; rows?: number };

export interface FormField {
  id: string;
  label: string;
  kind: FormFieldKind;
}

export interface FormOptions {
  fields: FormField[];
  onChange: (id: string, kind: FormFieldKind) => void;
}

export class Form {
  readonly el: HTMLElement;
  private opts: FormOptions;

  constructor(opts: FormOptions) {
    this.opts = opts;
    this.el = document.createElement("div");
    this.el.className = "form";
    this.render();
  }

  update(opts: Partial<FormOptions>) {
    this.opts = { ...this.opts, ...opts };
    this.render();
  }

  focusFirst() {
    this.el.querySelector<HTMLElement>("input, button")?.focus();
  }

  private render() {
    this.el.innerHTML = "";
    for (const field of this.opts.fields) {
      const row = document.createElement("div");
      row.className = "form__row";

      const label = document.createElement("label");
      label.className = "form__label";
      label.textContent = field.label;
      label.htmlFor = `field-${field.id}`;
      row.appendChild(label);

      const control = document.createElement("div");
      control.className = "form__control";
      control.appendChild(this.buildControl(field));
      row.appendChild(control);

      this.el.appendChild(row);
    }
  }

  private buildControl(field: FormField): HTMLElement {
    const { kind } = field;
    if (kind.type === "text") {
      const input = document.createElement("input");
      input.type = "text";
      input.id = `field-${field.id}`;
      input.className = "form__input";
      input.value = kind.value;
      input.placeholder = kind.placeholder ?? "";
      input.addEventListener("input", () =>
        this.opts.onChange(field.id, { ...kind, value: input.value }),
      );
      return input;
    }
    if (kind.type === "password") {
      const input = document.createElement("input");
      input.type = "password";
      input.id = `field-${field.id}`;
      input.className = "form__input";
      input.value = kind.value;
      input.addEventListener("input", () =>
        this.opts.onChange(field.id, { ...kind, value: input.value }),
      );
      return input;
    }
    if (kind.type === "number") {
      const input = document.createElement("input");
      input.type = "number";
      input.id = `field-${field.id}`;
      input.className = "form__input form__input--number";
      input.value = String(kind.value);
      if (kind.min !== undefined) input.min = String(kind.min);
      if (kind.max !== undefined) input.max = String(kind.max);
      input.addEventListener("input", () =>
        this.opts.onChange(field.id, { ...kind, value: Number(input.value) || 0 }),
      );
      return input;
    }
    if (kind.type === "radio") {
      const wrap = document.createElement("div");
      wrap.className = "form__radio-group";
      kind.options.forEach((opt, i) => {
        const optLabel = document.createElement("label");
        optLabel.className = "form__radio";
        const input = document.createElement("input");
        input.type = "radio";
        input.name = `field-${field.id}`;
        input.checked = i === kind.selectedIndex;
        input.addEventListener("change", () =>
          this.opts.onChange(field.id, { ...kind, selectedIndex: i }),
        );
        optLabel.appendChild(input);
        optLabel.appendChild(document.createTextNode(opt));
        wrap.appendChild(optLabel);
      });
      return wrap;
    }
    if (kind.type === "select") {
      const select = document.createElement("select");
      select.id = `field-${field.id}`;
      select.className = "form__select";
      for (const opt of kind.options) {
        const optionEl = document.createElement("option");
        optionEl.value = opt.value;
        optionEl.textContent = opt.label;
        optionEl.selected = opt.value === kind.value;
        select.appendChild(optionEl);
      }
      select.addEventListener("change", () =>
        this.opts.onChange(field.id, { ...kind, value: select.value }),
      );
      return select;
    }
    if (kind.type === "switch") {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.id = `field-${field.id}`;
      btn.className = "form__switch";
      btn.setAttribute("role", "switch");
      btn.setAttribute("aria-checked", String(kind.checked));
      btn.classList.toggle("form__switch--on", kind.checked);
      btn.innerHTML = `<span class="form__switch-knob"></span>`;
      btn.addEventListener("click", () =>
        this.opts.onChange(field.id, { ...kind, checked: !kind.checked }),
      );
      return btn;
    }
    if (kind.type === "textarea") {
      const textarea = document.createElement("textarea");
      textarea.id = `field-${field.id}`;
      textarea.className = "form__textarea";
      textarea.value = kind.value;
      textarea.placeholder = kind.placeholder ?? "";
      textarea.rows = kind.rows ?? 2;
      textarea.addEventListener("input", () =>
        this.opts.onChange(field.id, { ...kind, value: textarea.value }),
      );
      return textarea;
    }
    // checkbox
    const label = document.createElement("label");
    label.className = "form__checkbox";
    const input = document.createElement("input");
    input.type = "checkbox";
    input.id = `field-${field.id}`;
    input.checked = kind.checked;
    input.addEventListener("change", () =>
      this.opts.onChange(field.id, { ...kind, checked: input.checked }),
    );
    label.appendChild(input);
    if (kind.checkboxLabel) label.appendChild(document.createTextNode(` ${kind.checkboxLabel}`));
    return label;
  }
}
