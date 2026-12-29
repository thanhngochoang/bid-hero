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

function open(title: string, message: string, actions: DialogAction[], onAction: (value: string) => void) {
  dismissDialog();
  $("askTitle").textContent = title;
  $("askMessage").textContent = message;
  $("askInput").classList.add("hidden");
  $("askError").textContent = "";

  const buttons = [{ value: null, label: "Cancel", danger: false }, ...actions].map((action, i, all) => {
    const btn = document.createElement("button");
    btn.type = "button";
    btn.dataset.code = `ask.${action.value ?? "cancel"}`;
    const style = action.danger ? "btn-danger" : i === all.length - 1 ? "btn-primary" : "btn-secondary";
    btn.className = `btn ${style}`;
    btn.textContent = action.label;
    btn.onclick = () => (action.value === null ? settle(null) : onAction(action.value));
    return btn;
  });
  $("askActions").replaceChildren(...buttons);
  $("askCloseBtn").onclick = () => settle(null);
  $("askModal").classList.remove("hidden");
  buttons[buttons.length - 1].focus();
  return new Promise<string | null>((resolve) => (answer = resolve));
}

/** Ask a question. Resolves to the chosen action's value, or null when cancelled. */
export function askDialog(title: string, message: string, actions: DialogAction[]): Promise<string | null> {
  return open(title, message, actions, settle);
}

/**
 * Ask for a line of text; the app's web view has no `prompt()`. `accept` turns the text into the
 * result, or throws an error to show while the dialog stays open. Resolves to null when cancelled.
 */
export function askText(
  title: string,
  message: string,
  button: string,
  accept: (text: string) => string | Promise<string>
): Promise<string | null> {
  const input = $<HTMLInputElement>("askInput");
  const submit = async () => {
    const asked = answer;
    try {
      const value = await accept(input.value);
      if (answer === asked) settle(value);
    } catch (err) {
      if (answer === asked) $("askError").textContent = err instanceof Error ? err.message : String(err);
    }
  };
  const result = open(title, message, [{ value: "ok", label: button }], submit);
  input.value = "";
  input.setAttribute("aria-label", message);
  input.classList.remove("hidden");
  input.oninput = () => ($("askError").textContent = "");
  input.onkeydown = (e) => {
    if (e.isComposing || (e.key !== "Enter" && e.key !== "Escape")) return;
    // Escape would otherwise also close the dialog this one was opened from.
    e.preventDefault();
    e.stopPropagation();
    if (e.key === "Enter") submit();
    else settle(null);
  };
  input.focus();
  return result;
}
