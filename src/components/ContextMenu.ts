const ctxMenuEl = () => document.getElementById("contextMenu")!;

export function hideContextMenu() {
  const menu = ctxMenuEl();
  menu.classList.add("hidden");
  menu.innerHTML = "";
}

export function showContextMenu(x: number, y: number, items: HTMLElement[]) {
  const menu = ctxMenuEl();
  menu.innerHTML = "";
  items.forEach((it) => menu.appendChild(it));
  menu.classList.remove("hidden");
  menu.style.left = `${Math.min(x, window.innerWidth - 220)}px`;
  menu.style.top = `${Math.max(Math.min(y, window.innerHeight - menu.offsetHeight - 8), 0)}px`;
}

export function makeCtxBtn(code: string, label: string, onClick: () => void, danger = false): HTMLButtonElement {
  const btn = document.createElement("button");
  btn.type = "button";
  btn.dataset.code = `menu.${code}`;
  btn.className = danger ? "ctx-item ctx-danger" : "ctx-item";
  btn.textContent = label;
  btn.addEventListener("click", (e) => {
    e.stopPropagation();
    hideContextMenu();
    onClick();
  });
  return btn;
}

export function makeCtxSep(): HTMLDivElement {
  const d = document.createElement("div");
  d.className = "ctx-sep";
  return d;
}
