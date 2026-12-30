import "./components/layout";
import { listen } from "@tauri-apps/api/event";
import { refuseCall, refuseCode } from "./agent/policy";
import { click, describePage, openMenu, pageState, showLabels, typeText } from "./agent/ui";
import { html, raw, setHtml, type SafeHtml } from "./utils/html";
import { invoke, runToQuiet, setGate } from "./utils/bridge";
import type {
  AgentStep,
  AppSettings,
  AssertionOutcome,
  CollectionNode,
  CollectionRequestItem,
  CollectionRunReport,
  ExecutionResult,
  FormFieldRow,
  GitChangedFile,
  GitRepoInfo,
  MockStatusDto,
  ParsedHttpFile,
  ParsedRequest,
  RecorderStep,
  SavedWorkspace,
} from "./types";
import {
  $,
  avatarHtml,
  buildUrlWithQuery,
  getVariantBaseName,
  interpolateText,
  normalizeEnvMap,
  parseQueryFromUrl,
  serializeDocLocal,
} from "./utils/format";
import { collectionFile } from "./utils/collectionName";
import { withAnonymous } from "./utils/anonymous";
import { startingPlace } from "./utils/lastPlace";
import { createMasker, maskWhileRecording, type Masker, type PageMask } from "./utils/mask";
import { askDialog, askText, dismissDialog } from "./components/AskDialog";
import { hideContextMenu, makeCtxBtn, makeCtxSep, showContextMenu } from "./components/ContextMenu";
import { Dropdown } from "./components/Dropdown";
import { renderKVTable as renderKVTableCore } from "./components/KVTable";
import { closeLoadTest, openLoadTest, setupLoadTest } from "./components/LoadTest";
import { attachDragOrClick } from "./components/PanelResizer";
import { showToast } from "./components/Toast";

const isTauri = () =>
  Boolean((window as unknown as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__);

let workspaces: SavedWorkspace[] = [];
let activeWorkspace: string | null = null;
/** The app's own folder, for working without a workspace. */
let anonymousPath: string | null = null;
let treeNodes: CollectionNode[] = [];
/** The open workspace could not be read, so an empty tree does not mean it has no collections. */
let treeUnreadable = false;
let activeNode: CollectionNode | null = null;
let activeRequestIndex = 0;
let loadedEnvs: Record<string, Record<string, unknown>> = {
  dev: { baseUrl: "https://jsonplaceholder.typicode.com" },
};

// In-memory preview data for standalone browser mode
const previewDocs: Record<string, ParsedHttpFile> = {
  "users.http": {
    file_vars: { baseUrl: "https://jsonplaceholder.typicode.com" },
    requests: [
      {
        index: 0,
        name: "List Users",
        method: "GET",
        url: "{{baseUrl}}/users?limit=5",
        protocol: "Http",
        headers: [["Accept", "application/json"]],
        body: null,
        start_line: 0,
      },
      {
        index: 1,
        name: "Create User (Default)",
        method: "POST",
        url: "{{baseUrl}}/users",
        protocol: "Http",
        headers: [["Content-Type", "application/json"]],
        body: '{\n  "name": "Alice",\n  "role": "user"\n}',
        start_line: 5,
      },
      {
        index: 2,
        name: "Create User (Admin)",
        method: "POST",
        url: "{{baseUrl}}/users?notify=true",
        protocol: "Http",
        headers: [["Content-Type", "application/json"]],
        body: '{\n  "name": "Bob",\n  "role": "admin"\n}',
        start_line: 12,
      },
    ],
  },
  "auth.http": {
    file_vars: {},
    requests: [
      {
        index: 0,
        name: "Login",
        method: "POST",
        url: "{{baseUrl}}/auth/login",
        protocol: "Http",
        headers: [["Content-Type", "application/json"]],
        body: '{\n  "email": "dev@example.com"\n}',
        start_line: 0,
      },
    ],
  },
  "scratch.http.tmp": {
    file_vars: {},
    requests: [
      {
        index: 0,
        name: "Test Webhook",
        method: "GET",
        url: "https://httpbin.org/get",
        protocol: "Http",
        headers: [],
        body: null,
        start_line: 0,
      },
    ],
  },
};

let currentDoc: ParsedHttpFile = previewDocs["users.http"];
/** `currentDoc` as last loaded or saved, to tell whether there are unsaved changes. */
let savedDoc = JSON.stringify(currentDoc);
/** No request is open: the builder shows a hint instead. */
let editorClosed = false;

const workspaceDropdown = new Dropdown(
  $<HTMLButtonElement>("workspaceTrigger"),
  $<HTMLDivElement>("workspaceMenu"),
  $<HTMLSpanElement>("workspaceTriggerLabel")
);
const envDropdown = new Dropdown(
  $<HTMLButtonElement>("envTrigger"),
  $<HTMLDivElement>("envMenu"),
  $<HTMLSpanElement>("envTriggerLabel")
);
const importDropdown = new Dropdown(
  $<HTMLButtonElement>("importSplitTrigger"),
  $<HTMLDivElement>("importSplitMenu")
);
const moreToolsDropdown = new Dropdown(
  $<HTMLButtonElement>("moreToolsBtn"),
  $<HTMLDivElement>("moreToolsMenu")
);
const saveDropdown = new Dropdown(
  $<HTMLButtonElement>("saveSplitTrigger"),
  $<HTMLDivElement>("saveSplitMenu")
);
let activeEnvName = "";
/** Values set by `client.global.set(...)` / `# @extract` in this session, like JetBrains globals. */
let sessionGlobals: Record<string, string> = {};
const collectionsTree = $<HTMLDivElement>("collectionsTree");
const draftsTree = $<HTMLDivElement>("draftsTree");
const sidebarFilter = $<HTMLInputElement>("sidebarFilter");

const activeCollectionLabel = $<HTMLSpanElement>("activeCollectionLabel");
const reqNameInput = $<HTMLInputElement>("reqNameInput");

const methodDropdown = $<HTMLDivElement>("methodDropdown");
const methodTrigger = $<HTMLButtonElement>("methodTrigger");
const methodTriggerLabel = $<HTMLSpanElement>("methodTriggerLabel");
const methodMenu = $<HTMLDivElement>("methodMenu");
const urlInput = $<HTMLInputElement>("urlInput");

function setMethodUI(method: string) {
  const m = method.toUpperCase();
  methodDropdown.dataset.value = m;
  methodTriggerLabel.textContent = m === "WEBSOCKET" ? "WS" : m === "GRPC" ? "gRPC" : m;
  methodTrigger.className = `method-trigger method-pill-${m}`;
}
const bodyEditor = $<HTMLTextAreaElement>("bodyEditor");
const bodyTypeSelect = $<HTMLSelectElement>("bodyTypeSelect");
const authTypeSelect = $<HTMLSelectElement>("authTypeSelect");
const authFields = $<HTMLDivElement>("authFields");

let envPrivateMode = false;
const noGitInfo: GitRepoInfo = {
  is_git_repo: false,
  branch: "",
  user_name: "",
  user_email: "",
  remote_url: "",
  ahead: 0,
  behind: 0,
  changed_count: 0,
};
let currentGitInfo: GitRepoInfo = {
  is_git_repo: true,
  branch: "main",
  user_name: "TonyH",
  user_email: "tony@example.com",
  remote_url: "git@github.com:team/api-workspace.git",
  ahead: 2,
  behind: 1,
  changed_count: 2,
};
const reqAuthorBadge = $<HTMLSpanElement>("reqAuthorBadge");
const respStatus = $<HTMLSpanElement>("respStatus");
const urlPreviewTooltip = $<HTMLDivElement>("urlPreviewTooltip");
const requestPreviewPane = $<HTMLPreElement>("requestPreviewPane");
const respTime = $<HTMLSpanElement>("respTime");
const respSize = $<HTMLSpanElement>("respSize");
const responseBody = $<HTMLPreElement>("responseBody");
const responseHeaders = $<HTMLDivElement>("responseHeaders");
const contextMenu = $<HTMLDivElement>("contextMenu");
const varAutocomplete = $<HTMLDivElement>("varAutocomplete");

function resolveVarsMap(): Record<string, string> {
  const out: Record<string, string> = {};
  const activeEnv = activeEnvName;
  if (activeEnv && loadedEnvs[activeEnv]) {
    for (const [k, v] of Object.entries(loadedEnvs[activeEnv])) {
      out[k] = typeof v === "string" ? v : JSON.stringify(v);
    }
  }
  for (const [k, v] of Object.entries(currentDoc.file_vars || {})) {
    out[k] = v;
  }
  for (const [k, v] of Object.entries(sessionGlobals)) {
    out[k] = v;
  }
  return out;
}

/** The text with a colored span around each `{{variable}}`. */
const markVariables = (text: string, cls: (key: string) => string) =>
  text.split(/(\{\{[^}]+\}\})/).map((part, i) => (i % 2 ? html`<span class="${cls(part.slice(2, -2).trim())}">${part}</span>` : part));

function renderUrlHighlight(rawUrl: string, vars: Record<string, string>) {
  const hl = document.getElementById("urlHighlight");
  if (!hl) return;
  const highlighted = markVariables(rawUrl, (key) => (key in vars ? "var-token-resolved" : "var-token-unresolved"));
  setHtml(hl, html`${rawUrl ? highlighted : " "}`);
  hl.scrollLeft = urlInput.scrollLeft;
}

function updateRequestPreview() {
  if (editorClosed) {
    requestPreviewPane.textContent = "";
    return;
  }
  const req = getActiveReq();
  const vars = resolveVarsMap();
  renderUrlHighlight(req.url, vars);
  const resolvedUrl = interpolateText(req.url, vars);

  // Update hover tooltip HTML (highlight any remaining unresolved {{var}})
  setHtml(
    urlPreviewTooltip,
    html`<span class="url-preview-label">Resolved URL</span>${markVariables(resolvedUrl, () => "url-unresolved")}`
  );

  // Update Right Panel "Request" tab preview
  const previewHeaders =
    req.inherit_auth && currentDoc.collection_auth && currentDoc.collection_auth.length > 0
      ? [...stripAuthHeaders(req.headers), ...currentDoc.collection_auth]
      : req.headers;
  const lines: string[] = [`${req.method} ${resolvedUrl}`];
  for (const [k, v] of previewHeaders) {
    lines.push(`${interpolateText(k, vars)}: ${interpolateText(v, vars)}`);
  }
  if (req.body && req.body.trim()) {
    lines.push("");
    lines.push(interpolateText(req.body, vars));
  }
  requestPreviewPane.textContent = lines.join("\n");
}

const MULTIPART_BOUNDARY = "BidHeroBoundary";

function parseBodyToFormFields(req: ParsedRequest): {
  mode: "form-data" | "urlencoded" | null;
  fields: FormFieldRow[];
} {
  const ct = req.headers.find(([k]) => k.toLowerCase() === "content-type")?.[1].toLowerCase() || "";
  if (ct.includes("multipart/form-data")) {
    const boundaryMatch = ct.match(/boundary=([^;]+)/i);
    const boundary = boundaryMatch ? boundaryMatch[1].replace(/"/g, "").trim() : MULTIPART_BOUNDARY;
    const raw = req.body || "";
    const fields: FormFieldRow[] = [];
    for (const chunk of raw.split(`--${boundary}`)) {
      const c = chunk.trim();
      if (!c || c === "--" || c.startsWith("--")) continue;
      const lines = c.split(/\r?\n/);
      let name = "";
      let inBody = false;
      const bodyLines: string[] = [];
      for (const line of lines) {
        if (!inBody) {
          if (line.trim() === "") {
            inBody = true;
            continue;
          }
          const m = line.match(/name="([^"]+)"/);
          if (m) name = m[1];
        } else {
          bodyLines.push(line);
        }
      }
      if (name) {
        const val = bodyLines.join("\n").trim();
        if (val.startsWith("<")) {
          fields.push({ key: name, kind: "file", value: val.slice(1).trim() });
        } else {
          fields.push({ key: name, kind: "text", value: val });
        }
      }
    }
    return { mode: "form-data", fields };
  }

  if (ct.includes("application/x-www-form-urlencoded")) {
    const raw = (req.body || "").trim();
    const fields: FormFieldRow[] = raw
      ? raw.split("&").map((p) => {
          const eq = p.indexOf("=");
          if (eq === -1) return { key: decodeURIComponent(p), kind: "text", value: "" };
          return {
            key: decodeURIComponent(p.slice(0, eq)),
            kind: "text",
            value: decodeURIComponent(p.slice(eq + 1)),
          };
        })
      : [];
    return { mode: "urlencoded", fields };
  }

  return { mode: null, fields: [] };
}

function serializeFormFieldsToReq(
  req: ParsedRequest,
  mode: "form-data" | "urlencoded",
  fields: FormFieldRow[]
) {
  req.headers = req.headers.filter(([k]) => k.toLowerCase() !== "content-type");
  if (mode === "form-data") {
    req.headers.push(["Content-Type", `multipart/form-data; boundary=${MULTIPART_BOUNDARY}`]);
    const valid = fields.filter((f) => f.key.trim());
    if (valid.length === 0) {
      req.body = null;
      return;
    }
    const parts = valid.map((f) => {
      if (f.kind === "file") {
        const fname = f.value.split(/[/\\]/).pop() || "file";
        return `--${MULTIPART_BOUNDARY}\nContent-Disposition: form-data; name="${f.key}"; filename="${fname}"\n\n< ${f.value}`;
      }
      return `--${MULTIPART_BOUNDARY}\nContent-Disposition: form-data; name="${f.key}"\n\n${f.value}`;
    });
    req.body = parts.join("\n") + `\n--${MULTIPART_BOUNDARY}--`;
  } else {
    req.headers.push(["Content-Type", "application/x-www-form-urlencoded"]);
    const valid = fields.filter((f) => f.key.trim());
    req.body = valid.length
      ? valid.map((f) => `${encodeURIComponent(f.key)}=${encodeURIComponent(f.value)}`).join("&")
      : null;
  }
}

function renderFormBodyTable(req: ParsedRequest, mode: "form-data" | "urlencoded", fields: FormFieldRow[]) {
  const table = $("formBodyTable");
  table.innerHTML = "";
  if (fields.length === 0) {
    setHtml(table, html`<div class="empty-hint">No fields yet. Click + Add Field above.</div>`);
    return;
  }

  fields.forEach((f, idx) => {
    const row = document.createElement("div");
    row.className = mode === "form-data" ? "form-row" : "kv-row";

    const kIn = document.createElement("input");
    kIn.className = "kv-input";
    kIn.placeholder = "field name";
    kIn.dataset.code = `body-form.${idx}.key`;
    kIn.value = f.key;
    kIn.oninput = () => {
      fields[idx].key = kIn.value;
      serializeFormFieldsToReq(req, mode, fields);
      updateRequestPreview();
    };
    row.appendChild(kIn);

    if (mode === "form-data") {
      const kindSel = document.createElement("select");
      kindSel.className = "select form-type-select";
      kindSel.dataset.code = `body-form.${idx}.kind`;
      setHtml(kindSel, html`<option value="text">Text</option><option value="file">File</option>`);
      kindSel.value = f.kind;
      kindSel.onchange = () => {
        fields[idx].kind = kindSel.value as "text" | "file";
        fields[idx].value = "";
        serializeFormFieldsToReq(req, mode, fields);
        renderFormBodyTable(req, mode, fields);
        updateRequestPreview();
      };
      row.appendChild(kindSel);
    }

    if (mode === "form-data" && f.kind === "file") {
      const cell = document.createElement("div");
      cell.className = "file-picker-cell";

      const pathIn = document.createElement("input");
      pathIn.className = "kv-input";
      pathIn.dataset.code = `body-form.${idx}.value`;
      pathIn.placeholder = "/path/to/file";
      pathIn.value = f.value;
      pathIn.oninput = () => {
        fields[idx].value = pathIn.value;
        serializeFormFieldsToReq(req, mode, fields);
        updateRequestPreview();
      };

      const browseBtn = document.createElement("button");
      browseBtn.type = "button";
      browseBtn.dataset.code = `body-form.${idx}.browse`;
      browseBtn.className = "btn btn-secondary btn-xs";
      browseBtn.textContent = "File...";
      browseBtn.onclick = async () => {
        if (!isTauri()) return showToast("Enter file path or run `npm run tauri dev` to pick file");
        const picked = await invoke<string | null>("pick_file");
        if (picked) {
          fields[idx].value = picked;
          pathIn.value = picked;
          serializeFormFieldsToReq(req, mode, fields);
          updateRequestPreview();
        }
      };

      cell.append(pathIn, browseBtn);
      row.appendChild(cell);
    } else {
      const vIn = document.createElement("input");
      vIn.className = "kv-input";
      vIn.dataset.code = `body-form.${idx}.value`;
      vIn.placeholder = "value";
      vIn.value = f.value;
      vIn.oninput = () => {
        fields[idx].value = vIn.value;
        serializeFormFieldsToReq(req, mode, fields);
        updateRequestPreview();
      };
      row.appendChild(vIn);
    }

    const del = document.createElement("button");
    del.type = "button";
    del.className = "icon-btn";
    del.dataset.code = `body-form.${idx}.delete`;
    del.textContent = "✕";
    del.onclick = () => {
      fields.splice(idx, 1);
      serializeFormFieldsToReq(req, mode, fields);
      renderFormBodyTable(req, mode, fields);
      updateRequestPreview();
    };
    row.appendChild(del);

    table.appendChild(row);
  });
}

function renderBodySection(req: ParsedRequest) {
  const isGql = req.headers.some(
    ([k, v]) => k.toLowerCase() === "x-request-type" && v.toLowerCase() === "graphql"
  );
  const formParsed = parseBodyToFormFields(req);

  if (formParsed.mode) {
    bodyTypeSelect.value = formParsed.mode;
    $("formBodyTable").classList.remove("hidden");
    $("addFormFieldBtn").classList.remove("hidden");
    $("formatBodyBtn").classList.add("hidden");
    bodyEditor.classList.add("hidden");
    renderFormBodyTable(req, formParsed.mode, formParsed.fields);
    return;
  }

  $("formBodyTable").classList.add("hidden");
  $("addFormFieldBtn").classList.add("hidden");
  $("formatBodyBtn").classList.remove("hidden");
  bodyEditor.classList.remove("hidden");

  const ct = req.headers.find(([k]) => k.toLowerCase() === "content-type")?.[1].toLowerCase() || "";
  if (isGql) bodyTypeSelect.value = "graphql";
  else if (ct.includes("application/json")) bodyTypeSelect.value = "json";
  else if (!req.body) bodyTypeSelect.value = "none";
  else if (req.body.trim().startsWith("{") || req.body.trim().startsWith("[")) bodyTypeSelect.value = "json";
  else bodyTypeSelect.value = "raw";
  bodyEditor.value = req.body ?? "";
}

// Variable Autocomplete (`{{...`)
let acTarget: HTMLInputElement | HTMLTextAreaElement | null = null;
let acStartIdx = -1;
let acItems: [string, string][] = [];
let acSelected = 0;

function hideVarAutocomplete() {
  varAutocomplete.classList.add("hidden");
  acTarget = null;
  acStartIdx = -1;
  acItems = [];
}

function applyVarAutocomplete(varName: string) {
  if (!acTarget || acStartIdx < 0) return;
  const el = acTarget;
  const cursor = el.selectionStart ?? el.value.length;
  const before = el.value.slice(0, acStartIdx);
  const after = el.value.slice(cursor);
  const suffix = after.startsWith("}}") ? "" : "}}";
  const inserted = `{{${varName}${suffix}`;
  el.value = before + inserted + after;
  const nextPos = before.length + inserted.length;
  el.setSelectionRange(nextPos, nextPos);
  el.dispatchEvent(new Event("input", { bubbles: true }));
  hideVarAutocomplete();
}

function renderVarAutocomplete(el: HTMLInputElement | HTMLTextAreaElement) {
  const cursor = el.selectionStart ?? el.value.length;
  const textBefore = el.value.slice(0, cursor);
  const openIdx = textBefore.lastIndexOf("{{");
  const closeIdx = textBefore.lastIndexOf("}}");
  if (openIdx === -1 || closeIdx > openIdx) {
    hideVarAutocomplete();
    return;
  }

  const query = textBefore.slice(openIdx + 2).toLowerCase();
  if (query.includes("\n") || query.includes(" ")) {
    hideVarAutocomplete();
    return;
  }

  const vars = resolveVarsMap();
  const matches = Object.entries(vars).filter(([k]) => k.toLowerCase().includes(query));
  if (matches.length === 0) {
    hideVarAutocomplete();
    return;
  }

  acTarget = el;
  acStartIdx = openIdx;
  acItems = matches;
  if (acSelected >= acItems.length) acSelected = 0;

  varAutocomplete.innerHTML = "";
  matches.forEach(([k, v], idx) => {
    const btn = document.createElement("button");
    btn.type = "button";
    btn.dataset.code = `suggest:${k}`;
    btn.className = "var-ac-item" + (idx === acSelected ? " active" : "");
    setHtml(btn, html`<span class="var-ac-key">{{${k}}}</span><span class="var-ac-val">${v}</span>`);
    btn.onmousedown = (e) => {
      e.preventDefault();
      applyVarAutocomplete(k);
    };
    varAutocomplete.appendChild(btn);
  });

  const rect = el.getBoundingClientRect();
  let topPos = rect.bottom + 4;
  if (el instanceof HTMLTextAreaElement) {
    const lineNum = textBefore.split("\n").length;
    const lineHeight = 20;
    topPos = rect.top + 12 + lineNum * lineHeight - el.scrollTop + 4;
  }
  varAutocomplete.style.left = `${Math.min(rect.left + 12, window.innerWidth - 260)}px`;
  varAutocomplete.style.top = `${Math.max(46, Math.min(topPos, window.innerHeight - 210))}px`;
  varAutocomplete.classList.remove("hidden");
}

document.addEventListener("input", (e) => {
  const t = e.target;
  if (
    t instanceof HTMLInputElement ||
    t instanceof HTMLTextAreaElement
  ) {
    if (t.id === "urlInput" || t.id === "bodyEditor" || t.classList.contains("kv-input")) {
      renderVarAutocomplete(t);
    }
  }
});

document.addEventListener("keydown", (e) => {
  if (varAutocomplete.classList.contains("hidden") || acItems.length === 0) return;
  if (e.key === "ArrowDown") {
    e.preventDefault();
    acSelected = (acSelected + 1) % acItems.length;
    if (acTarget) renderVarAutocomplete(acTarget);
  } else if (e.key === "ArrowUp") {
    e.preventDefault();
    acSelected = (acSelected - 1 + acItems.length) % acItems.length;
    if (acTarget) renderVarAutocomplete(acTarget);
  } else if (e.key === "Enter" || e.key === "Tab") {
    e.preventDefault();
    e.stopImmediatePropagation();
    applyVarAutocomplete(acItems[acSelected][0]);
  } else if (e.key === "Escape") {
    e.preventDefault();
    hideVarAutocomplete();
  }
}, true);

async function openRawModalForNode(node: CollectionNode) {
  let raw = "";
  if (isTauri() && activeWorkspace) {
    raw = await invoke<string>("read_http_file", {
      path: resolveFilePath(node.file_path),
    });
  } else {
    raw = serializeDocLocal(previewDocs[node.file_path] ?? currentDoc);
  }
  $("rawModalTitle").textContent = node.file_path;
  $("rawModalContent").textContent = raw;
  $("rawModal").classList.remove("hidden");
}

async function deleteRequestFromNode(node: CollectionNode, reqIndex: number) {
  if (isTauri() && activeWorkspace) {
    const content = await invoke<string>("read_http_file", {
      path: resolveFilePath(node.file_path),
    });
    const doc = await invoke<ParsedHttpFile>("parse_http_content", {
      content,
      filePath: node.file_path,
    });
    doc.requests.splice(reqIndex, 1);
    if (node.is_draft && doc.requests.length === 0) {
      await invoke("delete_http_file", { path: resolveFilePath(node.file_path) });
    } else {
      const updated = await invoke<string>("serialize_http_content", {
        parsed: doc,
        filePath: node.file_path,
      });
      await invoke("save_http_file", {
        path: resolveFilePath(node.file_path),
        content: updated,
      });
    }
  } else {
    const doc = previewDocs[node.file_path];
    if (!doc) return;
    doc.requests.splice(reqIndex, 1);
    if (node.is_draft && doc.requests.length === 0) delete previewDocs[node.file_path];
  }
  if (activeNode?.file_path === node.file_path) dropFromEditor(reqIndex);
  await loadWorkspaceContents();
  showToast("Request deleted");
}

/** A request was deleted from the open file: close it, or keep the open one in step. */
function dropFromEditor(reqIndex: number) {
  if (reqIndex === activeRequestIndex) return closeEditor();
  if (isTauri()) {
    const clean = !hasUnsavedChanges();
    currentDoc.requests.splice(reqIndex, 1);
    currentDoc.requests.forEach((r, i) => (r.index = i));
    if (clean) savedDoc = JSON.stringify(currentDoc);
  }
  if (reqIndex < activeRequestIndex) activeRequestIndex -= 1;
}

const responseEls = () =>
  [respStatus, respTime, respSize, responseBody, responseHeaders, $("responseTests"), $("respTestsBadge")];
const captureResponse = () => responseEls().map((el) => ({ el, markup: raw(el.innerHTML), cls: el.className }));
const emptyResponse = captureResponse().map(({ el, markup }) => ({ el, markup }));

// Someone without a GitHub picture keeps their initials.
document.addEventListener(
  "error",
  (e) => {
    if (e.target instanceof HTMLImageElement && e.target.closest(".avatar")) e.target.remove();
  },
  true
);

/** Preview mode edits its documents in place, so there is never anything to save. */
const hasUnsavedChanges = () =>
  isTauri() && !editorClosed && JSON.stringify(currentDoc) !== savedDoc;

/** Before replacing the open request: offer to save it. False means stay on it. */
async function leaveRequest(): Promise<boolean> {
  if (!hasUnsavedChanges()) return true;
  const name = getActiveReq().name || "This request";
  const choice = await askDialog("Save changes?", `"${name}" has changes that are not saved.`, [
    { value: "discard", label: "Don't Save" },
    { value: "save", label: "Save" },
  ]);
  if (choice === "discard") return true;
  if (choice !== "save") return false;
  try {
    await saveCurrentCollection();
  } catch (err) {
    showToast(`Could not save: ${String(err)}`);
  }
  // Still unsaved when saving failed, or when it first has to ask where to save.
  return !hasUnsavedChanges();
}

/** Close the open request without touching its file. */
function closeEditor() {
  activeNode = null;
  activeRequestIndex = 0;
  currentDoc = { file_vars: {}, collection_auth: [], requests: [] };
  savedDoc = JSON.stringify(currentDoc);
  editorClosed = true;
  for (const { el, markup } of emptyResponse) setHtml(el, markup);
  respStatus.className = "status-pill";
  renderVisualBuilder();
  renderSaveMenu();
  renderSidebarTree();
}

async function newRequest() {
  closeAllOverlays();
  if (!(await leaveRequest())) return;
  if (isTauri() && !activeWorkspace) {
    // Nowhere to keep a draft yet, so start one that is only on screen.
    closeEditor();
    editorClosed = false;
    renderVisualBuilder();
    savedDoc = JSON.stringify(currentDoc);
  } else {
    try {
      await createDraft();
    } catch (err) {
      return showToast(`Could not create a request: ${String(err)}`);
    }
  }
  urlInput.focus();
  urlInput.select();
}

async function duplicateRequestInNode(node: CollectionNode, reqIndex: number) {
  if (isTauri() && activeWorkspace) {
    const content = await invoke<string>("read_http_file", {
      path: resolveFilePath(node.file_path),
    });
    const doc = await invoke<ParsedHttpFile>("parse_http_content", {
      content,
      filePath: node.file_path,
    });
    const orig = doc.requests[reqIndex];
    if (!orig) return;
    doc.requests.push({ ...orig, index: doc.requests.length, name: `${orig.name} (copy)` });
    const updated = await invoke<string>("serialize_http_content", {
      parsed: doc,
      filePath: node.file_path,
    });
    await invoke("save_http_file", {
      path: resolveFilePath(node.file_path),
      content: updated,
    });
  } else {
    const doc = previewDocs[node.file_path];
    const orig = doc?.requests[reqIndex];
    if (!orig) return;
    doc.requests.push({ ...orig, index: doc.requests.length, name: `${orig.name} (copy)` });
  }
  await loadWorkspaceContents();
  showToast("Request duplicated");
}

function getActiveReq(): ParsedRequest {
  if (currentDoc.requests.length === 0) {
    currentDoc.requests.push({
      index: 0,
      name: "New Request",
      method: "GET",
      url: "https://httpbin.org/get",
      protocol: "Http",
      headers: [],
      body: null,
      start_line: 0,
    });
  }
  if (activeRequestIndex >= currentDoc.requests.length) activeRequestIndex = 0;
  return currentDoc.requests[activeRequestIndex];
}

function renderKVTable(
  containerId: string,
  rows: [string, string][],
  keyPlaceholder: string,
  valPlaceholder: string,
  onChange: (next: [string, string][]) => void
) {
  renderKVTableCore(containerId, rows, keyPlaceholder, valPlaceholder, onChange, () =>
    renderVisualBuilder()
  );
}

function stripAuthHeaders(headers: [string, string][]): [string, string][] {
  return headers.filter(([k]) => {
    const lk = k.toLowerCase();
    return (
      lk !== "authorization" &&
      lk !== "x-api-key" &&
      !lk.startsWith("x-auth-") &&
      !lk.startsWith("x-oauth2-") &&
      !lk.startsWith("x-digest-") &&
      !lk.startsWith("x-aws-")
    );
  });
}

function detectAuthMode(headers: [string, string][]): string {
  const getH = (name: string) =>
    headers.find(([k]) => k.toLowerCase() === name.toLowerCase())?.[1] ?? "";
  const authHeader = headers.find(([k]) => k.toLowerCase() === "authorization");
  const apiKeyHeader = headers.find(([k]) => k.toLowerCase() === "x-api-key");
  const xAuthType = getH("x-auth-type").toLowerCase();

  if (xAuthType === "oauth2") return "oauth2";
  if (xAuthType === "digest") return "digest";
  if (xAuthType === "aws-sigv4") return "awssigv4";
  if (authHeader) {
    if (authHeader[1].startsWith("Bearer ")) return "bearer";
    if (authHeader[1].startsWith("Basic ")) return "basic";
  }
  if (apiKeyHeader) return "apikey";
  return "none";
}

function initAuthHeadersForMode(headers: [string, string][], mode: string): [string, string][] {
  const next = stripAuthHeaders(headers);
  if (mode === "bearer") next.push(["Authorization", "Bearer "]);
  else if (mode === "basic") next.push(["Authorization", "Basic Og=="]);
  else if (mode === "apikey") next.push(["X-API-Key", ""]);
  else if (mode === "oauth2") next.push(["X-Auth-Type", "OAuth2"]);
  else if (mode === "digest") next.push(["X-Auth-Type", "Digest"]);
  else if (mode === "awssigv4") {
    next.push(["X-Auth-Type", "AWS-SigV4"]);
    next.push(["X-Aws-Region", "us-east-1"]);
    next.push(["X-Aws-Service", "execute-api"]);
  }
  return next;
}

function renderAuthFieldsInto(
  container: HTMLElement,
  headersRef: () => [string, string][],
  mode: string,
  onHeadersUpdated: (next: [string, string][]) => void,
  idPrefix: string
) {
  const headers = headersRef();
  const getH = (name: string) =>
    headers.find(([k]) => k.toLowerCase() === name.toLowerCase())?.[1] ?? "";
  const authHeader = headers.find(([k]) => k.toLowerCase() === "authorization");
  const apiKeyHeader = headers.find(([k]) => k.toLowerCase() === "x-api-key");

  container.innerHTML = "";
  const setHeader = (key: string, val: string) => {
    const next = headersRef().filter(([k]) => k.toLowerCase() !== key.toLowerCase());
    if (val) next.push([key, val]);
    onHeadersUpdated(next);
  };
  const pid = (name: string) => `${idPrefix}_${name}`;
  const code = (name: string) => `${idPrefix}-auth.${name}`;

  if (mode === "bearer") {
    const token = authHeader ? authHeader[1].slice(7) : "";
    setHtml(container, html`
      <div class="field-group">
        <label>Bearer Token</label>
        <input data-code="${code("token")}" id="${pid("bearerInput")}" class="kv-input" type="text" value="${token}" placeholder="{{token}} or eyJ..." />
      </div>`);
    $<HTMLInputElement>(pid("bearerInput")).oninput = (e) => {
      const val = (e.target as HTMLInputElement).value;
      setHeader("Authorization", val ? `Bearer ${val}` : "");
    };
  } else if (mode === "basic") {
    let user = "";
    let pass = "";
    if (authHeader) {
      try {
        const decoded = atob(authHeader[1].slice(6));
        const sep = decoded.indexOf(":");
        user = sep === -1 ? decoded : decoded.slice(0, sep);
        pass = sep === -1 ? "" : decoded.slice(sep + 1);
      } catch {
        // ignore
      }
    }
    setHtml(container, html`
      <div class="field-group">
        <label>Username</label>
        <input data-code="${code("user")}" id="${pid("basicUser")}" class="kv-input" type="text" value="${user}" />
      </div>
      <div class="field-group">
        <label>Password</label>
        <input data-code="${code("password")}" id="${pid("basicPass")}" class="kv-input" type="password" value="${pass}" />
      </div>`);
    const updateBasic = () => {
      const u = $<HTMLInputElement>(pid("basicUser")).value;
      const p = $<HTMLInputElement>(pid("basicPass")).value;
      setHeader("Authorization", u || p ? `Basic ${btoa(`${u}:${p}`)}` : "");
    };
    $<HTMLInputElement>(pid("basicUser")).oninput = updateBasic;
    $<HTMLInputElement>(pid("basicPass")).oninput = updateBasic;
  } else if (mode === "apikey") {
    const val = apiKeyHeader ? apiKeyHeader[1] : "";
    setHtml(container, html`
      <div class="field-group">
        <label>X-API-Key</label>
        <input data-code="${code("api-key")}" id="${pid("apiKeyInput")}" class="kv-input" type="text" value="${val}" placeholder="{{apiKey}}" />
      </div>`);
    $<HTMLInputElement>(pid("apiKeyInput")).oninput = (e) => {
      setHeader("X-API-Key", (e.target as HTMLInputElement).value);
    };
  } else if (mode === "oauth2") {
    const authUrl = getH("x-oauth2-auth-url");
    const tokenUrl = getH("x-oauth2-token-url");
    const clientId = getH("x-oauth2-client-id");
    const clientSecret = getH("x-oauth2-client-secret");
    const scope = getH("x-oauth2-scope");
    const accessToken = getH("x-oauth2-access-token");

    setHtml(container, html`
      <div class="field-group">
        <label>Auth URL (for PKCE Browser Login)</label>
        <input data-code="${code("auth-url")}" id="${pid("oaAuthUrl")}" class="kv-input" type="text" value="${authUrl}" placeholder="https://auth.example.com/authorize" />
      </div>
      <div class="field-group">
        <label>Token URL</label>
        <input data-code="${code("token-url")}" id="${pid("oaTokenUrl")}" class="kv-input" type="text" value="${tokenUrl}" placeholder="https://auth.example.com/oauth/token" />
      </div>
      <div class="field-group">
        <label>Client ID</label>
        <input data-code="${code("client-id")}" id="${pid("oaClientId")}" class="kv-input" type="text" value="${clientId}" placeholder="{{clientId}}" />
      </div>
      <div class="field-group">
        <label>Client Secret (Client Credentials)</label>
        <input data-code="${code("client-secret")}" id="${pid("oaClientSecret")}" class="kv-input" type="password" value="${clientSecret}" placeholder="{{clientSecret}}" />
      </div>
      <div class="field-group">
        <label>Scope</label>
        <input data-code="${code("scope")}" id="${pid("oaScope")}" class="kv-input" type="text" value="${scope}" placeholder="read write" />
      </div>
      <div class="field-group">
        <label>Access Token (auto-filled or cached)</label>
        <input data-code="${code("access-token")}" id="${pid("oaAccessToken")}" class="kv-input" type="text" value="${accessToken}" placeholder="Auto-fetched on Send or click button below" />
      </div>
      <div class="modal-actions" style="justify-content:flex-start;margin-top:4px">
        <button data-code="${code("fetch-token")}" id="${pid("oaFetchBtn")}" class="btn btn-secondary btn-xs" type="button">Get Client Token</button>
        <button data-code="${code("authorize")}" id="${pid("oaPkceBtn")}" class="btn btn-primary btn-xs" type="button">Authorize (PKCE)</button>
      </div>`);

    $<HTMLInputElement>(pid("oaAuthUrl")).oninput = (e) => setHeader("X-OAuth2-Auth-Url", (e.target as HTMLInputElement).value);
    $<HTMLInputElement>(pid("oaTokenUrl")).oninput = (e) => setHeader("X-OAuth2-Token-Url", (e.target as HTMLInputElement).value);
    $<HTMLInputElement>(pid("oaClientId")).oninput = (e) => setHeader("X-OAuth2-Client-Id", (e.target as HTMLInputElement).value);
    $<HTMLInputElement>(pid("oaClientSecret")).oninput = (e) => setHeader("X-OAuth2-Client-Secret", (e.target as HTMLInputElement).value);
    $<HTMLInputElement>(pid("oaScope")).oninput = (e) => setHeader("X-OAuth2-Scope", (e.target as HTMLInputElement).value);
    $<HTMLInputElement>(pid("oaAccessToken")).oninput = (e) => setHeader("X-OAuth2-Access-Token", (e.target as HTMLInputElement).value);

    $(pid("oaFetchBtn")).onclick = async () => {
      if (!isTauri()) return showToast("Run desktop app to fetch OAuth2 token");
      try {
        const vars = resolveVarsMap();
        const tok = await invoke<string>("oauth2_fetch_token", {
          tokenUrl: interpolateText($<HTMLInputElement>(pid("oaTokenUrl")).value, vars),
          clientId: interpolateText($<HTMLInputElement>(pid("oaClientId")).value, vars),
          clientSecret: interpolateText($<HTMLInputElement>(pid("oaClientSecret")).value, vars),
          scope: interpolateText($<HTMLInputElement>(pid("oaScope")).value, vars) || null,
        });
        $<HTMLInputElement>(pid("oaAccessToken")).value = tok;
        setHeader("X-OAuth2-Access-Token", tok);
        showToast("OAuth2 token acquired");
      } catch (e) {
        showToast(String(e));
      }
    };

    $(pid("oaPkceBtn")).onclick = async () => {
      if (!isTauri()) return showToast("Run desktop app for PKCE browser login");
      try {
        const vars = resolveVarsMap();
        const tok = await invoke<string>("oauth2_pkce_authorize", {
          authUrl: interpolateText($<HTMLInputElement>(pid("oaAuthUrl")).value, vars),
          tokenUrl: interpolateText($<HTMLInputElement>(pid("oaTokenUrl")).value, vars),
          clientId: interpolateText($<HTMLInputElement>(pid("oaClientId")).value, vars),
          scope: interpolateText($<HTMLInputElement>(pid("oaScope")).value, vars) || null,
        });
        $<HTMLInputElement>(pid("oaAccessToken")).value = tok;
        setHeader("X-OAuth2-Access-Token", tok);
        showToast("PKCE authorization complete");
      } catch (e) {
        showToast(String(e));
      }
    };
  } else if (mode === "digest") {
    const user = getH("x-digest-username");
    const pass = getH("x-digest-password");
    setHtml(container, html`
      <div class="field-group">
        <label>Digest Username</label>
        <input data-code="${code("user")}" id="${pid("digUser")}" class="kv-input" type="text" value="${user}" placeholder="username" />
      </div>
      <div class="field-group">
        <label>Digest Password</label>
        <input data-code="${code("password")}" id="${pid("digPass")}" class="kv-input" type="password" value="${pass}" placeholder="{{digestPass}}" />
      </div>`);
    $<HTMLInputElement>(pid("digUser")).oninput = (e) => setHeader("X-Digest-Username", (e.target as HTMLInputElement).value);
    $<HTMLInputElement>(pid("digPass")).oninput = (e) => setHeader("X-Digest-Password", (e.target as HTMLInputElement).value);
  } else if (mode === "awssigv4") {
    const accessKey = getH("x-aws-access-key");
    const secretKey = getH("x-aws-secret-key");
    const region = getH("x-aws-region") || "us-east-1";
    const service = getH("x-aws-service") || "execute-api";
    const sessionToken = getH("x-aws-session-token");

    setHtml(container, html`
      <div class="field-group">
        <label>Access Key ID</label>
        <input data-code="${code("access-key")}" id="${pid("awsKey")}" class="kv-input" type="text" value="${accessKey}" placeholder="{{awsAccessKey}}" />
      </div>
      <div class="field-group">
        <label>Secret Access Key</label>
        <input data-code="${code("secret-key")}" id="${pid("awsSecret")}" class="kv-input" type="password" value="${secretKey}" placeholder="{{awsSecretKey}}" />
      </div>
      <div class="field-group">
        <label>AWS Region</label>
        <input data-code="${code("region")}" id="${pid("awsRegion")}" class="kv-input" type="text" value="${region}" placeholder="us-east-1" />
      </div>
      <div class="field-group">
        <label>Service Name</label>
        <input data-code="${code("service")}" id="${pid("awsService")}" class="kv-input" type="text" value="${service}" placeholder="execute-api" />
      </div>
      <div class="field-group">
        <label>Session Token (optional)</label>
        <input data-code="${code("session-token")}" id="${pid("awsToken")}" class="kv-input" type="text" value="${sessionToken}" placeholder="{{awsSessionToken}}" />
      </div>`);
    $<HTMLInputElement>(pid("awsKey")).oninput = (e) => setHeader("X-Aws-Access-Key", (e.target as HTMLInputElement).value);
    $<HTMLInputElement>(pid("awsSecret")).oninput = (e) => setHeader("X-Aws-Secret-Key", (e.target as HTMLInputElement).value);
    $<HTMLInputElement>(pid("awsRegion")).oninput = (e) => setHeader("X-Aws-Region", (e.target as HTMLInputElement).value);
    $<HTMLInputElement>(pid("awsService")).oninput = (e) => setHeader("X-Aws-Service", (e.target as HTMLInputElement).value);
    $<HTMLInputElement>(pid("awsToken")).oninput = (e) => setHeader("X-Aws-Session-Token", (e.target as HTMLInputElement).value);
  } else {
    setHtml(container, html`<div class="empty-hint">No authorization configured.</div>`);
  }
}

function renderAuthPanel(req: ParsedRequest) {
  if (req.inherit_auth) {
    authTypeSelect.value = "inherit";
    const colAuth = currentDoc.collection_auth ?? [];
    const colMode = detectAuthMode(colAuth);
    const labelMap: Record<string, string> = {
      none: "No Auth configured on this collection yet.",
      bearer: "Bearer Token",
      basic: "Basic Auth",
      apikey: "API Key",
      oauth2: "OAuth 2.0",
      digest: "Digest Auth",
      awssigv4: "AWS SigV4",
    };
    const statusText =
      colMode === "none"
        ? labelMap.none
        : html`Inheriting <b>${labelMap[colMode] || colMode}</b> from collection.`;
    setHtml(authFields, html`
      <div class="runner-summary" style="justify-content:space-between">
        <span>${statusText}</span>
        <button data-code="req-auth.edit-collection" id="openColAuthFromReqBtn" class="btn btn-secondary btn-xs" type="button">Configure Collection Auth</button>
      </div>`);
    $("openColAuthFromReqBtn").onclick = () => {
      if (activeNode) openCollectionAuthModal(activeNode);
      else showToast("Select a collection first");
    };
    return;
  }

  const mode = detectAuthMode(req.headers);
  authTypeSelect.value = mode;
  renderAuthFieldsInto(
    authFields,
    () => req.headers,
    mode,
    (next) => {
      req.headers = next;
      renderHeadersCount(req);
      updateRequestPreview();
    },
    "req"
  );
}

let colAuthTargetNode: CollectionNode | null = null;
let colAuthDoc: ParsedHttpFile | null = null;
let colAuthDraftHeaders: [string, string][] = [];

async function openCollectionAuthModal(node: CollectionNode) {
  colAuthTargetNode = node;
  $("collectionAuthTitle").textContent = `Collection Auth — ${node.display_name}`;
  if (activeNode && activeNode.file_path === node.file_path) {
    colAuthDoc = currentDoc;
  } else if (isTauri() && activeWorkspace) {
    const content = await invoke<string>("read_http_file", {
      path: `${activeWorkspace}/${node.file_path}`,
    });
    colAuthDoc = await invoke<ParsedHttpFile>("parse_http_content", {
      content,
      filePath: node.file_path,
    });
  } else {
    colAuthDoc = previewDocs[node.file_path] || currentDoc;
  }
  colAuthDraftHeaders = [...(colAuthDoc.collection_auth ?? [])];
  const sel = $<HTMLSelectElement>("colAuthTypeSelect");
  const mode = detectAuthMode(colAuthDraftHeaders);
  sel.value = mode;
  renderAuthFieldsInto(
    $("colAuthFields"),
    () => colAuthDraftHeaders,
    mode,
    (next) => {
      colAuthDraftHeaders = next;
    },
    "col"
  );
  $("collectionAuthModal").classList.remove("hidden");
}

$<HTMLSelectElement>("colAuthTypeSelect").onchange = () => {
  const mode = $<HTMLSelectElement>("colAuthTypeSelect").value;
  colAuthDraftHeaders = initAuthHeadersForMode(colAuthDraftHeaders, mode);
  renderAuthFieldsInto(
    $("colAuthFields"),
    () => colAuthDraftHeaders,
    mode,
    (next) => {
      colAuthDraftHeaders = next;
    },
    "col"
  );
};

$("saveColAuthBtn").onclick = async () => {
  if (!colAuthDoc || !colAuthTargetNode) return;
  colAuthDoc.collection_auth = colAuthDraftHeaders;
  if (isTauri() && activeWorkspace) {
    const updated = await invoke<string>("serialize_http_content", {
      parsed: colAuthDoc,
      filePath: colAuthTargetNode.file_path,
    });
    await invoke("save_http_file", {
      path: `${activeWorkspace}/${colAuthTargetNode.file_path}`,
      content: updated,
    });
  }
  if (activeNode && activeNode.file_path === colAuthTargetNode.file_path) {
    currentDoc.collection_auth = colAuthDraftHeaders;
    renderAuthPanel(getActiveReq());
    updateRequestPreview();
  }
  $("collectionAuthModal").classList.add("hidden");
  showToast("Collection Auth saved");
};

function renderHeadersCount(req: ParsedRequest) {
  $("headersCount").textContent = req.headers.length ? `(${req.headers.length})` : "";
}

function renderVisualBuilder() {
  document.querySelector(".request-pane")!.classList.toggle("no-request", editorClosed);
  $("emptyAddWorkspaceBtn").classList.toggle("hidden", (Boolean(activeWorkspace) && !isAnonymous()) || !isTauri());
  if (editorClosed) return updateRequestPreview();
  const req = getActiveReq();
  reqNameInput.value = req.name;
  activeCollectionLabel.textContent = activeNode?.display_name ?? "Scratch";

  setMethodUI(req.method);
  urlInput.value = req.url;

  const [, params] = parseQueryFromUrl(req.url);
  $("paramsCount").textContent = params.length ? `(${params.length})` : "";
  renderKVTable("paramsTable", params, "param", "value", (next) => {
    req.url = buildUrlWithQuery(req.url, next);
    urlInput.value = req.url;
    $("paramsCount").textContent = next.length ? `(${next.length})` : "";
  });

  renderAuthPanel(req);
  renderHeadersCount(req);
  renderKVTable("headersTable", req.headers, "Header", "Value", (next) => {
    req.headers = next;
    renderHeadersCount(req);
  });

  renderBodySection(req);

  // Tests & Extract
  const asserts = (req.asserts ?? []) as string[];
  const extracts = (req.extracts ?? []) as [string, string][];
  const hasHandler = () => (req.response_handler ?? "").trim() !== "";
  const countTests = () =>
    (req.asserts?.length ?? 0) + (req.extracts?.length ?? 0) + (hasHandler() ? 1 : 0);
  const totalRules = countTests();
  $("testsCount").textContent = totalRules ? `(${totalRules})` : "";

  const handlerEditor = $<HTMLTextAreaElement>("responseHandlerEditor");
  handlerEditor.value = req.response_handler ?? "";
  handlerEditor.oninput = () => {
    req.response_handler = handlerEditor.value.trim() === "" ? null : handlerEditor.value;
    const cnt = countTests();
    $("testsCount").textContent = cnt ? `(${cnt})` : "";
  };

  const assertRows = asserts.map((r, i) => [`#${i + 1}`, r] as [string, string]);
  renderKVTable("assertsTable", assertRows, "#", "status == 200", (next) => {
    req.asserts = next.map(([, rule]) => rule).filter((r) => r.trim() !== "");
    const cnt = countTests();
    $("testsCount").textContent = cnt ? `(${cnt})` : "";
  });

  renderKVTable("extractsTable", extracts, "varName", "json.token", (next) => {
    req.extracts = next.filter(([k]) => k.trim() !== "");
    const cnt = countTests();
    $("testsCount").textContent = cnt ? `(${cnt})` : "";
  });

  const varEntries = Object.entries(currentDoc.file_vars) as [string, string][];
  $("varsCount").textContent = varEntries.length ? `(${varEntries.length})` : "";
  renderKVTable("varsTable", varEntries, "variable", "value", (next) => {
    const obj: Record<string, string> = {};
    for (const [k, v] of next) if (k.trim()) obj[k.trim()] = v;
    currentDoc.file_vars = obj;
    $("varsCount").textContent = Object.keys(obj).length ? `(${Object.keys(obj).length})` : "";
    updateRequestPreview();
  });
  updateRequestPreview();
}

function buildPreviewTree(): CollectionNode[] {
  return Object.entries(previewDocs).map(([file_path, doc]) => ({
    display_name: file_path.replace(/\.http\.tmp$/, "").replace(/\.http$/, ""),
    file_path,
    is_draft: file_path.endsWith(".http.tmp"),
    requests: doc.requests.map((r, idx) => ({
      index: idx,
      name: r.name,
      method: r.method,
      url: r.url,
      author: file_path.endsWith(".http.tmp")
        ? "Local Draft"
        : idx === 0
          ? "TonyH"
          : "Minh Nguyen",
      author_email: idx === 0 ? "tony@example.com" : "minh@example.com",
      updated_at: idx === 0 ? "2 hours ago" : "10 mins ago",
    })),
  }));
}

const collapsedCollections = new Set<string>();
const collapsedVariants = new Set<string>();

async function addVariantToRequest(node: CollectionNode, reqIndex: number) {
  const makeVariant = (orig: ParsedRequest, newIndex: number): ParsedRequest => {
    const base = getVariantBaseName(orig.name);
    return {
      ...orig,
      index: newIndex,
      name: `${base} (Variant ${newIndex + 1})`,
    };
  };

  if (isTauri() && activeWorkspace) {
    const content = await invoke<string>("read_http_file", {
      path: resolveFilePath(node.file_path),
    });
    const doc = await invoke<ParsedHttpFile>("parse_http_content", {
      content,
      filePath: node.file_path,
    });
    const orig = doc.requests[reqIndex];
    if (!orig) return;
    doc.requests.push(makeVariant(orig, doc.requests.length));
    const updated = await invoke<string>("serialize_http_content", {
      parsed: doc,
      filePath: node.file_path,
    });
    await invoke("save_http_file", {
      path: resolveFilePath(node.file_path),
      content: updated,
    });
  } else {
    const doc = previewDocs[node.file_path];
    const orig = doc?.requests[reqIndex];
    if (!orig) return;
    doc.requests.push(makeVariant(orig, doc.requests.length));
  }
  await loadWorkspaceContents();
  const refreshed = treeNodes.find((n) => n.file_path === node.file_path);
  if (refreshed) await selectRequest(refreshed, refreshed.requests.length - 1);
  showToast("Added request variant");
}

function renderSidebarTree() {
  const filter = sidebarFilter.value.trim().toLowerCase();
  collectionsTree.innerHTML = "";
  draftsTree.innerHTML = "";

  const collections = treeNodes.filter((n) => !n.is_draft);
  const drafts = treeNodes.filter((n) => n.is_draft);

  if (collections.length === 0) {
    const hint = treeUnreadable ? "This folder could not be read" : "No collections yet";
    setHtml(collectionsTree, html`<div class="empty-hint">${hint}</div>`);
  }
  if (drafts.length === 0) {
    setHtml(draftsTree, html`<div class="empty-hint">No drafts</div>`);
  }

  for (const node of collections) {
    const group = document.createElement("div");
    const isCollapsed = collapsedCollections.has(node.file_path) && !filter;
    group.className = "collection-group" + (isCollapsed ? " collapsed" : "");

    // Drop target: drop any request (from another collection or draft) onto this collection
    group.ondragover = (e) => {
      e.preventDefault();
      group.classList.add("drag-over");
    };
    group.ondragleave = () => group.classList.remove("drag-over");
    group.ondrop = async (e) => {
      e.preventDefault();
      group.classList.remove("drag-over");
      const raw = e.dataTransfer?.getData("application/json");
      if (!raw) return;
      const payload = JSON.parse(raw) as {
        source_file: string;
        request_index: number;
        is_source_draft: boolean;
      };
      if (payload.source_file === node.file_path) return;
      await handleMoveRequest(
        payload.source_file,
        payload.request_index,
        node.file_path,
        payload.is_source_draft
      );
    };

    const header = document.createElement("div");
    header.className = "collection-header";
    header.dataset.code = `tree.toggle:${node.file_path}`;
    const caret = isCollapsed ? "▸" : "▾";
    setHtml(header, html`<span class="collection-title"><span class="col-caret">${caret}</span>📁 ${node.display_name}</span>`);
    header.onclick = () => {
      if (collapsedCollections.has(node.file_path)) {
        collapsedCollections.delete(node.file_path);
      } else {
        collapsedCollections.add(node.file_path);
      }
      renderSidebarTree();
    };
    header.oncontextmenu = (e) => {
      e.preventDefault();
      e.stopPropagation();
      const items: HTMLElement[] = [
        makeCtxBtn("run", "▶ Run Collection", () => runCollectionModal(node)),
        makeCtxBtn("load-test", "Load Test", () => loadTestModal(node)),
        makeCtxBtn("new-request", "+ New Request", () => addRequestToCollection(node)),
        makeCtxBtn("auth", "🔑 Collection Auth", () => openCollectionAuthModal(node)),
        makeCtxBtn("raw", "View Raw .http", () => openRawModalForNode(node)),
        makeCtxSep(),
        makeCtxBtn("export", "Export Collection (.bid)", () =>
          exportBidFiles([node.file_path], `${node.display_name}.bid`)
        ),
        makeCtxBtn("import", "Import Collection (.bid)", () => runImportBidDialog()),
        makeCtxSep(),
        makeCtxBtn(
          "delete-collection",
          "Delete Collection",
          async () => {
            if (isTauri() && activeWorkspace) {
              await invoke("delete_http_file", { path: `${activeWorkspace}/${node.file_path}` });
            } else {
              delete previewDocs[node.file_path];
            }
            if (activeNode?.file_path === node.file_path) closeEditor();
            await loadWorkspaceContents();
            showToast(`Deleted ${node.display_name}`);
          },
          true
        ),
      ];
      showContextMenu(e.clientX, e.clientY, items);
    };

    const addBtn = document.createElement("button");
    addBtn.className = "icon-btn";
    addBtn.dataset.code = `tree.add:${node.file_path}`;
    addBtn.textContent = "+";
    addBtn.title = "Add request to collection";
    addBtn.onclick = async (e) => {
      e.stopPropagation();
      await addRequestToCollection(node);
    };
    header.appendChild(addBtn);
    group.appendChild(header);

    const items = document.createElement("div");
    items.className = "collection-items";
    const visibleReqs = node.requests.filter(
      (req) =>
        !filter ||
        req.name.toLowerCase().includes(filter) ||
        node.display_name.toLowerCase().includes(filter)
    );

    // Group requests with identical base name (e.g. "Create User (Default)", "Create User (Admin)")
    const buckets = new Map<string, CollectionRequestItem[]>();
    for (const r of visibleReqs) {
      const base = getVariantBaseName(r.name);
      const list = buckets.get(base) ?? [];
      list.push(r);
      buckets.set(base, list);
    }

    for (const [baseName, groupReqs] of buckets.entries()) {
      if (groupReqs.length === 1) {
        items.appendChild(createRequestRow(node, groupReqs[0]));
      } else {
        const vKey = `${node.file_path}::${baseName}`;
        const vCollapsed = collapsedVariants.has(vKey) && !filter;
        const vGroup = document.createElement("div");
        vGroup.className = "variant-group" + (vCollapsed ? " collapsed" : "");

        const vHeader = document.createElement("div");
        vHeader.className = "variant-header";
        vHeader.dataset.code = `tree.toggle:${vKey}`;
        setHtml(vHeader, html`
          <span class="req-item-left">
            <span class="col-caret">${vCollapsed ? "▸" : "▾"}</span>
            <span class="method-tag method-${groupReqs[0].method}">${groupReqs[0].method}</span>
            <span class="req-item-name">${baseName}</span>
          </span>
          <span class="variant-count-badge">${groupReqs.length}</span>
        `);
        vHeader.onclick = () => {
          if (collapsedVariants.has(vKey)) collapsedVariants.delete(vKey);
          else collapsedVariants.add(vKey);
          renderSidebarTree();
        };
        vGroup.appendChild(vHeader);

        const vChildren = document.createElement("div");
        vChildren.className = "variant-children";
        for (const req of groupReqs) {
          vChildren.appendChild(createRequestRow(node, req));
        }
        vGroup.appendChild(vChildren);
        items.appendChild(vGroup);
      }
    }
    group.appendChild(items);
    collectionsTree.appendChild(group);
  }

  for (const node of drafts) {
    for (const req of node.requests) {
      if (filter && !req.name.toLowerCase().includes(filter)) continue;
      draftsTree.appendChild(createRequestRow(node, req));
    }
  }
}

function createRequestRow(node: CollectionNode, req: CollectionRequestItem): HTMLElement {
  const row = document.createElement("div");
  const isActive = activeNode?.file_path === node.file_path && activeRequestIndex === req.index;
  row.className = "req-item" + (isActive ? " active" : "");
  row.dataset.code = `tree.open:${node.file_path}#${req.index}`;
  row.draggable = true;

  row.ondragstart = (e) => {
    e.dataTransfer?.setData(
      "application/json",
      JSON.stringify({
        source_file: node.file_path,
        request_index: req.index,
        is_source_draft: node.is_draft,
      })
    );
  };

  row.onclick = async () => {
    if (await leaveRequest()) await selectRequest(node, req.index);
  };
  row.oncontextmenu = (e) => {
    e.preventDefault();
    e.stopPropagation();
    const items: HTMLElement[] = [
      makeCtxBtn("raw", "View Raw .http", () => openRawModalForNode(node)),
      makeCtxBtn("add-variant", "Add Variant", () => addVariantToRequest(node, req.index)),
      makeCtxBtn("duplicate", "Duplicate", () => duplicateRequestInNode(node, req.index)),
      makeCtxBtn("load-test", "Load Test", () => loadTestModal(node, req)),
      makeCtxSep(),
      makeCtxBtn("delete-request", "Delete Request", () => deleteRequestFromNode(node, req.index), true),
    ];
    showContextMenu(e.clientX, e.clientY, items);
  };

  const left = document.createElement("div");
  left.className = "req-item-left";
  setHtml(left, html`<span class="method-tag method-${req.method}">${req.method}</span><span class="req-item-name">${req.name}</span>`);
  row.appendChild(left);

  if (req.author && !node.is_draft) {
    const authWrap = document.createElement("span");
    authWrap.className = "req-author-wrap";
    setHtml(authWrap, html`${avatarHtml(req.author, req.author_email)}<span class="req-author">${req.author}</span>`);
    row.appendChild(authWrap);
  }

  if (node.is_draft) {
    const del = document.createElement("button");
    del.className = "icon-btn";
    del.textContent = "✕";
    del.title = "Delete draft";
    del.dataset.code = `tree.delete-draft:${node.file_path}`;
    del.onclick = async (e) => {
      e.stopPropagation();
      if (isTauri() && activeWorkspace) {
        await invoke("delete_http_file", { path: resolveFilePath(node.file_path) });
      } else {
        delete previewDocs[node.file_path];
      }
      if (activeNode?.file_path === node.file_path) closeEditor();
      await loadWorkspaceContents();
    };
    row.appendChild(del);
  }

  return row;
}

async function handleMoveRequest(
  sourceFile: string,
  requestIndex: number,
  targetFile: string,
  isSourceDraft: boolean
) {
  if (isTauri() && activeWorkspace) {
    await invoke("move_request", {
      workspacePath: activeWorkspace,
      sourceFile,
      requestIndex,
      targetFile,
      isSourceDraft,
    });
  } else {
    const src = previewDocs[sourceFile];
    if (!src) return;
    const tgt = previewDocs[targetFile] || { file_vars: {}, collection_auth: [], requests: [] };
    previewDocs[targetFile] = tgt;
    const [moved] = src.requests.splice(requestIndex, 1);
    if (!moved) return;
    tgt.requests.push(moved);
    if (isSourceDraft && src.requests.length === 0) {
      delete previewDocs[sourceFile];
    }
  }
  await loadWorkspaceContents();
  const targetNode = treeNodes.find((n) => n.file_path === targetFile);
  if (targetNode) {
    await selectRequest(targetNode, targetNode.requests.length - 1);
  }
  showToast(`Moved request to ${targetFile.replace(/\.http$/, "")}`);
}

async function addRequestToCollection(node: CollectionNode) {
  if (isTauri() && activeWorkspace) {
    const content = await invoke<string>("read_http_file", {
      path: `${activeWorkspace}/${node.file_path}`,
    });
    const doc = await invoke<ParsedHttpFile>("parse_http_content", {
      content,
      filePath: node.file_path,
    });
    doc.requests.push({
      index: doc.requests.length,
      name: `Request ${doc.requests.length + 1}`,
      method: "GET",
      url: "https://httpbin.org/get",
      protocol: "Http",
      headers: [],
      body: null,
      start_line: 0,
    });
    const updated = await invoke<string>("serialize_http_content", {
      parsed: doc,
      filePath: node.file_path,
    });
    await invoke("save_http_file", {
      path: `${activeWorkspace}/${node.file_path}`,
      content: updated,
    });
  } else {
    const doc = previewDocs[node.file_path];
    doc.requests.push({
      index: doc.requests.length,
      name: `Request ${doc.requests.length + 1}`,
      method: "GET",
      url: "https://httpbin.org/get",
      protocol: "Http",
      headers: [],
      body: null,
      start_line: 0,
    });
  }
  await loadWorkspaceContents();
  const refreshed = treeNodes.find((n) => n.file_path === node.file_path);
  if (refreshed) await selectRequest(refreshed, refreshed.requests.length - 1);
}

async function selectRequest(node: CollectionNode, reqIndex: number) {
  const fileChanged = activeNode?.file_path !== node.file_path;
  activeNode = node;
  activeRequestIndex = reqIndex;

  if (isTauri() && activeWorkspace) {
    const content = await invoke<string>("read_http_file", {
      path: resolveFilePath(node.file_path),
    });
    currentDoc = await invoke<ParsedHttpFile>("parse_http_content", {
      content,
      filePath: node.file_path,
    });
    if (fileChanged) await refreshEnvironments();
  } else {
    currentDoc = previewDocs[node.file_path];
  }

  editorClosed = false;

  const reqMeta = node.requests[reqIndex];
  if (reqMeta?.author && !node.is_draft) {
    const timePart = reqMeta.updated_at ? ` · ${reqMeta.updated_at}` : "";
    setHtml(reqAuthorBadge, html`${avatarHtml(reqMeta.author, reqMeta.author_email)}<span>${reqMeta.author}${timePart}</span>`);
    reqAuthorBadge.classList.remove("hidden");
  } else {
    reqAuthorBadge.classList.add("hidden");
  }
  activeCollectionLabel.classList.add("clickable");
  activeCollectionLabel.title = node.is_draft
    ? "Draft — click to move to a Collection"
    : "Click to move request to another Collection";
  renderSaveMenu();

  renderVisualBuilder();
  savedDoc = JSON.stringify(currentDoc);
  renderSidebarTree();
  rememberPlace();
}

function renderEnvDropdown(names: string[], preferred?: string) {
  if (preferred === "") {
    activeEnvName = "";
  } else if (preferred !== undefined) {
    activeEnvName = names.includes(preferred) ? preferred : names[0] || "";
  } else if (activeEnvName && !names.includes(activeEnvName)) {
    activeEnvName = names[0] || "";
  } else if (!activeEnvName && names.length > 0 && preferred === undefined) {
    activeEnvName = names.includes("dev") ? "dev" : names[0];
  }
  envDropdown.setLabel(activeEnvName || "-- No Env --");
  $("envTrigger").classList.toggle("is-empty", activeEnvName === "");

  const selectEnv = (name: string) => {
    activeEnvName = name;
    renderEnvDropdown(names, name);
    updateRequestPreview();
    if (acTarget) renderVarAutocomplete(acTarget);
  };

  envDropdown.setOptions([
    {
      value: "",
      code: "env.select:none",
      label: "-- No Env --",
      active: activeEnvName === "",
      className: "ctx-muted",
      onSelect: () => selectEnv(""),
    },
    ...names.map((n) => ({
      value: n,
      code: `env.select:${n}`,
      label: n,
      active: activeEnvName === n,
      onSelect: () => selectEnv(n),
    })),
  ]);
}

function renderWorkspaceDropdown() {
  $("reloadWorkspaceBtn").classList.toggle("hidden", !activeWorkspace);
  if (workspaces.length === 0) {
    workspaceDropdown.setLabel("No Workspace");
    workspaceDropdown.setOptions([], "Click + to add a workspace");
    return;
  }

  const current = workspaces.find((w) => w.path === activeWorkspace) ?? workspaces[0];
  workspaceDropdown.setLabel(current.name);
  workspaceDropdown.setOptions(
    workspaces.map((ws) => ({
      value: ws.path,
      code: `ws.open:${ws.name}`,
      label: ws.path === activeWorkspace ? `${ws.name} ✓` : ws.name,
      active: ws.path === activeWorkspace,
      onSelect: async () => {
        if (await leaveRequest()) await openWorkspace(ws.path);
      },
      remove:
        ws.path === anonymousPath
          ? undefined
          : { title: `Close ${ws.name}`, code: `ws.close:${ws.name}`, onClick: () => closeWorkspace(ws) },
    }))
  );
}

/** Switch to a workspace and open the given request, or else its first one. Returns why it could not be read, or null. */
async function openWorkspace(path: string, file: string | null = null, index = 0): Promise<string | null> {
  activeWorkspace = path;
  sessionGlobals = {};
  closeEditor();
  renderWorkspaceDropdown();
  const problem = await loadWorkspaceContents();
  const last = treeNodes.find((n) => n.file_path === file);
  const first = treeNodes[0];
  if (last?.requests[index]) await selectRequest(last, index);
  else if (first?.requests.length) await selectRequest(first, 0);
  // An empty workspace has no request to remember it by.
  else rememberPlace();
  return problem;
}

const LAST_PLACE = "bidhero_last_place";

/** Save where the user is working. What a recording opens is not their work. */
function rememberPlace() {
  if (!isTauri() || !activeWorkspace || endRecording) return;
  const place = { workspace: activeWorkspace, file: activeNode?.file_path ?? null, index: activeRequestIndex };
  localStorage.setItem(LAST_PLACE, JSON.stringify(place));
}

/** Pick up what changed on disk. Unsaved changes on screen stay as they are. */
async function reloadWorkspace() {
  closeAllOverlays();
  const unsaved = hasUnsavedChanges();
  if (await loadWorkspaceContents()) return;
  const fresh = treeNodes.find((n) => n.file_path === activeNode?.file_path);
  if (unsaved) {
    if (fresh) activeNode = fresh;
    updateRequestPreview();
    return showToast("Workspace reloaded. Your unsaved changes are kept");
  }
  if (activeNode) {
    const name = activeNode.requests[activeRequestIndex]?.name;
    const same = fresh?.requests[activeRequestIndex]?.name === name;
    const index = same ? activeRequestIndex : (fresh?.requests.findIndex((r) => r.name === name) ?? -1);
    if (fresh && index >= 0) await selectRequest(fresh, index);
    else closeEditor();
  }
  showToast("Workspace reloaded");
}

/** Take a workspace off the list. Its folder is never touched. */
async function closeWorkspace(ws: SavedWorkspace) {
  const choice = await askDialog(
    `Close "${ws.name}"?`,
    "It is removed from the workspace list. The folder and its files stay on disk, and you can add it again with +." +
      (ws.local_only ? " You will have to turn on Local-only again in Settings." : ""),
    [{ value: "close", label: "Close Workspace" }]
  );
  if (choice !== "close") return;
  const isActive = ws.path === activeWorkspace;
  if (isActive && !(await leaveRequest())) return;
  try {
    workspaces = isTauri()
      ? withAnonymous(await invoke<SavedWorkspace[]>("remove_workspace", { path: ws.path }), anonymousPath)
      : workspaces.filter((w) => w.path !== ws.path);
  } catch (err) {
    return showToast(`Workspace error: ${String(err)}`);
  }
  if (!isActive) return renderWorkspaceDropdown();
  if (workspaces.length > 0) await openWorkspace(workspaces[0].path);
  else showNoWorkspace();
}

function showNoWorkspace() {
  activeWorkspace = null;
  sessionGlobals = {};
  treeNodes = [];
  treeUnreadable = false;
  currentGitInfo = { ...noGitInfo };
  loadedEnvs = {};
  closeEditor();
  renderWorkspaceDropdown();
  renderGitBadge();
  renderEnvDropdown([], "");
}

/** Let the user pick a folder and put it on the list. Returns its path. */
async function pickWorkspace(): Promise<string | null> {
  if (!isTauri()) {
    showToast("Run `npm run tauri dev` to open a local folder");
    return null;
  }
  try {
    const picked = await invoke<string | null>("pick_folder");
    if (!picked) return null;
    const saved = await invoke<SavedWorkspace[]>("add_workspace", { path: picked });
    workspaces = withAnonymous(saved, anonymousPath);
    // The saved path can differ from the picked one (symlinks); a new entry goes last.
    return (saved.find((w) => w.path === picked) ?? saved[saved.length - 1]).path;
  } catch (err) {
    showToast(`Workspace error: ${String(err)}`);
    return null;
  }
}

async function openAddWorkspace() {
  if (!(await leaveRequest())) return;
  const path = await pickWorkspace();
  if (path) await openWorkspace(path);
}

async function refreshWorkspaces() {
  if (!isTauri()) {
    renderWorkspaceDropdown();
    renderGitBadge();
    renderEnvDropdown(Object.keys(loadedEnvs).sort(), loadedEnvs["dev"] ? "dev" : undefined);
    treeNodes = buildPreviewTree();
    if (treeNodes.length > 0) await selectRequest(treeNodes[0], 0);
    return;
  }

  appSettings = await invoke<AppSettings>("get_settings");
  applyTheme(appSettings.theme);
  anonymousPath = await invoke<string>("get_anonymous_workspace").catch((err) => {
    showToast(`Anonymous is unavailable: ${String(err)}`);
    return null;
  });
  workspaces = withAnonymous(await invoke<SavedWorkspace[]>("get_workspaces"), anonymousPath);

  if (workspaces.length === 0) return showNoWorkspace();
  const place = startingPlace(localStorage.getItem(LAST_PLACE), workspaces.map((w) => w.path));
  if (place) await openWorkspace(place.workspace, place.file, place.index);
}

function isAnonymous(): boolean {
  return activeWorkspace !== null && activeWorkspace === anonymousPath;
}

function isActiveWorkspaceLocalOnly(): boolean {
  const ws = workspaces.find((w) => w.path === activeWorkspace);
  return Boolean(ws?.local_only);
}

function renderGitBadge() {
  const localOnly = isActiveWorkspaceLocalOnly();
  const gitBtn = $("gitBtn");
  const textEl = $("gitPillText");
  const statsEl = $("gitPillStats");
  const tipEl = $("gitHoverTooltip");

  if (localOnly) {
    gitBtn.classList.add("hidden");
    tipEl.classList.add("hidden");
    return;
  }
  gitBtn.classList.remove("hidden");

  if (!currentGitInfo.is_git_repo) {
    textEl.textContent = "Git (init)";
    statsEl.innerHTML = "";
    tipEl.innerHTML = "";
    return;
  }

  const branchSpan = currentGitInfo.branch
    ? html`<span class="git-trunc-fade">${currentGitInfo.branch}</span>`
    : null;
  const userSpan = currentGitInfo.user_name
    ? html`<span class="git-author-part"><span style="opacity:0.55"> · </span><span class="git-trunc-fade">${currentGitInfo.user_name}</span></span>`
    : null;
  setHtml(textEl, html`${branchSpan}${userSpan}${branchSpan || userSpan ? null : "git"}`);

  const up = currentGitInfo.ahead ?? 0;
  const down = currentGitInfo.behind ?? 0;
  const chg = currentGitInfo.changed_count ?? 0;

  const statHtml: SafeHtml[] = [];
  statHtml.push(html`<span class="${up > 0 ? "git-stat-up" : "git-stat-clean"}" title="Commits to push">↑${up}</span>`);
  statHtml.push(html`<span class="${down > 0 ? "git-stat-down" : "git-stat-clean"}" title="Commits to pull">↓${down}</span>`);
  if (chg > 0) {
    statHtml.push(html`<span class="git-stat-chg" title="Changed files">●${chg}</span>`);
  }
  setHtml(statsEl, html`${statHtml}`);

  setHtml(tipEl, html`
    <div class="git-tip-row"><span class="git-tip-k">Branch</span><span class="git-tip-v">${currentGitInfo.branch || "-"}</span></div>
    <div class="git-tip-row"><span class="git-tip-k">Author</span><span class="git-tip-v">${currentGitInfo.user_name || "-"}${currentGitInfo.user_email ? ` <${currentGitInfo.user_email}>` : ""}</span></div>
    <div class="git-tip-row"><span class="git-tip-k">Status</span><span class="git-tip-v">↑${up} push · ↓${down} pull · ●${chg} changed</span></div>
  `);
}

$("gitBtn").addEventListener("mouseenter", () => {
  if (currentGitInfo.is_git_repo && !isActiveWorkspaceLocalOnly()) {
    $("gitHoverTooltip").classList.remove("hidden");
  }
});
$("gitBtn").addEventListener("mouseleave", () => {
  $("gitHoverTooltip").classList.add("hidden");
});

/** Read the open workspace from disk. A failure is shown to the user and returned. */
async function loadWorkspaceContents(): Promise<string | null> {
  if (!isTauri()) {
    renderGitBadge();
    treeNodes = buildPreviewTree();
    renderSidebarTree();
    return null;
  }
  if (!activeWorkspace) return null;
  currentGitInfo = await invoke<GitRepoInfo>("get_git_info", {
    repoPath: activeWorkspace,
  });
  renderGitBadge();
  let problem: string | null = null;
  try {
    treeNodes = await invoke<CollectionNode[]>("get_workspace_tree", {
      path: activeWorkspace,
    });
  } catch (err) {
    problem = String(err);
    treeNodes = [];
    showToast(problem, 8000);
  }
  treeUnreadable = problem !== null;
  await refreshEnvironments();
  renderSidebarTree();
  return problem;
}

/**
 * Load the environments the active file sees: the workspace root's env files plus any
 * `http-client.env.json` in the folders between the root and that file (JetBrains layout).
 */
async function refreshEnvironments() {
  if (!isTauri() || !activeWorkspace) return;
  const envs = await invoke<{ names: string[]; merged: Record<string, Record<string, unknown>> }>(
    "get_environments",
    {
      workspacePath: activeWorkspace,
      filePath: activeNode ? resolveFilePath(activeNode.file_path) : null,
    }
  );
  loadedEnvs = envs.merged || {};
  renderEnvDropdown(envs.names, activeEnvName || envs.names[0] || "");
}

let pendingMoveSource: { node: CollectionNode; reqIndex: number } | null = null;

function openSaveTargetModal(moveFrom?: { node: CollectionNode; reqIndex: number }) {
  pendingMoveSource = moveFrom ?? null;
  const req = moveFrom
    ? moveFrom.node.requests[moveFrom.reqIndex] || getActiveReq()
    : getActiveReq();
  $<HTMLInputElement>("saveReqNameInput").value = req.name || `${req.method} ${req.url}`;
  const sel = $<HTMLSelectElement>("saveTargetSelect");
  sel.innerHTML = "";

  const cols = treeNodes.filter(
    (n) => !n.is_draft && (!moveFrom || n.file_path !== moveFrom.node.file_path)
  );
  for (const col of cols) {
    const opt = document.createElement("option");
    opt.value = col.file_path;
    opt.textContent = `📁 ${col.display_name} (${col.file_path})`;
    sel.appendChild(opt);
  }
  const newOpt = document.createElement("option");
  newOpt.value = "__new__";
  newOpt.textContent = "+ Create new collection...";
  sel.appendChild(newOpt);

  if (!moveFrom) {
    const draftOpt = document.createElement("option");
    draftOpt.value = "__draft__";
    draftOpt.textContent = "📝 Save as Draft (*.http.tmp)";
    sel.appendChild(draftOpt);
  }

  sel.value = cols.length > 0 ? cols[0].file_path : "__new__";
  $("saveNewColGroup").classList.toggle("hidden", sel.value !== "__new__");
  $<HTMLInputElement>("saveNewColInput").value = "";
  $("saveTargetModal").classList.remove("hidden");
}

$<HTMLSelectElement>("saveTargetSelect").onchange = () => {
  const val = $<HTMLSelectElement>("saveTargetSelect").value;
  $("saveNewColGroup").classList.toggle("hidden", val !== "__new__");
};

$("confirmSaveTargetBtn").onclick = async () => {
  const target = $<HTMLSelectElement>("saveTargetSelect").value;

  if (pendingMoveSource) {
    const src = pendingMoveSource;
    let relPath = target;
    if (target === "__new__") {
      try {
        relPath = await newCollectionFile($<HTMLInputElement>("saveNewColInput").value);
      } catch (err) {
        return showToast((err as Error).message);
      }
      if (isTauri() && activeWorkspace) {
        await invoke("save_http_file", { path: resolveFilePath(relPath), content: "" });
      } else {
        previewDocs[relPath] = { file_vars: {}, collection_auth: [], requests: [] };
      }
    }
    pendingMoveSource = null;
    await handleMoveRequest(src.node.file_path, src.reqIndex, relPath, src.node.is_draft);
    $("saveTargetModal").classList.add("hidden");
    return;
  }

  const req = getActiveReq();
  const reqName = $<HTMLInputElement>("saveReqNameInput").value.trim() || `${req.method} ${req.url}`;
  req.name = reqName;
  reqNameInput.value = reqName;

  if (target === "__draft__") {
    const draftName = reqName.toLowerCase().replace(/[^a-z0-9-_]+/g, "-") || `draft-${Math.floor(Date.now() / 1000)}`;
    if (isTauri() && activeWorkspace) {
      const content = await invoke<string>("serialize_http_content", {
        parsed: { file_vars: currentDoc.file_vars, collection_auth: [], requests: [req] },
      });
      const fullPath = await invoke<string>("save_draft", {
        workspacePath: activeWorkspace,
        name: draftName,
        content,
      });
      await loadWorkspaceContents();
      const created = treeNodes.find((n) => n.is_draft && fullPath.endsWith(n.file_path));
      if (created) await selectRequest(created, 0);
    } else {
      const rel = `${draftName}.http.tmp`;
      previewDocs[rel] = { file_vars: {}, collection_auth: [], requests: [{ ...req, index: 0 }] };
      await loadWorkspaceContents();
      const created = treeNodes.find((n) => n.file_path === rel);
      if (created) await selectRequest(created, 0);
    }
    $("saveTargetModal").classList.add("hidden");
    return showToast("Saved to Drafts");
  }

  let relPath = target;
  if (target === "__new__") {
    try {
      relPath = await newCollectionFile($<HTMLInputElement>("saveNewColInput").value);
    } catch (err) {
      return showToast((err as Error).message);
    }
  }

  if (isTauri() && activeWorkspace) {
    let targetDoc: ParsedHttpFile = { file_vars: {}, collection_auth: [], requests: [] };
    if (target !== "__new__") {
      const existing = await invoke<string>("read_http_file", { path: resolveFilePath(relPath) });
      targetDoc = await invoke<ParsedHttpFile>("parse_http_content", {
        content: existing,
        filePath: relPath,
      });
    }
    const newIndex = targetDoc.requests.length;
    targetDoc.requests.push({ ...req, index: newIndex });
    const serialized = await invoke<string>("serialize_http_content", {
      parsed: targetDoc,
      filePath: relPath,
    });
    await invoke("save_http_file", { path: resolveFilePath(relPath), content: serialized });
    await loadWorkspaceContents();
    const savedNode = treeNodes.find((n) => n.file_path === relPath);
    if (savedNode) await selectRequest(savedNode, newIndex);
  } else {
    const targetDoc = previewDocs[relPath] || { file_vars: {}, collection_auth: [], requests: [] };
    const newIndex = targetDoc.requests.length;
    targetDoc.requests.push({ ...req, index: newIndex });
    previewDocs[relPath] = targetDoc;
    await loadWorkspaceContents();
    const savedNode = treeNodes.find((n) => n.file_path === relPath);
    if (savedNode) await selectRequest(savedNode, newIndex);
  }

  $("saveTargetModal").classList.add("hidden");
  showToast(`Saved to ${relPath}`);
};

async function saveCurrentCollection() {
  if (editorClosed) return;
  if (isTauri() && !activeWorkspace) {
    showToast("Pick a folder to save this request in");
    const path = await pickWorkspace();
    if (!path) return;
    // Unlike openWorkspace(), keep the request that is being saved.
    activeWorkspace = path;
    renderWorkspaceDropdown();
    await loadWorkspaceContents();
  }
  if (!activeNode) {
    openSaveTargetModal();
    return;
  }
  if (!isTauri()) {
    renderSidebarTree();
    return showToast("Saved (preview)");
  }

  const content = await invoke<string>("serialize_http_content", {
    parsed: currentDoc,
    filePath: activeNode.file_path,
  });
  await invoke("save_http_file", {
    path: resolveFilePath(activeNode.file_path),
    content,
  });
  savedDoc = JSON.stringify(currentDoc);
  await loadWorkspaceContents();
  showToast("Saved");
}

async function sendActiveRequest() {
  if (editorClosed) return;
  const req = getActiveReq();
  respStatus.textContent = "Sending...";
  respStatus.className = "status-pill";
  respTime.textContent = "";
  respSize.textContent = "";

  if (!isTauri()) {
    respStatus.textContent = "200 Preview";
    respStatus.classList.add("status-ok");
    respTime.textContent = "12 ms";
    responseBody.textContent = JSON.stringify(
      {
        preview: true,
        method: req.method,
        url: req.url,
        headers: Object.fromEntries(req.headers),
        body: req.body,
      },
      null,
      2
    );
    return;
  }

  try {
    const content = await invoke<string>("serialize_http_content", {
      parsed: currentDoc,
      filePath: activeNode?.file_path ?? null,
    });
    const res = await invoke<ExecutionResult>("execute_http_request", {
      workspacePath: activeWorkspace,
      filePath: activeNode ? resolveFilePath(activeNode.file_path) : null,
      activeEnv: activeEnvName || null,
      content,
      requestIndex: activeRequestIndex,
      globals: sessionGlobals,
    });
    Object.assign(sessionGlobals, res.extracted_vars ?? {});
    respStatus.textContent = `${res.status} ${res.status_text}`;
    respStatus.classList.add(res.status >= 200 && res.status < 400 ? "status-ok" : "status-err");
    respTime.textContent = `${res.elapsed_ms} ms`;
    respSize.textContent = `${res.size_bytes} B`;
    responseBody.textContent = res.body;
    setHtml(
      responseHeaders,
      html`${res.headers.map(([k, v]) => html`<div class="header-row"><span class="header-key">${k}</span><span>${v}</span></div>`)}`
    );

    const assertions = res.assertions ?? [];
    const extracted = res.extracted_vars ?? {};
    const passCount = assertions.filter((a) => a.passed).length;
    $("respTestsBadge").textContent = assertions.length ? `${passCount}/${assertions.length}` : "";
    const assertHtml = assertions.length
      ? assertions
          .map(
            (a) =>
              html`<div class="assert-row"><span class="${a.passed ? "assert-pass" : "assert-fail"}">${a.passed ? "PASS" : "FAIL"} · ${a.rule}</span><span class="meta-text">${a.detail}</span></div>`
          )
      : html`<div class="empty-hint">No assertions configured for this request.</div>`;
    const extEntries = Object.entries(extracted);
    const extHtml = extEntries.length
      ? html`<div class="kv-header" style="margin-top:10px"><span>Extracted Variables</span></div>${extEntries
          .map(
            ([k, v]) =>
              html`<div class="header-row"><span class="header-key">{{${k}}}</span><span>${v}</span></div>`
          )}`
      : null;
    const logs = res.logs ?? [];
    const logHtml = logs.length
      ? html`<div class="kv-header" style="margin-top:10px"><span>Handler Log</span></div>${logs.map((l) => html`<div class="header-row"><span>${l}</span></div>`)}`
      : null;
    setHtml($("responseTests"), html`${assertHtml}${extHtml}${logHtml}`);
  } catch (err) {
    respStatus.textContent = "Error";
    respStatus.classList.add("status-err");
    responseBody.textContent = String(err);
  }
}

// Visual Builder bindings
reqNameInput.oninput = () => {
  getActiveReq().name = reqNameInput.value;
  if (activeNode) {
    const item = activeNode.requests[activeRequestIndex];
    if (item) item.name = reqNameInput.value;
    renderSidebarTree();
  }
};
methodTrigger.onclick = (e) => {
  e.stopPropagation();
  const isOpen = !methodMenu.classList.contains("hidden");
  methodMenu.classList.toggle("hidden", isOpen);
  methodTrigger.setAttribute("aria-expanded", String(!isOpen));
};

document.querySelectorAll(".method-option").forEach((opt) => {
  opt.addEventListener("click", () => {
    const m = opt.getAttribute("data-method")!;
    const req = getActiveReq();
    req.method = m;
    setMethodUI(m);
    methodMenu.classList.add("hidden");
    methodTrigger.setAttribute("aria-expanded", "false");
    if (activeNode) {
      const item = activeNode.requests[activeRequestIndex];
      if (item) item.method = m;
      renderSidebarTree();
    }
  });
});

window.addEventListener("click", () => {
  methodMenu.classList.add("hidden");
  methodTrigger.setAttribute("aria-expanded", "false");
  Dropdown.closeAll();
  hideContextMenu();
  hideVarAutocomplete();
});

$("copyRawBtn").onclick = async () => {
  await navigator.clipboard.writeText($("rawModalContent").textContent || "");
  showToast("Copied .http");
};
urlInput.oninput = () => {
  const req = getActiveReq();
  req.url = urlInput.value;
  const [, params] = parseQueryFromUrl(req.url);
  $("paramsCount").textContent = params.length ? `(${params.length})` : "";
  renderKVTable("paramsTable", params, "param", "value", (next) => {
    req.url = buildUrlWithQuery(req.url, next);
    urlInput.value = req.url;
    updateRequestPreview();
  });
  updateRequestPreview();
};

const showUrlTooltip = (e?: MouseEvent) => {
  if (urlInput.value.includes("{{")) {
    updateRequestPreview();
    urlPreviewTooltip.classList.remove("hidden");
    if (e) {
      const wrapRect = urlInput.getBoundingClientRect();
      const tipW = urlPreviewTooltip.offsetWidth || 220;
      const relX = Math.max(0, Math.min(e.clientX - wrapRect.left - 12, wrapRect.width - tipW));
      urlPreviewTooltip.style.left = `${relX}px`;
    } else {
      urlPreviewTooltip.style.left = "0px";
    }
  }
};
const hideUrlTooltip = () => urlPreviewTooltip.classList.add("hidden");
urlInput.addEventListener("scroll", () => {
  const hl = document.getElementById("urlHighlight");
  if (hl) hl.scrollLeft = urlInput.scrollLeft;
});
urlInput.addEventListener("mouseenter", (e) => showUrlTooltip(e));
urlInput.addEventListener("mousemove", (e) => {
  if (!urlPreviewTooltip.classList.contains("hidden")) showUrlTooltip(e);
});
urlInput.addEventListener("mouseleave", hideUrlTooltip);
urlInput.addEventListener("focus", () => showUrlTooltip());
urlInput.addEventListener("blur", hideUrlTooltip);

authTypeSelect.onchange = () => {
  const req = getActiveReq();
  const mode = authTypeSelect.value;
  if (mode === "inherit") {
    req.inherit_auth = true;
    req.headers = stripAuthHeaders(req.headers);
  } else {
    req.inherit_auth = false;
    req.headers = initAuthHeadersForMode(req.headers, mode);
  }
  renderAuthPanel(req);
  renderHeadersCount(req);
  updateRequestPreview();
};

const textBodyCache = new WeakMap<ParsedRequest, string | null>();
const formDataCache = new WeakMap<ParsedRequest, FormFieldRow[]>();
const urlencodedCache = new WeakMap<ParsedRequest, FormFieldRow[]>();

bodyTypeSelect.onchange = () => {
  const req = getActiveReq();
  const t = bodyTypeSelect.value;
  const prevForm = parseBodyToFormFields(req);

  // Save previous body into its type-specific cache before switching
  if (prevForm.mode === "form-data") {
    formDataCache.set(req, prevForm.fields);
    req.body = null;
  } else if (prevForm.mode === "urlencoded") {
    urlencodedCache.set(req, prevForm.fields);
    req.body = null;
  } else {
    textBodyCache.set(req, req.body);
  }

  req.headers = req.headers.filter(([k]) => k.toLowerCase() !== "x-request-type");
  if (t === "none") {
    req.headers = req.headers.filter(([k]) => k.toLowerCase() !== "content-type");
    req.body = null;
    bodyEditor.value = "";
  } else if (t === "form-data") {
    const restored = formDataCache.get(req) ?? [{ key: "", kind: "text", value: "" }];
    serializeFormFieldsToReq(req, "form-data", restored);
  } else if (t === "urlencoded") {
    const restored = urlencodedCache.get(req) ?? [{ key: "", kind: "text", value: "" }];
    serializeFormFieldsToReq(req, "urlencoded", restored);
  } else if (t === "graphql") {
    req.headers = req.headers.filter(([k]) => k.toLowerCase() !== "content-type");
    req.headers.push(["X-Request-Type", "GraphQL"]);
    req.body = textBodyCache.get(req) ?? null;
  } else if (t === "json") {
    req.headers = req.headers.filter(([k]) => k.toLowerCase() !== "content-type");
    req.headers.push(["Content-Type", "application/json"]);
    req.body = textBodyCache.get(req) ?? null;
  } else {
    req.headers = req.headers.filter(([k]) => k.toLowerCase() !== "content-type");
    req.body = textBodyCache.get(req) ?? null;
  }
  renderHeadersCount(req);
  renderKVTable("headersTable", req.headers, "Header", "Value", (next) => {
    req.headers = next;
    renderHeadersCount(req);
  });
  renderBodySection(req);
  updateRequestPreview();
};

$("addFormFieldBtn").onclick = () => {
  const req = getActiveReq();
  const parsed = parseBodyToFormFields(req);
  if (!parsed.mode) return;
  parsed.fields.push({ key: "", kind: "text", value: "" });
  serializeFormFieldsToReq(req, parsed.mode, parsed.fields);
  renderFormBodyTable(req, parsed.mode, parsed.fields);
  updateRequestPreview();
};

bodyEditor.oninput = () => {
  getActiveReq().body = bodyEditor.value || null;
};

$("formatBodyBtn").onclick = () => {
  try {
    const parsed = JSON.parse(bodyEditor.value);
    bodyEditor.value = JSON.stringify(parsed, null, 2);
    getActiveReq().body = bodyEditor.value;
  } catch {
    showToast("Body is not valid JSON");
  }
};

$("addParamBtn").onclick = () => {
  const req = getActiveReq();
  const [, params] = parseQueryFromUrl(req.url);
  params.push(["key", "value"]);
  req.url = buildUrlWithQuery(req.url, params);
  renderVisualBuilder();
};

$("addHeaderBtn").onclick = () => {
  getActiveReq().headers.push(["", ""]);
  renderVisualBuilder();
};

$("addAssertBtn").onclick = () => {
  const req = getActiveReq();
  if (!req.asserts) req.asserts = [];
  req.asserts.push("status == 200");
  renderVisualBuilder();
};

$("addExtractBtn").onclick = () => {
  const req = getActiveReq();
  if (!req.extracts) req.extracts = [];
  req.extracts.push(["token", "json.access_token"]);
  renderVisualBuilder();
};

$("addVarBtn").onclick = () => {
  currentDoc.file_vars[`var${Object.keys(currentDoc.file_vars).length + 1}`] = "";
  renderVisualBuilder();
};

// Builder sub-tabs
document.querySelectorAll(".btab").forEach((btn) => {
  btn.addEventListener("click", () => {
    const target = btn.getAttribute("data-btab")!;
    document.querySelectorAll(".btab").forEach((b) => b.classList.remove("active"));
    document.querySelectorAll(".bpanel").forEach((p) => p.classList.add("hidden"));
    btn.classList.add("active");
    $(`panel-${target}`).classList.remove("hidden");
  });
});

// Workspace, Collections, Drafts, Save, Send
$("addWorkspaceBtn").onclick = () => openAddWorkspace();
$("reloadWorkspaceBtn").onclick = () => reloadWorkspace();
sidebarFilter.oninput = renderSidebarTree;

/** The file for a new collection. Throws if the name is unusable or taken: saving would overwrite that file. */
async function newCollectionFile(name: string): Promise<string> {
  const rel = collectionFile(name);
  const taken =
    isTauri() && activeWorkspace
      ? await invoke("read_http_file", { path: resolveFilePath(rel) }, { mayFail: true }).then(
          () => true,
          (err) => !/os error [23]\b/.test(String(err))
        )
      : rel in previewDocs;
  if (taken) throw new Error(`${rel} already exists`);
  return rel;
}

$("newCollectionBtn").onclick = async () => {
  if (isTauri() && !activeWorkspace) return showToast("Open a workspace first");
  if (!(await leaveRequest())) return;
  const rel = await askText("New Collection", "Name, such as orders or auth/tokens", "Create", newCollectionFile);
  if (!rel) return;
  if (isTauri() && activeWorkspace) {
    await invoke("save_http_file", {
      path: `${activeWorkspace}/${rel}`,
      content: "### New Request\nGET https://httpbin.org/get\n",
    });
  } else {
    previewDocs[rel] = {
      file_vars: {},
      requests: [
        {
          index: 0,
          name: "New Request",
          method: "GET",
          url: "https://httpbin.org/get",
          protocol: "Http",
          headers: [],
          body: null,
          start_line: 0,
        },
      ],
    };
  }
  await loadWorkspaceContents();
  const created = treeNodes.find((n) => n.file_path === rel);
  if (created) await selectRequest(created, 0);
};

$("newDraftBtn").onclick = newRequest;
$("emptyNewRequestBtn").onclick = newRequest;
$("emptyAddWorkspaceBtn").onclick = openAddWorkspace;
$("closeRequestBtn").onclick = async () => {
  if (await leaveRequest()) closeEditor();
};

async function createDraft() {
  // Milliseconds, so two quick presses do not write to the same file.
  const id = `draft-${Date.now()}`;
  if (isTauri() && activeWorkspace) {
    const full = await invoke<string>("save_draft", {
      workspacePath: activeWorkspace,
      name: id,
      content: "### New Request\nGET https://httpbin.org/get\n",
    });
    await loadWorkspaceContents();
    const rel = full.replace(`${activeWorkspace}/`, "");
    const node = treeNodes.find((n) => n.file_path === rel);
    if (node) await selectRequest(node, 0);
  } else {
    const rel = `${id}.http.tmp`;
    previewDocs[rel] = {
      file_vars: {},
      requests: [
        {
          index: 0,
          name: "New Request",
          method: "GET",
          url: "https://httpbin.org/get",
          protocol: "Http",
          headers: [],
          body: null,
          start_line: 0,
        },
      ],
    };
    await loadWorkspaceContents();
    const node = treeNodes.find((n) => n.file_path === rel);
    if (node) await selectRequest(node, 0);
  }
}

function renderSaveMenu() {
  const cols = treeNodes.filter((n) => !n.is_draft && n.file_path !== activeNode?.file_path);
  const options = [
    {
      value: "__move__",
      code: "req.move",
      label: activeNode?.is_draft ? "Move to Collection..." : "Move to Another Collection...",
      onSelect: () => {
        if (activeNode) openSaveTargetModal({ node: activeNode, reqIndex: activeRequestIndex });
        else openSaveTargetModal();
      },
    },
    ...cols.map((c) => ({
      value: c.file_path,
      code: `req.move-to:${c.file_path}`,
      label: `→ ${c.display_name}`,
      onSelect: () => {
        if (activeNode) {
          handleMoveRequest(activeNode.file_path, activeRequestIndex, c.file_path, activeNode.is_draft);
        }
      },
    })),
  ];
  saveDropdown.setOptions(options);
}

$("saveFileBtn").onclick = saveCurrentCollection;
activeCollectionLabel.onclick = () => {
  if (activeNode) openSaveTargetModal({ node: activeNode, reqIndex: activeRequestIndex });
  else openSaveTargetModal();
};
$("sendBtn").onclick = sendActiveRequest;
$("copyRespBtn").onclick = async () => {
  await navigator.clipboard.writeText(responseBody.textContent || "");
  showToast("Copied response");
};

function closeAllOverlays() {
  dismissDialog();
  closeLoadTest();
  document.querySelectorAll(".modal").forEach((m) => m.classList.add("hidden"));
  methodMenu.classList.add("hidden");
  methodTrigger.setAttribute("aria-expanded", "false");
  Dropdown.closeAll();
  hideContextMenu();
  hideVarAutocomplete();
}

$("moreDocsBtn").onclick = () => {
  moreToolsDropdown.close();
  $("openDocsBtn").click();
};
$("moreMockBtn").onclick = () => {
  moreToolsDropdown.close();
  $("mockBtn").click();
};

async function exportBidFiles(relFiles: string[], defaultName: string) {
  if (!isTauri() || !activeWorkspace) return showToast("Open a workspace in desktop app to export .bid");
  const out = await invoke<string | null>("pick_save_file", { defaultName });
  if (!out) return;
  const finalOut = out.endsWith(".bid") ? out : `${out}.bid`;
  const count = await invoke<number>("export_bid_bundle", {
    workspacePath: activeWorkspace,
    relFiles,
    outputPath: finalOut,
  });
  showToast(`Exported ${count} file(s) to .bid`);
}

async function runImportBidDialog() {
  importDropdown.close();
  if (!isTauri() || !activeWorkspace) return showToast("Open a workspace in desktop app to import .bid");
  const picked = await invoke<string | null>("pick_file");
  if (!picked) return;
  const imported = await invoke<string[]>("import_bid_bundle", {
    workspacePath: activeWorkspace,
    bidPath: picked,
  });
  await loadWorkspaceContents();
  showToast(`Imported ${imported.length} file(s) from .bid`);
}

$("importBidBtn").onclick = runImportBidDialog;

$("openOpenApiBtn").onclick = () => {
  importDropdown.close();
  $("openapiModal").classList.remove("hidden");
};

$("browseOpenApiBtn").onclick = async () => {
  if (!isTauri()) return showToast("Paste OpenAPI JSON/YAML directly or run desktop app");
  const picked = await invoke<string | null>("pick_file");
  if (!picked) return;
  $<HTMLTextAreaElement>("openapiInput").value = await invoke<string>("read_http_file", {
    path: picked,
  });
};

$("runImportOpenApiBtn").onclick = async () => {
  const raw = $<HTMLTextAreaElement>("openapiInput").value.trim();
  if (!raw) return showToast("Paste JSON/YAML content or load a file first");
  if (!isTauri() || !activeWorkspace) {
    return showToast("Open a workspace in desktop app to import JSON/YAML");
  }
  try {
    const created = await invoke<string[]>("import_external_file", {
      workspacePath: activeWorkspace,
      rawContent: raw,
    });
    $("openapiModal").classList.add("hidden");
    await loadWorkspaceContents();
    showToast(`Imported ${created.length} file(s): ${created.join(", ")}`);
  } catch (e) {
    showToast(String(e));
  }
};

$("openDocsBtn").onclick = async () => {
  if (isTauri() && activeWorkspace) {
    try {
      const md = await invoke<string>("generate_docs", { workspacePath: activeWorkspace });
      $("docsContent").textContent = md;
    } catch (e) {
      $("docsContent").textContent = String(e);
    }
  } else {
    const lines = ["# API Documentation\n\n_Generated by BidHero_\n"];
    for (const node of treeNodes.filter((n) => !n.is_draft)) {
      lines.push(`## Collection: \`${node.display_name}\`\n`);
      for (const r of node.requests) {
        lines.push(`### \`${r.method}\` ${r.name}\n- **URL**: \`${r.url}\`\n`);
      }
    }
    $("docsContent").textContent = lines.join("\n");
  }
  $("docsModal").classList.remove("hidden");
};

$("copyDocsBtn").onclick = async () => {
  await navigator.clipboard.writeText($("docsContent").textContent || "");
  showToast("Copied Markdown docs");
};

$("saveDocsBtn").onclick = async () => {
  if (!isTauri() || !activeWorkspace) return showToast("Copy Markdown or run desktop app to save file");
  await invoke("save_http_file", {
    path: `${activeWorkspace}/API-DOCS.md`,
    content: $("docsContent").textContent || "",
  });
  showToast("Saved API-DOCS.md to workspace");
};

$("shortcutsBtn").onclick = () => $("shortcutsModal").classList.remove("hidden");

window.addEventListener("keydown", (e) => {
  const mod = e.metaKey || e.ctrlKey;
  const key = e.key.toLowerCase();

  if (e.key === "Escape") {
    closeAllOverlays();
    return;
  }

  if (mod && e.key === "Enter") {
    e.preventDefault();
    sendActiveRequest();
  } else if (mod && key === "s") {
    e.preventDefault();
    saveCurrentCollection();
  } else if (mod && key === "n") {
    e.preventDefault();
    newRequest();
  } else if (mod && key === "i") {
    e.preventDefault();
    $("importCurlBtn").click();
    setTimeout(() => $<HTMLTextAreaElement>("curlInput").focus(), 0);
  } else if (mod && key === "l") {
    e.preventDefault();
    urlInput.focus();
    urlInput.select();
  } else if (mod && (key === "k" || key === "f")) {
    e.preventDefault();
    sidebarFilter.focus();
    sidebarFilter.select();
  } else if (mod && key === "g") {
    e.preventDefault();
    $("gitBtn").click();
  } else if (mod && key === "e") {
    e.preventDefault();
    $("editEnvBtn").click();
  } else if (mod && e.key === ",") {
    e.preventDefault();
    openSettingsModal();
  } else if (mod && e.key === "/") {
    e.preventDefault();
    $("shortcutsModal").classList.toggle("hidden");
  } else if (
    e.key === "?" &&
    !(e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement)
  ) {
    e.preventDefault();
    $("shortcutsModal").classList.toggle("hidden");
  }
});

// Response tabs
function setRightTab(tab: "body" | "headers" | "tests" | "request") {
  $("tabBodyBtn").classList.toggle("active", tab === "body");
  $("tabHeadersBtn").classList.toggle("active", tab === "headers");
  $("tabRespTestsBtn").classList.toggle("active", tab === "tests");
  $("tabReqPreviewBtn").classList.toggle("active", tab === "request");
  responseBody.classList.toggle("hidden", tab !== "body");
  responseHeaders.classList.toggle("hidden", tab !== "headers");
  $("responseTests").classList.toggle("hidden", tab !== "tests");
  requestPreviewPane.classList.toggle("hidden", tab !== "request");
  if (tab === "request") updateRequestPreview();
}
$("tabBodyBtn").onclick = () => setRightTab("body");
$("tabHeadersBtn").onclick = () => setRightTab("headers");
$("tabRespTestsBtn").onclick = () => setRightTab("tests");
$("tabReqPreviewBtn").onclick = () => setRightTab("request");

// Modals
document.querySelectorAll(".close-modal").forEach((btn) => {
  btn.addEventListener("click", () => {
    const id = btn.getAttribute("data-modal")!;
    $(id).classList.add("hidden");
  });
});

$("importCurlBtn").onclick = () => $("curlModal").classList.remove("hidden");
$("importAsDraftBtn").onclick = async () => {
  if (!isTauri() || !activeWorkspace) return showToast("Run `npm run tauri dev` with a workspace");
  const http = await invoke<string>("convert_curl", {
    curlCmd: $<HTMLTextAreaElement>("curlInput").value,
  });
  const full = await invoke<string>("save_draft", {
    workspacePath: activeWorkspace,
    name: `curl-${Math.floor(Date.now() / 1000)}`,
    content: http,
  });
  $("curlModal").classList.add("hidden");
  await loadWorkspaceContents();
  const rel = full.replace(`${activeWorkspace}/`, "");
  const node = treeNodes.find((n) => n.file_path === rel);
  if (node) await selectRequest(node, 0);
};

$("importAsCollectionBtn").onclick = async () => {
  if (!isTauri() || !activeWorkspace) return showToast("Run `npm run tauri dev` with a workspace");
  if (!(await leaveRequest())) return;
  let http: string;
  try {
    http = await invoke<string>("convert_curl", { curlCmd: $<HTMLTextAreaElement>("curlInput").value });
  } catch (err) {
    return showToast(String(err));
  }
  const rel = await askText("Add to Collection", "Name of the new collection, such as users", "Add", newCollectionFile);
  if (!rel) return;
  await invoke("save_http_file", {
    path: `${activeWorkspace}/${rel}`,
    content: http,
  });
  $("curlModal").classList.add("hidden");
  await loadWorkspaceContents();
  const node = treeNodes.find((n) => n.file_path === rel);
  if (node) await selectRequest(node, 0);
};

// Env modal (Visual Key-Value UI backed by http-client.env.json / private.env.json)
let envModalData: Record<string, Record<string, string>> = {};
let envModalActiveName = "";

function renderEnvModalUI() {
  const envSelectEl = $<HTMLSelectElement>("envNameSelect");
  const names = Object.keys(envModalData).sort();
  envSelectEl.innerHTML = "";

  if (names.length === 0) {
    envModalData["dev"] = { baseUrl: "http://localhost:3000" };
    names.push("dev");
  }
  if (!envModalActiveName || !names.includes(envModalActiveName)) {
    envModalActiveName = names[0];
  }

  for (const n of names) {
    const opt = document.createElement("option");
    opt.value = n;
    opt.textContent = n;
    envSelectEl.appendChild(opt);
  }
  envSelectEl.value = envModalActiveName;

  const entries = Object.entries(envModalData[envModalActiveName] || {}) as [string, string][];
  renderKVTable("envVarsTable", entries, "variable", "value", (next) => {
    const updated: Record<string, string> = {};
    for (const [k, v] of next) {
      if (k.trim()) updated[k.trim()] = v;
    }
    envModalData[envModalActiveName] = updated;
  });
}

async function loadEnvEditor() {
  if (isTauri() && activeWorkspace) {
    const raw = await invoke<string>("read_env_file", {
      workspacePath: activeWorkspace,
      private: envPrivateMode,
    });
    try {
      envModalData = normalizeEnvMap(JSON.parse(raw));
    } catch {
      envModalData = { dev: { baseUrl: "http://localhost:3000" } };
    }
  } else {
    envModalData = normalizeEnvMap(loadedEnvs);
  }
  envModalActiveName = activeEnvName || Object.keys(envModalData)[0] || "dev";
  renderEnvModalUI();
}

$("editEnvBtn").onclick = async () => {
  if (isTauri() && !activeWorkspace) return showToast("Open a workspace first");
  await loadEnvEditor();
  $("envModal").classList.remove("hidden");
};
$<HTMLSelectElement>("envNameSelect").onchange = (e) => {
  envModalActiveName = (e.target as HTMLSelectElement).value;
  renderEnvModalUI();
};
$("addEnvProfileBtn").onclick = async () => {
  const name = await askText("New Environment", "Name, such as staging or prod", "Create", (text) => {
    const trimmed = text.trim();
    if (!trimmed) throw new Error("Enter an environment name");
    if (Object.hasOwn(envModalData, trimmed)) throw new Error(`${trimmed} already exists`);
    return trimmed;
  });
  if (!name) return;
  envModalData[name] = {};
  envModalActiveName = name;
  renderEnvModalUI();
};
$("delEnvProfileBtn").onclick = () => {
  const names = Object.keys(envModalData);
  if (names.length <= 1) return showToast("Keep at least 1 environment");
  delete envModalData[envModalActiveName];
  envModalActiveName = Object.keys(envModalData)[0];
  renderEnvModalUI();
};
$("addEnvVarBtn").onclick = () => {
  if (!envModalData[envModalActiveName]) envModalData[envModalActiveName] = {};
  const idx = Object.keys(envModalData[envModalActiveName]).length + 1;
  envModalData[envModalActiveName][`var${idx}`] = "";
  renderEnvModalUI();
};
$("envSharedBtn").onclick = async () => {
  envPrivateMode = false;
  $("envSharedBtn").classList.add("active");
  $("envPrivateBtn").classList.remove("active");
  await loadEnvEditor();
};
$("envPrivateBtn").onclick = async () => {
  envPrivateMode = true;
  $("envPrivateBtn").classList.add("active");
  $("envSharedBtn").classList.remove("active");
  await loadEnvEditor();
};
$("saveEnvBtn").onclick = async () => {
  if (isTauri() && activeWorkspace) {
    await invoke("save_env_file", {
      workspacePath: activeWorkspace,
      private: envPrivateMode,
      content: JSON.stringify(envModalData, null, 2) + "\n",
    });
    await loadWorkspaceContents();
  } else {
    loadedEnvs = envModalData;
    const names = Object.keys(loadedEnvs).sort();
    const nextPref = activeEnvName && loadedEnvs[activeEnvName] ? activeEnvName : envModalActiveName;
    renderEnvDropdown(names, nextPref);
    updateRequestPreview();
  }
  $("envModal").classList.add("hidden");
  showToast("Environment saved");
};

// Git modal
async function refreshGitStatus() {
  const cfgBox = $("gitConfigBox");
  const changesList = $("gitChangesList");

  if (currentGitInfo.is_git_repo) {
    const userAvatar = currentGitInfo.user_name
      ? avatarHtml(currentGitInfo.user_name, currentGitInfo.user_email)
      : null;
    setHtml(cfgBox, html`
      <span class="git-cfg-key">Branch</span><span class="git-cfg-val">${currentGitInfo.branch || "-"}</span>
      <span class="git-cfg-key">Author</span><span class="git-cfg-val" style="display:inline-flex;align-items:center;gap:6px">${userAvatar}<span>${currentGitInfo.user_name || "(not set)"} ${`<${currentGitInfo.user_email || "-"}>`}</span></span>
      <span class="git-cfg-key">Remote</span><span class="git-cfg-val">${currentGitInfo.remote_url || "-"}</span>
    `);
  } else {
    setHtml(cfgBox, html`<span class="git-cfg-key">Git</span><span class="git-cfg-val">Not a git repository</span>`);
  }

  let changes: GitChangedFile[] = [];
  if (!isTauri() || !activeWorkspace) {
    changes = [
      {
        status: "M",
        path: "users.http",
        last_author: "TonyH",
        last_author_email: "tony@example.com",
        updated_at: "2 hours ago",
      },
      {
        status: "A",
        path: "auth.http",
        last_author: "Minh Nguyen",
        last_author_email: "minh@example.com",
        updated_at: "10 mins ago",
      },
    ];
  } else {
    try {
      changes = await invoke<GitChangedFile[]>("get_git_changes", {
        repoPath: activeWorkspace,
      });
    } catch (e) {
      setHtml(changesList, html`<div class="empty-hint">${String(e)}</div>`);
      return;
    }
  }

  if (changes.length === 0) {
    setHtml(changesList, html`<div class="empty-hint" style="padding:10px">Working tree clean (no pending changes)</div>`);
    return;
  }

  const CONFLICT_CODES = new Set(["UU", "AA", "DD", "AU", "UA", "DU", "UD"]);
  const hasConflicts = changes.some((c) => CONFLICT_CODES.has(c.status));
  $("gitAbortBtn").classList.toggle("hidden", !hasConflicts);

  const rows = changes
    .map((c, idx) => {
      const author = c.last_author || "Unknown";
      const av = avatarHtml(author, c.last_author_email);
      const time = c.updated_at ? ` · ${c.updated_at}` : "";
      const isConflict = CONFLICT_CODES.has(c.status);
      const badgeCls = isConflict ? "git-status-code git-status-conflict" : "git-status-code";
      const badgeText = isConflict ? `CONFLICT (${c.status})` : c.status || "M";
      const rightSide = isConflict
        ? html`<div class="git-conflict-actions">
            <button data-code="git.resolve:ours:${idx}" type="button" class="btn btn-ghost btn-xs" data-resolve="ours" data-idx="${idx}">Mine</button>
            <button data-code="git.resolve:theirs:${idx}" type="button" class="btn btn-ghost btn-xs" data-resolve="theirs" data-idx="${idx}">Theirs</button>
            <button data-code="git.resolve:both:${idx}" type="button" class="btn btn-primary btn-xs" data-resolve="both" data-idx="${idx}">Keep Both</button>
          </div>`
        : html`<div class="git-change-author">${av}<span>${author}${time}</span></div>`;

      return html`
        <div class="git-change-row">
          <div class="git-change-left">
            <span class="${badgeCls}">${badgeText}</span>
            <span class="git-change-path">${c.path}</span>
          </div>
          ${rightSide}
        </div>
      `;
    });
  setHtml(changesList, html`${rows}`);

  changesList.querySelectorAll<HTMLButtonElement>("[data-resolve]").forEach((btn) => {
    btn.onclick = async () => {
      const idx = Number(btn.getAttribute("data-idx"));
      const strategy = btn.getAttribute("data-resolve")!;
      const target = changes[idx];
      if (!target || !isTauri() || !activeWorkspace) return;
      try {
        await invoke("resolve_git_conflict", {
          repoPath: activeWorkspace,
          filePath: target.path,
          strategy,
        });
        await loadWorkspaceContents();
        await refreshGitStatus();
        showToast(`Resolved ${target.path} (${strategy})`);
      } catch (e) {
        showToast(String(e));
      }
    };
  });
}
$("gitBtn").onclick = async () => {
  if (isTauri() && !activeWorkspace) return showToast("Open a workspace first");
  $("gitActionOut").classList.add("hidden");
  await refreshGitStatus();
  $("gitModal").classList.remove("hidden");
};
$("gitRefreshBtn").onclick = refreshGitStatus;
$("gitAbortBtn").onclick = async () => {
  if (!isTauri() || !activeWorkspace) return;
  try {
    await invoke("git_abort_merge", { repoPath: activeWorkspace });
    await loadWorkspaceContents();
    await refreshGitStatus();
    showToast("Merge aborted");
  } catch (e) {
    showToast(String(e));
  }
};

$("gitPullBtn").onclick = async () => {
  if (!activeWorkspace) return;
  const outEl = $("gitActionOut");
  outEl.classList.remove("hidden");
  try {
    outEl.textContent = await invoke<string>("git_pull", { repoPath: activeWorkspace });
    await loadWorkspaceContents();
    await refreshGitStatus();
  } catch (e) {
    outEl.textContent = String(e);
    await refreshGitStatus();
  }
};
$("gitPushBtn").onclick = async () => {
  if (!activeWorkspace) return;
  const msg = $<HTMLInputElement>("gitCommitMsg").value.trim();
  if (!msg) return showToast("Enter a commit message");
  const outEl = $("gitActionOut");
  outEl.classList.remove("hidden");
  try {
    outEl.textContent = await invoke<string>("git_commit_push", {
      repoPath: activeWorkspace,
      message: msg,
    });
    $<HTMLInputElement>("gitCommitMsg").value = "";
    await refreshGitStatus();
  } catch (e) {
    outEl.textContent = String(e);
  }
};

let appSettings: AppSettings = {
  theme: localStorage.getItem("bidhero_theme") || "dark",
  drafts_dir: localStorage.getItem("bidhero_drafts_dir") || null,
};

function applyTheme(theme: string) {
  document.documentElement.setAttribute("data-theme", theme || "dark");
  localStorage.setItem("bidhero_theme", theme || "dark");
}

function resolveFilePath(filePath: string): string {
  if (filePath.startsWith("/") || /^[A-Za-z]:[\\/]/.test(filePath)) return filePath;
  return `${activeWorkspace}/${filePath}`;
}

/** The recorder uses WebKit's own snapshots, which only the macOS app has. */
const canRecord = () => isTauri() && navigator.userAgent.includes("Macintosh");

// Settings modal
async function openSettingsModal() {
  if (isTauri()) {
    appSettings = await invoke<AppSettings>("get_settings");
  }
  $<HTMLSelectElement>("themeSelect").value = appSettings.theme || "dark";
  $<HTMLInputElement>("draftsDirInput").value = appSettings.drafts_dir || "";
  $<HTMLInputElement>("localOnlyCheckbox").checked = isActiveWorkspaceLocalOnly();
  $<HTMLInputElement>("allowRecordingCheckbox").checked = appSettings.allow_recording ?? false;
  $<HTMLInputElement>("allowLiveRecordingCheckbox").checked = appSettings.allow_live_recording ?? false;
  $<HTMLInputElement>("allowAgentCheckbox").checked = appSettings.allow_agent_control ?? false;
  $("allowRecordingGroup").classList.toggle("hidden", !canRecord());
  $("allowAgentGroup").classList.toggle("hidden", !canRecord());
  const activeWsObj = workspaces.find((w) => w.path === activeWorkspace);
  $<HTMLSelectElement>("workspaceFormatSelect").value = activeWsObj?.format || "http";
  // Anonymous is always .http files, outside Git.
  for (const id of ["localOnlyCheckbox", "workspaceFormatSelect"]) {
    $(id).closest(".field-group")?.classList.toggle("hidden", isAnonymous());
  }
  $("settingsModal").classList.remove("hidden");
}

$("settingsBtn").onclick = openSettingsModal;
$<HTMLSelectElement>("themeSelect").onchange = (e) => {
  applyTheme((e.target as HTMLSelectElement).value);
};
$("browseDraftsBtn").onclick = async () => {
  if (!isTauri()) return showToast("Run `npm run tauri dev` to browse folders");
  const picked = await invoke<string | null>("pick_folder");
  if (picked) $<HTMLInputElement>("draftsDirInput").value = picked;
};
$("resetDraftsBtn").onclick = () => {
  $<HTMLInputElement>("draftsDirInput").value = "";
};
$("saveSettingsBtn").onclick = async () => {
  const theme = $<HTMLSelectElement>("themeSelect").value;
  const rawDir = $<HTMLInputElement>("draftsDirInput").value.trim();
  const localOnly = $<HTMLInputElement>("localOnlyCheckbox").checked;
  const wsFormat = $<HTMLSelectElement>("workspaceFormatSelect").value as "http" | "bru" | "json" | "yaml" | "auto";
  const next: AppSettings = {
    theme,
    drafts_dir: rawDir || null,
    allow_recording: $<HTMLInputElement>("allowRecordingCheckbox").checked,
    allow_live_recording: $<HTMLInputElement>("allowLiveRecordingCheckbox").checked,
    allow_agent_control: $<HTMLInputElement>("allowAgentCheckbox").checked,
  };
  if (isTauri()) {
    try {
      // Asks the user in a system dialog when this allows something new.
      await invoke("save_settings", { settings: next });
    } catch (err) {
      return showToast(String(err));
    }
  }
  appSettings = next;
  applyTheme(theme);
  if (rawDir) localStorage.setItem("bidhero_drafts_dir", rawDir);
  else localStorage.removeItem("bidhero_drafts_dir");

  if (isTauri()) {
    if (activeWorkspace && !isAnonymous()) {
      await invoke("set_workspace_local_only", { path: activeWorkspace, localOnly });
      const saved = await invoke<SavedWorkspace[]>("set_workspace_format", {
        path: activeWorkspace,
        format: wsFormat,
      });
      workspaces = withAnonymous(saved, anonymousPath);
    }
    await loadWorkspaceContents();
  } else {
    if (workspaces.length === 0) {
      workspaces = [{ name: "preview", path: "/preview", local_only: localOnly, format: wsFormat }];
      activeWorkspace = "/preview";
    } else {
      const ws = workspaces.find((w) => w.path === activeWorkspace);
      if (ws) {
        ws.local_only = localOnly;
        ws.format = wsFormat;
      }
    }
    renderGitBadge();
  }
  $("settingsModal").classList.add("hidden");
  showToast("Settings saved");
};

// Collection Runner Modal
async function runCollectionModal(node: CollectionNode) {
  $("runnerTitle").textContent = `Collection Runner: ${node.display_name}`;
  setHtml($("runnerSummary"), html`<span>Running ${node.requests.length} request(s)...</span>`);
  $("runnerStepsList").innerHTML = "";
  $("runnerModal").classList.remove("hidden");

  if (!isTauri() || !activeWorkspace) {
    setHtml($("runnerSummary"), html`
      <span>Total: <b>${node.requests.length}</b></span>
      <span class="assert-pass">Passed: ${node.requests.length}</span>
      <span class="meta-text">Preview mode</span>`);
    setHtml(
      $("runnerStepsList"),
      html`${node.requests.map(
        (r) => html`
      <div class="git-change-row">
        <div class="git-change-left">
          <span class="method-tag method-${r.method}">${r.method}</span>
          <span>${r.name}</span>
        </div>
        <span class="assert-pass">200 Preview</span>
      </div>`
      )}`
    );
    return;
  }

  try {
    const report = await invoke<CollectionRunReport>("run_collection", {
      workspacePath: activeWorkspace,
      relFile: node.file_path,
      activeEnv: activeEnvName || null,
    });
    setHtml($("runnerSummary"), html`
      <span>Total: <b>${report.total}</b></span>
      <span class="assert-pass">Passed: ${report.passed}</span>
      <span class="${report.failed > 0 ? "assert-fail" : "meta-text"}">Failed: ${report.failed}</span>
      <span class="meta-text">${report.total_elapsed_ms} ms</span>`);
    const steps = report.steps.map((s) => {
        const badge = s.passed
          ? html`<span class="assert-pass">${s.status ?? 200} · ${s.elapsed_ms}ms</span>`
          : html`<span class="assert-fail">${s.error || `Status ${s.status}`}</span>`;
        return html`
          <div class="git-change-row">
            <div class="git-change-left">
              <span class="method-tag method-${s.method}">${s.method}</span>
              <span>${s.name}</span>
            </div>
            ${badge}
          </div>`;
      });
    setHtml($("runnerStepsList"), html`${steps}`);
  } catch (e) {
    setHtml($("runnerSummary"), html`<span class="assert-fail">${String(e)}</span>`);
  }
}

/** Load test a whole file, or one request of it. */
async function loadTestModal(node: CollectionNode, req?: CollectionRequestItem) {
  if (!isTauri() || !activeWorkspace) return showToast("Load tests run only in the desktop app");
  if (activeNode?.file_path === node.file_path && hasUnsavedChanges()) {
    const message = `A load test uses the saved file, and ${node.file_path} has changes that are not saved.`;
    if (!(await askDialog("Save changes first?", message, [{ value: "save", label: "Save" }]))) return;
    try {
      await saveCurrentCollection();
    } catch (err) {
      return showToast(`Could not save: ${String(err)}`);
    }
  }
  try {
    const content = await invoke<string>("read_http_file", { path: resolveFilePath(node.file_path) });
    const doc = await invoke<ParsedHttpFile>("parse_http_content", { content, filePath: node.file_path });
    openLoadTest({
      workspacePath: activeWorkspace,
      relFile: node.file_path,
      index: req?.index,
      title: req?.name || node.file_path,
      env: activeEnvName || null,
      settings: doc.load ?? [],
      onSaved: (settings) => {
        if (activeNode?.file_path !== node.file_path) return;
        // Otherwise the next save of the open request would bring the old settings back.
        currentDoc.load = settings;
        const saved = JSON.parse(savedDoc) as ParsedHttpFile;
        saved.load = settings;
        savedDoc = JSON.stringify(saved);
      },
    });
  } catch (err) {
    showToast(`Could not open the load test: ${String(err)}`);
  }
}
if (isTauri()) setupLoadTest();

// Local Mock Server Modal
function renderMockStatus(dto: MockStatusDto) {
  const badge = $("mockStatusBadge");
  if (dto.running) {
    badge.textContent = `Running http://127.0.0.1:${dto.port}`;
    badge.className = "status-pill status-ok";
    $("stopMockBtn").classList.remove("hidden");
  } else {
    badge.textContent = "Stopped";
    badge.className = "status-pill";
    $("stopMockBtn").classList.add("hidden");
  }

  if (dto.routes.length === 0) {
    setHtml($("mockRoutesList"), html`<div class="empty-hint" style="padding:10px">Start the mock server to expose your collection endpoints locally.</div>`);
  } else {
    setHtml(
      $("mockRoutesList"),
      html`${dto.routes.map(
        (r) => html`
      <div class="git-change-row">
        <div class="git-change-left">
          <span class="method-tag method-${r.method}">${r.method}</span>
          <span class="git-change-path">${r.path}</span>
        </div>
        <span class="meta-text">${r.collection} / ${r.name}</span>
      </div>`
      )}`
    );
  }
}

$("mockBtn").onclick = async () => {
  if (isTauri()) {
    const status = await invoke<MockStatusDto>("get_mock_status");
    renderMockStatus(status);
  } else {
    renderMockStatus({ running: false, port: null, routes: [] });
  }
  $("mockModal").classList.remove("hidden");
};

$("startMockBtn").onclick = async () => {
  const port = Number($<HTMLInputElement>("mockPortInput").value) || 4567;
  if (!isTauri() || !activeWorkspace) {
    renderMockStatus({
      running: true,
      port,
      routes: treeNodes
        .filter((n) => !n.is_draft)
        .flatMap((n) =>
          n.requests.map((r) => ({
            method: r.method,
            path: r.url.replace(/\{\{[^}]+\}\}/g, ""),
            collection: n.display_name,
            name: r.name,
          }))
        ),
    });
    return showToast(`Mock preview on :${port}`);
  }
  try {
    const dto = await invoke<MockStatusDto>("start_mock", {
      workspacePath: activeWorkspace,
      port,
    });
    renderMockStatus(dto);
    showToast(`Mock server started on :${dto.port}`);
  } catch (e) {
    showToast(String(e));
  }
};

$("stopMockBtn").onclick = async () => {
  if (!isTauri()) {
    renderMockStatus({ running: false, port: null, routes: [] });
    return;
  }
  const dto = await invoke<MockStatusDto>("stop_mock");
  renderMockStatus(dto);
  showToast("Mock server stopped");
};

// 1-Click Edge Panel Toggles + Drag-to-Resize (Left Sidebar & Right Response Pane)
const layoutEl = document.querySelector(".layout") as HTMLElement;
const workspaceMainEl = $("workspaceMain");
const toggleSidebarBtn = $("toggleSidebarBtn");
const toggleResponseBtn = $("toggleResponseBtn");

function applyPanelStates() {
  const hideSidebar = localStorage.getItem("bidhero_hide_sidebar") === "1";
  const hideResponse = localStorage.getItem("bidhero_hide_response") === "1";
  layoutEl.classList.toggle("sidebar-collapsed", hideSidebar);
  workspaceMainEl.classList.toggle("response-collapsed", hideResponse);

  const savedSbW = localStorage.getItem("bidhero_sidebar_width");
  if (savedSbW) {
    document.documentElement.style.setProperty("--sidebar-width", `${savedSbW}px`);
  }
  const savedSplit = localStorage.getItem("bidhero_split_ratio");
  if (savedSplit) {
    const ratio = Number(savedSplit);
    if (ratio > 0.2 && ratio < 0.8) {
      document.documentElement.style.setProperty("--split-left", `${ratio}fr`);
      document.documentElement.style.setProperty("--split-right", `${1 - ratio}fr`);
    }
  }
}

attachDragOrClick(
  toggleSidebarBtn,
  () => {
    const next = !layoutEl.classList.contains("sidebar-collapsed");
    localStorage.setItem("bidhero_hide_sidebar", next ? "1" : "0");
    applyPanelStates();
  },
  (e) => {
    if (layoutEl.classList.contains("sidebar-collapsed")) {
      localStorage.setItem("bidhero_hide_sidebar", "0");
      layoutEl.classList.remove("sidebar-collapsed");
    }
    const clamped = Math.max(180, Math.min(460, e.clientX));
    document.documentElement.style.setProperty("--sidebar-width", `${clamped}px`);
    localStorage.setItem("bidhero_sidebar_width", String(Math.round(clamped)));
  }
);

attachDragOrClick(
  toggleResponseBtn,
  () => {
    const next = !workspaceMainEl.classList.contains("response-collapsed");
    localStorage.setItem("bidhero_hide_response", next ? "1" : "0");
    applyPanelStates();
  },
  (e) => {
    if (workspaceMainEl.classList.contains("response-collapsed")) {
      localStorage.setItem("bidhero_hide_response", "0");
      workspaceMainEl.classList.remove("response-collapsed");
    }
    const rect = workspaceMainEl.getBoundingClientRect();
    if (rect.width <= 0) return;
    const ratio = Math.max(0.25, Math.min(0.75, (e.clientX - rect.left) / rect.width));
    document.documentElement.style.setProperty("--split-left", `${ratio.toFixed(3)}fr`);
    document.documentElement.style.setProperty("--split-right", `${(1 - ratio).toFixed(3)}fr`);
    localStorage.setItem("bidhero_split_ratio", ratio.toFixed(3));
  }
);

// Recording: the app plays a script here while the Rust side captures the window.
// Timed waits live on the Rust side, since WebKit slows page timers in a covered window.
let endRecording: (() => void) | null = null;
let maskSecrets: Masker = (text) => text;
let pageMask: PageMask | null = null;

const RECORDER_TABS: Record<string, () => void> = {
  response_body: () => setRightTab("body"),
  response_headers: () => setRightTab("headers"),
  response_tests: () => setRightTab("tests"),
  request_preview: () => setRightTab("request"),
};

/** Drop the user's own input during a recording; the script's synthetic events still pass. */
const BLOCKED_WHILE_RECORDING = ["keydown", "beforeinput", "mousedown", "mouseup", "click", "dblclick", "contextmenu", "pointerdown", "paste", "drop"];
function blockUserInput(e: Event) {
  if (!e.isTrusted) return;
  e.preventDefault();
  e.stopImmediatePropagation();
}

function blockInput(block: boolean) {
  for (const type of BLOCKED_WHILE_RECORDING) {
    if (block) window.addEventListener(type, blockUserInput, true);
    else window.removeEventListener(type, blockUserInput, true);
  }
}

/** Values to hide from a recording or an agent. Fails if they cannot be read, since they could not be hidden. */
const privateValues = async (workspacePath = activeWorkspace): Promise<string[]> =>
  isTauri() && workspacePath
    ? invoke<string[]>("get_private_values", { workspacePath })
    : [];

/** `requested`: a folder the user agreed to open for this recording only. */
async function beginRecording(requested: string | null): Promise<{ workspace: string }> {
  const workspace = requested ?? activeWorkspace;
  if (!workspace) throw new Error("Open a workspace in BidHero before recording");
  const switching = workspace !== activeWorkspace;
  // Both workspaces: something of the current one can still be on screen.
  const secrets = await privateValues();
  if (switching) secrets.push(...(await privateValues(workspace)));
  if (endRecording) throw new Error("A recording is already running");
  if (document.querySelector(".modal:not(.hidden)")) {
    throw new Error("Close the open dialog in BidHero before recording");
  }
  closeAllOverlays();
  if (!switching) {
    const problem = await loadWorkspaceContents();
    if (problem) throw new Error(problem);
  }

  // Everything a script can change, so the user gets their window back as it was.
  const before = { activeWorkspace, workspaces, treeNodes, treeUnreadable, currentGitInfo };
  const doc = currentDoc;
  const node = activeNode;
  const index = activeRequestIndex;
  const globals = sessionGlobals;
  const envs = loadedEnvs;
  const envName = activeEnvName;
  const theme = document.documentElement.getAttribute("data-theme") || "dark";
  const closed = editorClosed;
  const saved = savedDoc;
  const badge = { markup: raw(reqAuthorBadge.innerHTML), cls: reqAuthorBadge.className };
  const builderTab = document.querySelector<HTMLElement>(".btab.active");
  const rightTab = document.querySelector<HTMLElement>("#responsePane .active");
  const response = captureResponse();

  currentDoc = structuredClone(doc);
  sessionGlobals = { ...globals };
  (document.activeElement as HTMLElement | null)?.blur();
  document.documentElement.classList.add("recording");
  blockInput(true);
  maskSecrets = createMasker(secrets);
  pageMask = maskWhileRecording(document.body, maskSecrets);

  endRecording = () => {
    endRecording = null;
    // Before anything below renders, so the real values are put back.
    pageMask?.remove();
    pageMask = null;
    document.documentElement.classList.remove("recording");
    blockInput(false);
    closeAllOverlays();
    ({ activeWorkspace, workspaces, treeNodes, treeUnreadable, currentGitInfo } = before);
    currentDoc = doc;
    activeNode = node;
    activeRequestIndex = index;
    editorClosed = closed;
    savedDoc = saved;
    sessionGlobals = globals;
    loadedEnvs = envs;
    renderEnvDropdown(Object.keys(envs).sort(), envName);
    document.documentElement.setAttribute("data-theme", theme);
    renderWorkspaceDropdown();
    renderGitBadge();
    renderSaveMenu();
    renderVisualBuilder();
    renderSidebarTree();
    setHtml(reqAuthorBadge, badge.markup);
    reqAuthorBadge.className = badge.cls;
    builderTab?.click();
    rightTab?.click();
    for (const { el, markup, cls } of response) {
      setHtml(el, markup);
      el.className = cls;
    }
  };
  if (switching) {
    try {
      if (!workspaces.some((w) => w.path === workspace)) {
        // On screen only: the saved list does not change.
        const name = workspace.split("/").pop() || workspace;
        workspaces = [...workspaces, { name, path: workspace, local_only: false, format: "http" }];
      }
      const problem = await openWorkspace(workspace);
      if (problem) throw new Error(problem);
    } catch (err) {
      endRecording();
      throw err;
    }
  }
  return { workspace };
}

function findCollection(file: string): CollectionNode {
  const node = treeNodes.find((n) => n.file_path === file);
  if (!node) throw new Error(`No collection '${file}' in the open workspace`);
  return node;
}

// Agent control: the same channel, outside a recording. See src/agent.
let agentActing = false;
/** The open document as the agent left it, if every unsaved change in it is the agent's. */
let agentDoc: string | null = null;
let endSnapshot: (() => void) | null = null;

const agentContext = () => ({
  recording: endRecording !== null,
  ownEdits: !hasUnsavedChanges() || JSON.stringify(currentDoc) === agentDoc,
});
setGate((command) => (agentActing ? refuseCall(command, agentContext()) : null));

const refuseControl = (code: string, el?: HTMLElement) =>
  refuseCode(code, agentContext()) ??
  (el?.matches(".ctx-danger, .btn-danger") ? "it deletes something, so only the user can click it" : null);

/** Use one control and wait until the app has finished reacting. */
async function useControl(step: AgentStep) {
  const refusal = refuseControl(step.code);
  if (refusal) throw new Error(`'${step.code}' is off limits: ${refusal}`);
  const { ownEdits } = agentContext();
  agentActing = true;
  try {
    const errors = await runToQuiet(() => {
      if (step.action === "type") {
        typeText(step.code, step.text);
        hideVarAutocomplete();
      } else if (step.action === "menu") openMenu(step.code);
      else click(step.code);
    });
    return { ...pageState(), errors };
  } finally {
    agentActing = false;
    agentDoc = ownEdits ? JSON.stringify(currentDoc) : null;
  }
}

/** Mask private values and hold the page still until the returned function is called. */
async function freezePage() {
  const mask = createMasker(await privateValues());
  endSnapshot?.();
  const pageMasking = maskWhileRecording(document.body, mask);
  document.documentElement.classList.add("recording");
  blockInput(true);
  return () => {
    blockInput(false);
    document.documentElement.classList.remove("recording");
    pageMasking.remove();
  };
}

async function playAgentStep(step: RecorderStep): Promise<unknown> {
  switch (step.action) {
    case "list": {
      const release = await freezePage();
      try {
        return describePage(refuseControl);
      } finally {
        release();
      }
    }
    case "begin_snapshot": {
      const release = await freezePage();
      endSnapshot = () => {
        endSnapshot = null;
        release();
      };
      try {
        const report = describePage(refuseControl);
        if (step.labels) {
          const removeLabels = showLabels();
          endSnapshot = () => {
            endSnapshot = null;
            removeLabels();
            release();
          };
        }
        return report;
      } catch (err) {
        endSnapshot();
        throw err;
      }
    }
    case "end_snapshot":
      return endSnapshot?.();
    case "click":
    case "menu":
    case "type": {
      maskSecrets = createMasker(await privateValues());
      const { errors, ...state } = await useControl(step);
      const hide = (text: string | null) => (text === null ? null : maskSecrets(text));
      return {
        dialog: hide(state.dialog),
        message: hide(state.message),
        problem: hide(state.problem),
        toast: hide(state.toast),
        response: hide(state.response),
        errors: errors.map(maskSecrets),
      };
    }
    default:
      throw new Error("No recording is running");
  }
}

async function playRecorderStep(step: RecorderStep): Promise<unknown> {
  if (step.action === "begin") return beginRecording(step.workspace);
  if (step.action === "end") return endRecording?.();
  if (!endRecording) return playAgentStep(step);
  if (step.action === "click" || step.action === "menu" || step.action === "type") {
    const { errors } = await useControl(step);
    if (errors.length) throw new Error(errors[0]);
    return;
  }
  closeAllOverlays();
  if (editorClosed && ["set_url", "set_body", "send"].includes(step.action)) {
    throw new Error("No request is open; start with open_request");
  }

  switch (step.action) {
    case "open_request": {
      const node = findCollection(step.file);
      if (!node.requests[step.index]) throw new Error(`'${step.file}' has no request ${step.index}`);
      return selectRequest(node, step.index);
    }
    case "set_url":
      getActiveReq().url = step.url;
      return renderVisualBuilder();
    case "set_body":
      getActiveReq().body = step.body;
      return renderVisualBuilder();
    case "select_tab": {
      const show = RECORDER_TABS[step.tab];
      if (show) return show();
      return document.querySelector<HTMLElement>(`.btab[data-btab="${step.tab}"]`)?.click();
    }
    case "send":
      await sendActiveRequest();
      if (respStatus.textContent === "Error") throw new Error(responseBody.textContent || "Request failed");
      return;
    case "run_collection":
      await runCollectionModal(findCollection(step.file));
      if (!$("runnerStepsList").childElementCount) {
        throw new Error($("runnerSummary").textContent?.trim() || "The collection did not run");
      }
      return;
    case "set_theme":
      // Not applyTheme(): that would also save it as the user's choice.
      return document.documentElement.setAttribute("data-theme", step.theme);
  }
}

if (canRecord()) {
  listen<{ id: number; step: RecorderStep }>("recorder-step", async ({ payload }) => {
    try {
      const value = await playRecorderStep(payload.step);
      pageMask?.refresh();
      await invoke("recorder_reply", { id: payload.id, value: value ?? null });
    } catch (err) {
      await invoke("recorder_reply", {
        id: payload.id,
        // Goes into the report, and a failed request names its URL.
        error: maskSecrets(err instanceof Error ? err.message : String(err)),
      });
    }
  }).catch((err) => console.warn("Recording is unavailable:", err));
}

// Init
applyPanelStates();
applyTheme(appSettings.theme);
refreshWorkspaces().catch((err) => {
  console.warn("Workspace load skipped:", err);
});
