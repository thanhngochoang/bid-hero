import { defineLightElement } from "./defineLightElement";

defineLightElement(
  "bh-sidebar",
  `
  <aside id="sidebar" class="sidebar">
    <div class="sidebar-search">
      <input data-code="tree.filter" id="sidebarFilter" class="input input-sm" type="text" placeholder="Filter requests..." />
    </div>

    <div class="sidebar-section">
      <div class="section-header">
        <span>COLLECTIONS</span>
        <button data-code="tree.new-collection" id="newCollectionBtn" class="icon-btn" title="New Collection">+</button>
      </div>
      <div id="collectionsTree" class="tree-root"></div>
    </div>

    <div class="sidebar-section">
      <div class="section-header">
        <span>DRAFTS</span>
        <button data-code="tree.new-request" id="newDraftBtn" class="icon-btn" title="New Request (⌘N)">+</button>
      </div>
      <div id="draftsTree" class="tree-root"></div>
    </div>
  </aside>
`
);
