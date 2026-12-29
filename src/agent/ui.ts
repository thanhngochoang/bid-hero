/** Finds, describes, and operates the app's controls by their `data-code`, for AI agents. */

type Box = { x: number; y: number; w: number; h: number };
type Control = { el: HTMLElement; code: string };

export interface ElementInfo extends Box {
  code: string;
  kind: string;
  label: string;
  value?: string;
  /** Pressed, checked, selected, or expanded. */
  on?: true;
  disabled?: true;
  /** Why it cannot be clicked right now. */
  hidden?: string;
  /** Why an agent may never click it. */
  user_only?: string;
}

export interface Issue extends Partial<Box> {
  kind: "covered" | "cut-off" | "off-screen" | "text-cut" | "text-overflow" | "page-overflow" | "no-code";
  /** False for text shortened with "…" on purpose. */
  problem: boolean;
  code?: string;
  detail: string;
}

export interface PageReport {
  viewport: { w: number; h: number };
  elements: ElementInfo[];
  issues: Issue[];
}

const CONTROLS = "button, input, select, textarea";
/** Layers that are meant to sit on top of the page. */
const OVERLAYS =
  ".modal, .method-menu, .context-menu, .var-autocomplete, .toast, .git-hover-tooltip, .url-preview-tooltip";
const MAX_TEXT = 200;
const MAX_ISSUES = 50;

const isShown = (el: Element) =>
  el.getClientRects().length > 0 && getComputedStyle(el).visibility !== "hidden";

const clean = (text: string) => {
  const flat = text.replace(/\s+/g, " ").trim();
  return flat.length > MAX_TEXT ? `${flat.slice(0, MAX_TEXT)}…` : flat;
};

const toBox = (r: { left: number; top: number; right: number; bottom: number }): Box => ({
  x: Math.round(r.left),
  y: Math.round(r.top),
  w: Math.round(r.right - r.left),
  h: Math.round(r.bottom - r.top),
});

/** Controls on screen, in page order. A repeated code gets "~2", "~3", ... */
function controls(): Control[] {
  const seen = new Map<string, number>();
  return [...document.querySelectorAll<HTMLElement>("[data-code]")].filter(isShown).map((el) => {
    const base = el.dataset.code!;
    const n = (seen.get(base) ?? 0) + 1;
    seen.set(base, n);
    return { el, code: n === 1 ? base : `${base}~${n}` };
  });
}

/** The part of `el` left visible by its scrolling and clipping ancestors, and whether scrolling shows more. */
function visiblePart(el: HTMLElement) {
  const rect = el.getBoundingClientRect();
  const part = { left: rect.left, top: rect.top, right: rect.right, bottom: rect.bottom };
  let scrollable = false;
  const clip = (r: { left: number; top: number; right: number; bottom: number }) => {
    part.left = Math.max(part.left, r.left);
    part.top = Math.max(part.top, r.top);
    part.right = Math.min(part.right, r.right);
    part.bottom = Math.min(part.bottom, r.bottom);
  };
  let { position } = getComputedStyle(el);
  for (let p = el.parentElement; p && p !== document.body && position !== "fixed"; p = p.parentElement) {
    const style = getComputedStyle(p);
    if (position === "absolute" && style.position === "static") continue;
    position = style.position;
    if (style.overflowX === "visible" && style.overflowY === "visible") continue;
    clip(p.getBoundingClientRect());
    const scrolls = (overflow: string) => overflow === "auto" || overflow === "scroll";
    if (scrolls(style.overflowX) && p.scrollWidth > p.clientWidth) scrollable = true;
    if (scrolls(style.overflowY) && p.scrollHeight > p.clientHeight) scrollable = true;
  }
  clip({ left: 0, top: 0, right: innerWidth, bottom: innerHeight });
  return { rect, part, scrollable, empty: part.right - part.left < 1 || part.bottom - part.top < 1 };
}

type Reach = { hidden?: string; issue?: { kind: Issue["kind"]; detail: string } };

/** Could a user click the middle of `el` right now? */
function reach(el: HTMLElement): Reach {
  const { rect, part, scrollable, empty } = visiblePart(el);
  if (empty) {
    if (scrollable) return { hidden: "scrolled out of view" };
    return { hidden: "outside the window", issue: { kind: "off-screen", detail: "Outside the visible area" } };
  }
  const top = document.elementFromPoint((part.left + part.right) / 2, (part.top + part.bottom) / 2);
  if (top && top !== el && !el.contains(top) && !top.contains(el)) {
    const overlay = top.closest(OVERLAYS);
    if (overlay && !overlay.contains(el)) return { hidden: "behind an open dialog or menu" };
    const name = top.closest<HTMLElement>("[data-code]")?.dataset.code ?? (top.id || top.className || top.tagName);
    return { hidden: `covered by ${name}`, issue: { kind: "covered", detail: `Covered by ${name}` } };
  }
  const lost = Math.max(rect.width - (part.right - part.left), rect.height - (part.bottom - part.top));
  if (lost > 2 && !scrollable) {
    return { issue: { kind: "cut-off", detail: `${Math.round(lost)} px are cut off` } };
  }
  return {};
}

function describe({ el, code }: Control, refuse: (code: string, el: HTMLElement) => string | null): ElementInfo {
  const info: ElementInfo = {
    code,
    kind: el instanceof HTMLInputElement ? el.type : el.tagName === "BUTTON" ? "button" : el.tagName.toLowerCase(),
    label: clean(el.title || el.getAttribute("aria-label") || (el as HTMLInputElement).placeholder || ""),
    ...toBox(el.getBoundingClientRect()),
  };
  if (el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement) {
    if (el.type !== "checkbox") info.value = el.type === "password" ? (el.value ? "••••" : "") : clean(el.value);
  } else if (el instanceof HTMLSelectElement) {
    info.value = el.value;
  } else {
    // A bare symbol such as "✕" says less than the tooltip.
    const text = clean(el.textContent ?? "");
    if (/[\p{L}\p{N}]/u.test(text)) info.label = text;
    else info.label ||= text;
  }
  const checked = el instanceof HTMLInputElement && el.type === "checkbox" && el.checked;
  if (checked || el.classList.contains("active") || el.getAttribute("aria-expanded") === "true") info.on = true;
  if ((el as HTMLButtonElement).disabled) info.disabled = true;
  const { hidden } = reach(el);
  if (hidden) info.hidden = hidden;
  const userOnly = refuse(code, el);
  if (userOnly) info.user_only = userOnly;
  return info;
}

/** Text that does not fit its box. */
function textIssues(): Issue[] {
  const found: Issue[] = [];
  for (const el of document.body.querySelectorAll<HTMLElement>("*")) {
    // Hidden from screen readers means decoration, such as the colors drawn behind the URL field.
    if (el.matches("input, textarea, select, option, script, style") || el.closest("[aria-hidden=true]")) continue;
    const hasText = [...el.childNodes].some((n) => n.nodeType === Node.TEXT_NODE && n.textContent?.trim());
    if (!hasText || !isShown(el) || el.clientWidth === 0) continue;
    const over = el.scrollWidth - el.clientWidth;
    if (over <= 1) continue;
    const style = getComputedStyle(el);
    if (style.overflowX === "auto" || style.overflowX === "scroll") continue;
    if (visiblePart(el).empty) continue;
    const clipped = style.overflowX !== "visible";
    const onPurpose = clipped && style.textOverflow === "ellipsis";
    found.push({
      kind: clipped ? "text-cut" : "text-overflow",
      problem: !onPurpose,
      code: el.closest<HTMLElement>("[data-code]")?.dataset.code,
      detail: `"${clean(el.textContent ?? "")}" is ${over} px too wide`,
      ...toBox(el.getBoundingClientRect()),
    });
  }
  return found;
}

export function describePage(refuse: (code: string, el: HTMLElement) => string | null): PageReport {
  const shown = controls();
  const issues: Issue[] = [];
  for (const { el, code } of shown) {
    const { issue } = reach(el);
    if (issue) issues.push({ ...issue, problem: true, code, ...toBox(el.getBoundingClientRect()) });
  }
  for (const el of document.querySelectorAll<HTMLElement>(CONTROLS)) {
    if (el.dataset.code || !isShown(el)) continue;
    issues.push({ kind: "no-code", problem: true, detail: clean(el.outerHTML), ...toBox(el.getBoundingClientRect()) });
  }
  issues.push(...textIssues());
  const over = document.documentElement.scrollWidth - innerWidth;
  if (over > 1) issues.push({ kind: "page-overflow", problem: true, detail: `The page is ${over} px too wide` });
  issues.sort((a, b) => Number(b.problem) - Number(a.problem));
  return {
    viewport: { w: innerWidth, h: innerHeight },
    elements: shown.map((c) => describe(c, refuse)),
    issues: issues.slice(0, MAX_ISSUES),
  };
}

/** Draw each code on its control. Returns a function that removes them. */
export function showLabels(): () => void {
  const layer = document.createElement("div");
  layer.className = "code-labels";
  document.body.appendChild(layer);
  const placed: DOMRect[] = [];
  for (const { el, code } of controls()) {
    if (reach(el).hidden) continue;
    const { part } = visiblePart(el);
    const tag = document.createElement("span");
    tag.textContent = code;
    layer.appendChild(tag);
    const { width, height } = tag.getBoundingClientRect();
    const x = Math.max(0, Math.min(part.left, innerWidth - width));
    // The first free row at or below the control's top edge, so labels stay readable.
    const hits = (y: number) =>
      placed.some((r) => x < r.right && x + width > r.left && y < r.bottom && y + height > r.top);
    let y = part.top;
    for (let row = 0; row < 6 && hits(y); row += 1) y += height;
    y = Math.max(0, Math.min(y, innerHeight - height));
    tag.style.left = `${x}px`;
    tag.style.top = `${y}px`;
    placed.push(new DOMRect(x, y, width, height));
  }
  return () => layer.remove();
}

/** Find a control a user could use right now, scrolling to it if needed. */
function usable(code: string): HTMLElement {
  const all = controls();
  const el = all.find((c) => c.code === code)?.el;
  if (!el) {
    const near = all.map((c) => c.code).filter((c) => c.split(/[.:]/)[0] === code.split(/[.:]/)[0]);
    const hint = near.length ? ` On screen now: ${near.slice(0, 15).join(", ")}` : "";
    throw new Error(`No control '${code}' on screen.${hint}`);
  }
  if ((el as HTMLButtonElement).disabled) throw new Error(`'${code}' is disabled`);
  if (reach(el).hidden) el.scrollIntoView({ block: "center", inline: "nearest", behavior: "instant" });
  const { hidden } = reach(el);
  if (hidden) throw new Error(`'${code}' cannot be used: ${hidden}`);
  return el;
}

function mouse(el: HTMLElement, type: string, button = 0) {
  const { part } = visiblePart(el);
  const clientX = (part.left + part.right) / 2;
  const clientY = (part.top + part.bottom) / 2;
  el.dispatchEvent(new MouseEvent(type, { bubbles: true, cancelable: true, view: window, button, clientX, clientY }));
}

export function click(code: string) {
  const el = usable(code);
  mouse(el, "mousedown");
  if (el.matches(CONTROLS)) el.focus({ preventScroll: true });
  mouse(el, "mouseup");
  // Suggestions act on mousedown and are gone by now.
  if (el.isConnected) el.click();
}

export function openMenu(code: string) {
  mouse(usable(code), "contextmenu", 2);
  if (document.getElementById("contextMenu")?.classList.contains("hidden")) {
    throw new Error(`'${code}' has no right-click menu`);
  }
}

export function typeText(code: string, text: string) {
  const el = usable(code);
  if (el instanceof HTMLSelectElement) {
    const options = [...el.options];
    const option = options.find((o) => o.value === text) ?? options.find((o) => o.text === text);
    if (!option) throw new Error(`'${code}' has no option '${text}'. Use one of: ${options.map((o) => o.value).join(", ")}`);
    el.value = option.value;
  } else if ((el instanceof HTMLInputElement && el.type !== "checkbox") || el instanceof HTMLTextAreaElement) {
    if (el.readOnly) throw new Error(`'${code}' is read-only`);
    el.focus({ preventScroll: true });
    el.value = text;
  } else {
    throw new Error(`'${code}' does not take text; use click`);
  }
  el.dispatchEvent(new Event("input", { bubbles: true }));
  el.dispatchEvent(new Event("change", { bubbles: true }));
}

/** What an agent usually needs to know after an action. */
export function pageState() {
  const text = (selector: string) => {
    const el = [...document.querySelectorAll<HTMLElement>(selector)].find(isShown);
    return el ? clean(el.textContent ?? "") : null;
  };
  return { dialog: text("#askModal h3") ?? text(".modal h3"), message: text(".modal .ask-message"), problem: text(".modal .ask-error"), toast: text("#toast"), response: text("#respStatus") };
}
