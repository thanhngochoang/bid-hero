import { raw, setHtml } from "../../utils/html";

export function defineLightElement(tag: string, template: string) {
  if (customElements.get(tag)) return;
  customElements.define(
    tag,
    class extends HTMLElement {
      connectedCallback() {
        if (this.dataset.mounted) return;
        this.dataset.mounted = "1";
        setHtml(this, raw(template));
      }
    }
  );
}
