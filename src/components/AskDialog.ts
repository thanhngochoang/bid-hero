import { $ } from "../utils/format";

export interface DialogAction {
  value: string;
  label: string;
  danger?: boolean;
}

let answer: ((value: string | null) => void) | null = null;

function settle(value: string | null) {
  $("askModal").classList.add("hidden");
  const resolve = answer;
  answer = null;
  resolve?.(value);
}

/** Close the open question, if any, as if it was cancelled. */
export function dismissDialog() {
  if (answer) settle(null);
}

/** Ask a question. Resolves to the chosen action's value, or null when cancelled. */
export function askDialog(title: string, message: string, actions: DialogAction[]): Promise<string | null> {
  dismissDialog();
  $("askTitle").textContent = title;
  $("askMessage").textContent = message;

  const buttons = [{ value: null, label: "Cancel", danger: false }, ...actions].map((action, i, all) => {
    const btn = document.createElement("button");
    btn.type = "button";
    const style = action.danger ? "btn-danger" : i === all.length - 1 ? "btn-primary" : "btn-secondary";
    btn.className = `btn ${style}`;
    btn.textContent = action.label;
    btn.onclick = () => settle(action.value);
    return btn;
  });
  $("askActions").replaceChildren(...buttons);
  $("askCloseBtn").onclick = () => settle(null);
  $("askModal").classList.remove("hidden");
  buttons[buttons.length - 1].focus();
  return new Promise((resolve) => (answer = resolve));
}
