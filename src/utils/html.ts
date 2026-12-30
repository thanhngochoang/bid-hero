/** The only way markup gets onto the page. Text from files, servers, and Git goes in escaped. */
import { escapeHtml } from "./format.ts";

/** Markup that is safe to show. Only `html` and `raw` make it. */
export class SafeHtml {
  private readonly markup: string;
  constructor(markup: string) {
    this.markup = markup;
  }
  toString(): string {
    return this.markup;
  }
}

/** For markup written in this app, or read back from the page. Never for anything from outside. */
export const raw = (markup: string) => new SafeHtml(markup);

function render(value: unknown): string {
  if (value === null || value === undefined) return "";
  if (value instanceof SafeHtml) return String(value);
  if (Array.isArray(value)) return value.map(render).join("");
  return escapeHtml(String(value));
}

/** A template whose values are escaped, except nested `html` templates and lists of them. Quote all attributes. */
export function html(parts: TemplateStringsArray, ...values: unknown[]): SafeHtml {
  return new SafeHtml(parts.reduce((out, part, i) => out + render(values[i - 1]) + part));
}

export function setHtml(el: Element, markup: SafeHtml) {
  el.innerHTML = String(markup);
}
