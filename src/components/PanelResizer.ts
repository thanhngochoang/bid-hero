export function attachDragOrClick(
  btn: HTMLElement,
  onClick: () => void,
  onDrag: (e: MouseEvent) => void
) {
  btn.addEventListener("mousedown", (startEv) => {
    if (startEv.button !== 0) return;
    startEv.preventDefault();
    const startX = startEv.clientX;
    const startY = startEv.clientY;
    let moved = false;
    btn.classList.add("dragging");

    const onMove = (moveEv: MouseEvent) => {
      if (Math.abs(moveEv.clientX - startX) > 3 || Math.abs(moveEv.clientY - startY) > 3) {
        moved = true;
      }
      if (moved) onDrag(moveEv);
    };

    const onUp = () => {
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", onUp);
      btn.classList.remove("dragging");
      if (!moved) onClick();
    };

    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
  });
}
