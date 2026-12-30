import type { ParsedHttpFile } from "../types";
import { html, type SafeHtml } from "./html.ts";

export function $<T extends HTMLElement = HTMLElement>(id: string): T {
  const el = document.getElementById(id);
  if (!el) throw new Error(`Missing element #${id}`);
  return el as T;
}

export function escapeHtml(text: string): string {
  return text
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#39;");
}

export function interpolateText(text: string, vars: Record<string, string>): string {
  return text.replace(/\{\{([^}]+)\}\}/g, (full, key: string) => {
    const k = key.trim();
    return k in vars ? vars[k] : full;
  });
}

export function serializeDocLocal(doc: ParsedHttpFile): string {
  const lines: string[] = [];
  const varKeys = Object.keys(doc.file_vars).sort();
  const colAuth = doc.collection_auth ?? [];
  if (varKeys.length > 0 || colAuth.length > 0) {
    for (const k of varKeys) lines.push(`@${k} = ${doc.file_vars[k]}`);
    for (const [k, v] of colAuth) lines.push(`# @collection-auth ${k}: ${v}`);
    lines.push("");
  }
  doc.requests.forEach((req, idx) => {
    if (idx > 0) lines.push("");
    lines.push(`### ${req.name || `${req.method} ${req.url}`}`);
    for (const c of req.comments ?? []) lines.push(c);
    lines.push(`${req.method} ${req.url}`);
    for (const [k, v] of req.headers) lines.push(`${k}: ${v}`);
    if (req.inherit_auth) lines.push("# @auth inherit");
    if (req.body && req.body.trim()) {
      lines.push("");
      lines.push(req.body.trim());
    }
    if (req.response_handler && req.response_handler.trim()) {
      lines.push("", "> {%", req.response_handler, "%}");
    }
  });
  return lines.join("\n") + "\n";
}

export function parseQueryFromUrl(url: string): [string, [string, string][]] {
  const qIdx = url.indexOf("?");
  if (qIdx === -1) return [url, []];
  const base = url.slice(0, qIdx);
  const queryStr = url.slice(qIdx + 1);
  if (!queryStr) return [base, []];
  const pairs: [string, string][] = queryStr.split("&").map((part) => {
    const eq = part.indexOf("=");
    if (eq === -1) return [decodeURIComponent(part), ""];
    return [decodeURIComponent(part.slice(0, eq)), decodeURIComponent(part.slice(eq + 1))];
  });
  return [base, pairs];
}

export function buildUrlWithQuery(baseUrl: string, params: [string, string][]): string {
  const [base] = parseQueryFromUrl(baseUrl);
  const nonEmpty = params.filter(([k]) => k.trim() !== "");
  if (nonEmpty.length === 0) return base;
  const qs = nonEmpty
    .map(([k, v]) => `${encodeURIComponent(k)}=${encodeURIComponent(v)}`)
    .join("&");
  return `${base}?${qs}`;
}

export function avatarColor(name: string): string {
  const palette = ["#2563eb", "#7c3aed", "#db2777", "#ea580c", "#16a34a", "#0891b2"];
  let hash = 0;
  for (let i = 0; i < name.length; i++) hash = (hash * 31 + name.charCodeAt(i)) | 0;
  return palette[Math.abs(hash) % palette.length];
}

export function avatarHtml(name: string, email?: string | null): SafeHtml {
  const parts = name.trim().split(/\s+/);
  const initials =
    parts.length >= 2
      ? (parts[0][0] + parts[parts.length - 1][0]).toUpperCase()
      : name.slice(0, 2).toUpperCase();
  const bg = avatarColor(name);
  let ghImg: SafeHtml | null = null;
  if (email && email.endsWith("@users.noreply.github.com")) {
    const local = email.split("@")[0];
    const ghUser = local.includes("+") ? local.split("+")[1] : local;
    ghImg = html`<img src="https://avatars.githubusercontent.com/${encodeURIComponent(ghUser)}?size=40" alt="" />`;
  }
  return html`<span class="avatar" style="background:${bg}" title="${name}${email ? ` <${email}>` : ""}">${initials}${ghImg}</span>`;
}

export function getVariantBaseName(name: string): string {
  const m = name.match(/^(.*?)\s*(?:\([^)]+\)|::\s*.+)$/);
  return m ? m[1].trim() : name.trim();
}

export function normalizeEnvMap(rawObj: Record<string, Record<string, unknown>>): Record<string, Record<string, string>> {
  const out: Record<string, Record<string, string>> = {};
  for (const [envName, vars] of Object.entries(rawObj || {})) {
    out[envName] = {};
    for (const [k, v] of Object.entries(vars || {})) {
      out[envName][k] = typeof v === "string" ? v : JSON.stringify(v);
    }
  }
  return out;
}
