import { defineLightElement } from "./defineLightElement";

defineLightElement(
  "bh-sidebar",
  `
  <aside id="sidebar" class="sidebar">
    <div class="sidebar-search">
      <input id="sidebarFilter" class="input input-sm" type="text" placeholder="Filter requests..." />
    </div>

    <div class="sidebar-section">
      <div class="section-header">
        <span>COLLECTIONS</span>
        <button id="newCollectionBtn" class="icon-btn" title="New Collection">+</button>
      </div>
      <div id="collectionsTree" class="tree-root"></div>
    </div>

    <div class="sidebar-section">
      <div class="section-header">
        <span>DRAFTS</span>
        <button id="newDraftBtn" class="icon-btn" title="New Request (⌘N)">+</button>
      </div>
      <div id="draftsTree" class="tree-root"></div>
    </div>
  </aside>
`
);
