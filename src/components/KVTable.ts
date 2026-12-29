import { $ } from "../utils/format";

export function renderKVTable(
  containerId: string,
  rows: [string, string][],
  keyPlaceholder: string,
  valPlaceholder: string,
  onChange: (next: [string, string][]) => void,
  onAfterDelete?: () => void
) {
  const container = $(containerId);
  container.innerHTML = "";
  // "envVarsTable" -> "env-vars.0.key"
  const code = containerId.replace(/Table$/, "").replace(/[A-Z]/g, (c) => `-${c.toLowerCase()}`);
  if (rows.length === 0) {
    const empty = document.createElement("div");
    empty.className = "empty-hint";
    empty.textContent = "No items yet.";
    container.appendChild(empty);
    return;
  }

  rows.forEach(([k, v], idx) => {
    const row = document.createElement("div");
    row.className = "kv-row";

    const kIn = document.createElement("input");
    kIn.className = "kv-input";
    kIn.dataset.code = `${code}.${idx}.key`;
    kIn.placeholder = keyPlaceholder;
    kIn.value = k;
    kIn.oninput = () => {
      rows[idx][0] = kIn.value;
      onChange(rows);
    };

    const vIn = document.createElement("input");
    vIn.className = "kv-input";
    vIn.dataset.code = `${code}.${idx}.value`;
    vIn.placeholder = valPlaceholder;
    vIn.value = v;
    vIn.oninput = () => {
      rows[idx][1] = vIn.value;
      onChange(rows);
    };

    const del = document.createElement("button");
    del.className = "icon-btn";
    del.dataset.code = `${code}.${idx}.delete`;
    del.textContent = "✕";
    del.onclick = () => {
      rows.splice(idx, 1);
      onChange(rows);
      onAfterDelete?.();
    };

    row.append(kIn, vIn, del);
    container.appendChild(row);
  });
}
