export interface DropdownOption {
  value: string;
  /** For agents; made from the menu's code and `value` by default. */
  code?: string;
  label: string;
  active?: boolean;
  className?: string;
  onSelect?: () => void;
  /** Adds a ✕ button after the option. */
  remove?: { title: string; code: string; onClick: () => void };
}

export class Dropdown {
  private static instances = new Set<Dropdown>();

  constructor(
    private trigger: HTMLButtonElement,
    private menu: HTMLElement,
    private labelEl?: HTMLElement,
    private code = trigger.dataset.code
  ) {
    Dropdown.instances.add(this);
    this.trigger.addEventListener("click", (e) => {
      e.stopPropagation();
      const willOpen = this.menu.classList.contains("hidden");
      Dropdown.closeAll();
      if (willOpen) {
        this.menu.classList.remove("hidden");
        this.trigger.setAttribute("aria-expanded", "true");
      }
    });
  }

  static closeAll() {
    for (const d of Dropdown.instances) d.close();
  }

  close() {
    this.menu.classList.add("hidden");
    this.trigger.setAttribute("aria-expanded", "false");
  }

  setLabel(text: string) {
    if (this.labelEl) this.labelEl.textContent = text;
  }

  setOptions(options: DropdownOption[], emptyText?: string) {
    this.menu.innerHTML = "";
    if (options.length === 0 && emptyText) {
      const empty = document.createElement("div");
      empty.className = "empty-hint";
      empty.style.padding = "6px 10px";
      empty.textContent = emptyText;
      this.menu.appendChild(empty);
      return;
    }
    for (const opt of options) {
      const item = document.createElement("button");
      item.type = "button";
      item.dataset.code = opt.code ?? `${this.code}:${opt.value || "none"}`;
      item.className = `ctx-item${opt.active ? " active" : ""}${opt.className ? ` ${opt.className}` : ""}`;
      item.textContent = opt.label;
      item.addEventListener("click", (e) => {
        e.stopPropagation();
        this.close();
        opt.onSelect?.();
      });
      if (!opt.remove) {
        this.menu.appendChild(item);
        continue;
      }
      const { title, code, onClick } = opt.remove;
      const remove = document.createElement("button");
      remove.type = "button";
      remove.dataset.code = code;
      remove.className = "icon-btn";
      remove.textContent = "✕";
      remove.title = title;
      remove.setAttribute("aria-label", title);
      remove.addEventListener("click", (e) => {
        e.stopPropagation();
        this.close();
        onClick();
      });
      const row = document.createElement("div");
      row.className = "ctx-row";
      row.append(item, remove);
      this.menu.appendChild(row);
    }
  }
}
