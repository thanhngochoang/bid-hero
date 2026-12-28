/** Hides private environment values on screen while the app is being recorded. */

const DOTS = "••••";
const VISIBLE = 4;

export type Masker = (text: string) => string;

/** `••••` plus the last four characters, or just the dots when that would show it all. */
function masked(value: string): string {
  const chars = [...value];
  return chars.length > VISIBLE ? DOTS + chars.slice(-VISIBLE).join("") : DOTS;
}

const escapeRegExp = (text: string) => text.replace(/[\\^$.*+?()[\]{}|/-]/g, "\\$&");

/** A hex number in either letter case. */
const hex = (n: number, width: number) =>
  n
    .toString(16)
    .padStart(width, "0")
    .replace(/[a-f]/g, (c) => `[${c}${c.toUpperCase()}]`);

const JSON_CONTROL: Record<string, string> = { "\n": "n", "\r": "r", "\t": "t", "\b": "b", "\f": "f" };
const HTML_ENTITY: Record<string, string> = {
  "&": "&amp;",
  "<": "&lt;",
  ">": "&gt;",
  '"': "&quot;",
  "'": "&#39;",
};

/**
 * One character as it may appear on screen: as is, percent-encoded, or escaped for JSON
 * (possibly several levels deep, when a server echoes a JSON body inside JSON) or HTML.
 */
function charPattern(char: string): string {
  const forms = [escapeRegExp(char)];
  forms.push([...new TextEncoder().encode(char)].map((byte) => `%${hex(byte, 2)}`).join(""));
  forms.push([...char.split("")].map((unit) => `\\\\+u${hex(unit.charCodeAt(0), 4)}`).join(""));
  if (char === " ") forms.push("\\+");
  if (char === '"' || char === "/") forms.push(`\\\\+${escapeRegExp(char)}`);
  if (char === "\\") forms.unshift("\\\\+");
  if (JSON_CONTROL[char]) forms.push(`\\\\+${JSON_CONTROL[char]}`);
  if (HTML_ENTITY[char]) forms.push(escapeRegExp(HTML_ENTITY[char]));
  // One-line fields drop line breaks.
  if (char === "\n" || char === "\r") forms.push("");
  return `(?:${forms.join("|")})`;
}

const isWordChar = (char: string | undefined) => char !== undefined && /[\p{L}\p{N}_]/u.test(char);

/** Returns a function that hides `values` wherever they appear in a text. */
export function createMasker(values: string[]): Masker {
  // Longest first, so a value that contains another one is hidden as a whole.
  const rules = [...new Set(values)]
    // Nothing to hide in a blank value, and one made of dots would match its own mask.
    .filter((value) => value.replaceAll("•", "").trim() !== "")
    .sort((a, b) => b.length - a.length)
    .map((value) => ({
      pattern: new RegExp([...value].map(charPattern).join(""), "g"),
      replacement: masked(value),
      // A value like "7" would otherwise blank out every 7 in every number.
      wholeWord: [...value].length <= VISIBLE,
    }));
  if (rules.length === 0) return (text) => text;

  const maskPlain: Masker = (text) =>
    rules.reduce(
      (out, { pattern, replacement, wholeWord }) =>
        out.replace(pattern, (match, offset: number, whole: string) =>
          wholeWord && (isWordChar(whole[offset - 1]) || isWordChar(whole[offset + match.length]))
            ? match
            : replacement
        ),
      text
    );

  return (text) =>
    maskPlain(
      text.replace(/\b(Basic\s+)([A-Za-z0-9+/]{4,}={0,2})/gi, (full, scheme: string, encoded: string) => {
        try {
          const bytes = Uint8Array.from(atob(encoded), (c) => c.charCodeAt(0));
          const credentials = new TextDecoder().decode(bytes);
          return maskPlain(credentials) === credentials ? full : scheme + DOTS;
        } catch {
          return full;
        }
      })
    );
}

const MASKED_ATTRIBUTES = ["title", "placeholder", "aria-label"];

export interface PageMask {
  /** Mask field values set since the last page change; those do not notify observers. */
  refresh(): void;
  /** Stop masking and put the original texts back. */
  remove(): void;
}

/**
 * Mask everything under `root`, now and as it changes, until removed. Observers run before the browser paints, so an
 * unmasked value never reaches a frame. Only the page is changed, never the request data.
 */
export function maskWhileRecording(root: HTMLElement, mask: Masker): PageMask {
  const undo: (() => void)[] = [];

  const swap = (read: () => string, write: (text: string) => void) => {
    const original = read();
    if (mask(original) === original) return;
    write(mask(original));
    const shown = read();
    undo.push(() => {
      if (read() === shown) write(original);
    });
  };

  const maskNode = (node: Node) => {
    if (node instanceof Text) {
      swap(() => node.data, (text) => (node.data = text));
      return;
    }
    if (!(node instanceof Element)) return;
    for (const name of MASKED_ATTRIBUTES) {
      if (node.hasAttribute(name)) {
        swap(() => node.getAttribute(name) ?? "", (text) => node.setAttribute(name, text));
      }
    }
    node.childNodes.forEach(maskNode);
  };

  const maskFields = () =>
    root.querySelectorAll<HTMLInputElement | HTMLTextAreaElement>("input, textarea").forEach((field) => {
      swap(() => field.value, (text) => (field.value = text));
    });

  const observer = new MutationObserver((changes) => {
    for (const change of changes) {
      if (change.type === "childList") change.addedNodes.forEach(maskNode);
      else maskNode(change.target);
    }
    maskFields();
  });

  maskNode(root);
  maskFields();
  observer.observe(root, {
    subtree: true,
    childList: true,
    characterData: true,
    attributes: true,
    attributeFilter: MASKED_ATTRIBUTES,
  });

  return {
    refresh: maskFields,
    remove: () => {
      observer.disconnect();
      undo.reverse().forEach((restore) => restore());
    },
  };
}
