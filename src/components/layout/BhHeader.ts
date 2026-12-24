import { defineLightElement } from "./defineLightElement";

defineLightElement(
  "bh-header",
  `
  <header class="topbar">
    <div class="topbar-left">
      <div class="brand" title="BidHero">
        <svg width="19" height="19" viewBox="8 4 50 56" aria-hidden="true">
          <path class="brand-b" d="M13 11h22c8 0 13 4 13 10 0 4-2 7-6 9 5 2 8 6 8 11 0 7-6 12-15 12H13V11zm9 8v9h11c3 0 5-2 5-4.5S36 19 33 19H22zm0 17v9h12c4 0 6-2 6-4.5S38 36 34 36H22z" />
          <polygon class="brand-bolt" points="44,4 21,33 34,33 23,60 53,26 39,26" stroke-width="2.5" stroke-linejoin="round"/>
        </svg>
        <span class="brand-rest">idHero</span>
      </div>
      <div id="workspaceDropdown" class="split-btn-group method-dropdown">
        <button id="addWorkspaceBtn" type="button" class="btn btn-secondary split-main" title="Add Workspace">+</button>
        <button id="workspaceTrigger" type="button" class="select workspace-trigger split-arrow-select" aria-haspopup="listbox" aria-expanded="false">
          <span id="workspaceTriggerLabel">No Workspace</span>
        </button>
        <div id="workspaceMenu" class="method-menu hidden" style="left:0;right:auto;min-width:200px;"></div>
      </div>
      <div id="importSplitGroup" class="split-btn-group">
        <button id="importCurlBtn" class="btn btn-primary split-main" type="button">Import<span class="import-suffix"> cURL</span></button>
        <button id="importSplitTrigger" class="btn btn-primary split-arrow" type="button" aria-haspopup="menu" aria-expanded="false" title="More import formats">▾</button>
        <div id="importSplitMenu" class="method-menu hidden" style="left:0;right:auto;min-width:240px;">
          <button type="button" id="openOpenApiBtn" class="ctx-item">Import JSON / YAML (Postman, Insomnia, OpenAPI)</button>
          <button type="button" id="importBidBtn" class="ctx-item">Import Collection (.bid)</button>
        </div>
      </div>
    </div>

    <div class="topbar-right">
      <div class="split-btn-group">
        <button id="editEnvBtn" class="btn btn-secondary split-main" type="button" title="Manage / Add Environments">+</button>
        <button id="envTrigger" class="select workspace-trigger env-trigger split-arrow-select is-empty" type="button" aria-haspopup="listbox" aria-expanded="false" title="Active Environment">
          <span id="envTriggerLabel">-- No Env --</span>
        </button>
        <div id="envMenu" class="method-menu hidden" style="right:0;left:auto;min-width:165px;"></div>
      </div>
      <button id="openDocsBtn" class="btn btn-ghost topbar-secondary" title="Generate API Documentation">Docs</button>
      <button id="mockBtn" class="btn btn-ghost topbar-secondary" title="Local Mock Server">Mock</button>
      <div class="more-tools-wrap method-dropdown">
        <button id="moreToolsBtn" type="button" class="btn btn-ghost btn-help-square" title="Docs & Mock Server">⋯</button>
        <div id="moreToolsMenu" class="method-menu hidden" style="right:0;left:auto;min-width:155px;">
          <button type="button" id="moreDocsBtn" class="ctx-item">API Docs</button>
          <button type="button" id="moreMockBtn" class="ctx-item">Mock Server</button>
        </div>
      </div>
      <div class="git-pill-wrap">
        <button id="gitBtn" class="btn git-sync-pill" type="button" title="Git Sync (⌘G)">
          <span id="gitPillText">Git</span>
          <span id="gitPillStats" class="git-pill-stats"></span>
        </button>
        <div id="gitHoverTooltip" class="git-hover-tooltip hidden"></div>
      </div>
      <button id="shortcutsBtn" class="btn btn-ghost btn-help-square" title="Keyboard Shortcuts (⌘/)">?</button>
      <button id="settingsBtn" class="btn btn-ghost" title="Settings (⌘,)">⚙<span class="settings-label"> Settings</span></button>
    </div>
  </header>
`
);
