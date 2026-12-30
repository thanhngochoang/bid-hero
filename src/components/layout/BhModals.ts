import { defineLightElement } from "./defineLightElement";

defineLightElement(
  "bh-modals",
  `
  <div id="askModal" class="modal hidden" role="alertdialog" aria-modal="true" aria-labelledby="askTitle" aria-describedby="askMessage">
    <div class="modal-card ask-card">
      <div class="modal-header">
        <h3 id="askTitle"></h3>
        <button data-code="ask.dismiss" id="askCloseBtn" class="icon-btn" type="button" title="Cancel">✕</button>
      </div>
      <p id="askMessage" class="ask-message"></p>
      <input data-code="ask.text" id="askInput" class="input hidden" type="text" spellcheck="false" autocapitalize="off" autocomplete="off" />
      <p id="askError" class="ask-error" role="alert"></p>
      <div id="askActions" class="modal-actions"></div>
    </div>
  </div>

  <div id="curlModal" class="modal hidden">
    <div class="modal-card">
      <div class="modal-header">
        <h3>Import cURL</h3>
        <button data-code="curl.close" class="icon-btn close-modal" data-modal="curlModal">✕</button>
      </div>
      <textarea data-code="curl.text" id="curlInput" class="modal-textarea" placeholder="Paste curl command here (from Chrome DevTools, Swagger, etc.)..."></textarea>
      <div class="modal-actions">
        <button data-code="curl.to-draft" id="importAsDraftBtn" class="btn btn-secondary">Save to Drafts</button>
        <button data-code="curl.to-collection" id="importAsCollectionBtn" class="btn btn-primary">Add to Collection</button>
      </div>
    </div>
  </div>

  <div id="envModal" class="modal hidden">
    <div class="modal-card">
      <div class="modal-header">
        <h3>Environments</h3>
        <button data-code="env.close" class="icon-btn close-modal" data-modal="envModal">✕</button>
      </div>
      <div class="env-toolbar">
        <div class="tab-group">
          <button data-code="env.shared" id="envSharedBtn" class="tab-btn active">Shared (Git)</button>
          <button data-code="env.private" id="envPrivateBtn" class="tab-btn">Private (Local only)</button>
        </div>
        <div class="env-selector-row">
          <select data-code="env.name" id="envNameSelect" class="select"></select>
          <button data-code="env.new" id="addEnvProfileBtn" class="btn btn-secondary btn-xs" type="button">+ New Env</button>
          <button data-code="env.delete" id="delEnvProfileBtn" class="btn btn-ghost btn-xs" type="button" title="Delete environment">✕</button>
        </div>
      </div>
      <div class="kv-header">
        <span>Environment Variables</span>
        <button data-code="env.add-var" id="addEnvVarBtn" class="btn btn-ghost btn-xs" type="button">+ Add Variable</button>
      </div>
      <div id="envVarsTable" class="kv-table env-kv-scroll"></div>
      <div class="modal-actions">
        <button data-code="env.save" id="saveEnvBtn" class="btn btn-primary">Save</button>
      </div>
    </div>
  </div>

  <div id="gitModal" class="modal hidden">
    <div class="modal-card">
      <div class="modal-header">
        <h3>Git Workspace Sync</h3>
        <button data-code="git.close" class="icon-btn close-modal" data-modal="gitModal">✕</button>
      </div>
      <div id="gitConfigBox" class="git-config-box"></div>
      <div id="gitChangesList" class="git-changes-list"></div>
      <input data-code="git.message" id="gitCommitMsg" class="input" type="text" placeholder="Commit message (e.g. feat: add auth requests)" />
      <div class="modal-actions">
        <button data-code="git.refresh" id="gitRefreshBtn" class="btn btn-ghost">Refresh</button>
        <button data-code="git.abort" id="gitAbortBtn" class="btn btn-ghost hidden">Abort Merge</button>
        <button data-code="git.pull" id="gitPullBtn" class="btn btn-secondary">Pull</button>
        <button data-code="git.push" id="gitPushBtn" class="btn btn-primary">Commit & Push</button>
      </div>
      <pre id="gitActionOut" class="git-action-box hidden"></pre>
    </div>
  </div>

  <div id="rawModal" class="modal hidden">
    <div class="modal-card">
      <div class="modal-header">
        <h3 id="rawModalTitle">Raw .http File</h3>
        <button data-code="raw.close" class="icon-btn close-modal" data-modal="rawModal">✕</button>
      </div>
      <pre id="rawModalContent" class="git-status-box raw-modal-pre"></pre>
      <div class="modal-actions">
        <button data-code="raw.copy" id="copyRawBtn" class="btn btn-primary">Copy .http</button>
      </div>
    </div>
  </div>

  <div id="shortcutsModal" class="modal hidden">
    <div class="modal-card">
      <div class="modal-header">
        <h3>Keyboard Shortcuts</h3>
        <button data-code="help.close" class="icon-btn close-modal" data-modal="shortcutsModal">✕</button>
      </div>
      <div class="shortcuts-grid">
        <div class="shortcut-row"><span>Send Request</span><kbd>⌘ / Ctrl + ↵</kbd></div>
        <div class="shortcut-row"><span>Save Collection / Draft</span><kbd>⌘ / Ctrl + S</kbd></div>
        <div class="shortcut-row"><span>New Request</span><kbd>⌘ / Ctrl + N</kbd></div>
        <div class="shortcut-row"><span>Import cURL</span><kbd>⌘ / Ctrl + I</kbd></div>
        <div class="shortcut-row"><span>Focus URL Bar</span><kbd>⌘ / Ctrl + L</kbd></div>
        <div class="shortcut-row"><span>Filter Requests</span><kbd>⌘ / Ctrl + K</kbd></div>
        <div class="shortcut-row"><span>Git Sync</span><kbd>⌘ / Ctrl + G</kbd></div>
        <div class="shortcut-row"><span>Environments</span><kbd>⌘ / Ctrl + E</kbd></div>
        <div class="shortcut-row"><span>Settings</span><kbd>⌘ / Ctrl + ,</kbd></div>
        <div class="shortcut-row"><span>Close Modal / Menu</span><kbd>Esc</kbd></div>
      </div>
    </div>
  </div>

  <div id="settingsModal" class="modal hidden">
    <div class="modal-card">
      <div class="modal-header">
        <h3>Settings</h3>
        <button data-code="settings.close" class="icon-btn close-modal" data-modal="settingsModal">✕</button>
      </div>
      <div class="field-group">
        <label>Theme</label>
        <select data-code="settings.theme" id="themeSelect" class="select">
          <option value="dark">Dark (Default)</option>
          <option value="midnight">Midnight Blue</option>
          <option value="light">Light</option>
        </select>
      </div>
      <div class="field-group">
        <label>Drafts Folder (empty = Workspace root)</label>
        <div class="settings-path-row">
          <input data-code="settings.drafts-dir" id="draftsDirInput" class="input" type="text" placeholder="Default (Workspace root)" />
          <button data-code="settings.browse-drafts" id="browseDraftsBtn" class="btn btn-secondary" type="button">Browse...</button>
          <button data-code="settings.reset-drafts" id="resetDraftsBtn" class="btn btn-ghost" type="button">Reset</button>
        </div>
      </div>
      <div class="field-group">
        <label>Workspace Collection Format</label>
        <select data-code="settings.format" id="workspaceFormatSelect" class="select">
          <option value="http">.http (Default)</option>
          <option value="bru">.bru (Bruno)</option>
          <option value="json">.json (Postman / JSON)</option>
          <option value="yaml">.yaml / .yml (OpenAPI / Insomnia / YAML)</option>
          <option value="auto">Auto (.http + .bru + .json + .yaml)</option>
        </select>
      </div>
      <div class="field-group">
        <label class="checkbox-row">
          <input data-code="settings.local-only" id="localOnlyCheckbox" type="checkbox" />
          <span>Local-only Workspace (exclude <code>.http</code> & env via <code>.git/info/exclude</code>, no Git tracking)</span>
        </label>
      </div>
      <div id="allowRecordingGroup" class="field-group hidden">
        <label class="checkbox-row">
          <input data-code="settings.allow-recording" id="allowRecordingCheckbox" type="checkbox" />
          <span>Allow recording (AI agents using <code>bid-hero-mcp</code> can control and record this window against the mock server)</span>
        </label>
        <label class="checkbox-row">
          <input data-code="settings.allow-live" id="allowLiveRecordingCheckbox" type="checkbox" />
          <span>Allow live requests while recording (a script can send real requests to the hosts it lists; all others stay mocked)</span>
        </label>
      </div>
      <div id="allowAgentGroup" class="field-group hidden">
        <label class="checkbox-row">
          <input data-code="settings.allow-agent" id="allowAgentCheckbox" type="checkbox" />
          <span>Allow agent control (AI agents using <code>bid-hero-mcp</code> can see this window and use its buttons; Send reaches real servers and Save writes files)</span>
        </label>
      </div>
      <div class="modal-actions">
        <button data-code="settings.save" id="saveSettingsBtn" class="btn btn-primary">Save Settings</button>
      </div>
    </div>
  </div>

  <div id="openapiModal" class="modal hidden">
    <div class="modal-card">
      <div class="modal-header">
        <h3>Import JSON / YAML</h3>
        <button data-code="import-text.close" class="icon-btn close-modal" data-modal="openapiModal">✕</button>
      </div>
      <textarea data-code="import-text.text" id="openapiInput" class="modal-textarea" placeholder="Paste Postman Collection/Env, Insomnia JSON/YAML, OpenAPI 3.x, or request JSON/YAML here..."></textarea>
      <div class="modal-actions">
        <button data-code="import-text.browse" id="browseOpenApiBtn" class="btn btn-secondary" type="button">Load File...</button>
        <button data-code="import-text.run" id="runImportOpenApiBtn" class="btn btn-primary" type="button">Import to Workspace</button>
      </div>
    </div>
  </div>

  <div id="docsModal" class="modal hidden">
    <div class="modal-card">
      <div class="modal-header">
        <h3>Generated API Documentation (Markdown)</h3>
        <button data-code="docs.close" class="icon-btn close-modal" data-modal="docsModal">✕</button>
      </div>
      <pre id="docsContent" class="git-status-box raw-modal-pre"></pre>
      <div class="modal-actions">
        <button data-code="docs.copy" id="copyDocsBtn" class="btn btn-secondary" type="button">Copy Markdown</button>
        <button data-code="docs.save" id="saveDocsBtn" class="btn btn-primary" type="button">Save API-DOCS.md</button>
      </div>
    </div>
  </div>

  <div id="runnerModal" class="modal hidden">
    <div class="modal-card">
      <div class="modal-header">
        <h3 id="runnerTitle">Collection Runner</h3>
        <button data-code="runner.close" class="icon-btn close-modal" data-modal="runnerModal">✕</button>
      </div>
      <div id="runnerSummary" class="runner-summary"></div>
      <div id="runnerStepsList" class="git-changes-list"></div>
    </div>
  </div>

  <div id="loadModal" class="modal hidden">
    <div class="modal-card load-card">
      <div class="modal-header">
        <h3 id="loadTitle">Load test</h3>
        <button data-code="load.close" id="loadCloseBtn" class="icon-btn" type="button" title="Close and stop">✕</button>
      </div>
      <div class="load-form">
        <div class="load-row">
          <label class="load-field">Users<input data-code="load.users" id="loadUsers" class="input" type="text" spellcheck="false" autocapitalize="off" autocomplete="off" /></label>
          <label class="load-field">Duration (s)<input data-code="load.duration" id="loadDuration" class="input" type="text" spellcheck="false" autocapitalize="off" autocomplete="off" /></label>
          <label class="load-field">Ramp (s)<input data-code="load.ramp" id="loadRamp" class="input" type="text" spellcheck="false" autocapitalize="off" autocomplete="off" /></label>
          <span id="loadEnv" class="meta-text"></span>
        </div>
        <div class="load-row">
          <span>Fail when</span>
          <label class="load-field">p95 is over (ms)<input data-code="load.max-p95" id="loadMaxP95" class="input" type="text" spellcheck="false" autocapitalize="off" autocomplete="off" /></label>
          <label class="load-field">errors are over (%)<input data-code="load.max-errors" id="loadMaxErrors" class="input" type="text" spellcheck="false" autocapitalize="off" autocomplete="off" /></label>
        </div>
      </div>
      <p id="loadError" class="ask-error" role="alert"></p>
      <div class="modal-actions">
        <button data-code="load.save" id="loadSaveBtn" class="btn btn-secondary" type="button">Save to file</button>
        <button data-code="load.start" id="loadStartBtn" class="btn btn-primary" type="button">Start</button>
        <button data-code="load.stop" id="loadStopBtn" class="btn btn-danger hidden" type="button">Stop</button>
      </div>
      <div id="loadResult" class="load-result hidden">
        <div class="load-numbers">
          <div><span>Requests/s</span><b id="loadRate">–</b></div>
          <div><span>p95 (ms)</span><b id="loadP95">–</b></div>
          <div><span>Failed</span><b id="loadErrors">–</b></div>
          <div><span>Time</span><b id="loadTime">–</b></div>
        </div>
        <p id="loadVerdict" class="ask-message load-verdict" role="status"></p>
        <p id="loadNote" class="meta-text load-note"></p>
        <div class="load-charts">
          <figure><figcaption>Requests each second</figcaption>
            <div id="loadRateChart" class="chart"><svg role="img" aria-label="Requests each second"></svg><div class="chart-tip hidden"></div></div>
          </figure>
          <figure><figcaption id="loadP95Caption">p95 of each second (ms)</figcaption>
            <div id="loadP95Chart" class="chart"><svg role="img" aria-label="95th percentile response time of each second, in milliseconds"></svg><div class="chart-tip hidden"></div></div>
          </figure>
        </div>
        <div class="load-table">
          <table>
            <thead><tr><th>Request</th><th>Count</th><th>Failed</th><th>p50 (ms)</th><th>p95 (ms)</th></tr></thead>
            <tbody id="loadSteps"></tbody>
          </table>
        </div>
      </div>
    </div>
  </div>

  <div id="mockModal" class="modal hidden">
    <div class="modal-card">
      <div class="modal-header">
        <h3>Local Mock Server</h3>
        <button data-code="mock.close" class="icon-btn close-modal" data-modal="mockModal">✕</button>
      </div>
      <div class="env-toolbar">
        <div class="env-selector-row">
          <span id="mockStatusBadge" class="status-pill">Stopped</span>
          <input data-code="mock.port" id="mockPortInput" class="input input-sm" type="number" value="4567" style="width:90px" />
        </div>
        <div class="env-selector-row">
          <button data-code="mock.start" id="startMockBtn" class="btn btn-primary btn-xs" type="button">Start Mock</button>
          <button data-code="mock.stop" id="stopMockBtn" class="btn btn-ghost btn-xs hidden" type="button">Stop</button>
        </div>
      </div>
      <div id="mockRoutesList" class="git-changes-list"></div>
    </div>
  </div>

  <div id="collectionAuthModal" class="modal hidden">
    <div class="modal-card">
      <div class="modal-header">
        <h3 id="collectionAuthTitle">Collection Auth</h3>
        <button data-code="col-auth.close" class="icon-btn close-modal" data-modal="collectionAuthModal">✕</button>
      </div>
      <div class="auth-row">
        <label>Type</label>
        <select data-code="col-auth.type" id="colAuthTypeSelect" class="select">
          <option value="none">No Auth</option>
          <option value="bearer">Bearer Token</option>
          <option value="basic">Basic Auth</option>
          <option value="apikey">API Key</option>
          <option value="oauth2">OAuth 2.0</option>
          <option value="digest">Digest Auth</option>
          <option value="awssigv4">AWS SigV4</option>
        </select>
      </div>
      <div id="colAuthFields" class="auth-fields"></div>
      <div class="modal-actions">
        <button data-code="col-auth.cancel" class="btn btn-ghost close-modal" data-modal="collectionAuthModal">Cancel</button>
        <button data-code="col-auth.save" id="saveColAuthBtn" class="btn btn-primary" type="button">Save Collection Auth</button>
      </div>
    </div>
  </div>

  <div id="saveTargetModal" class="modal hidden">
    <div class="modal-card">
      <div class="modal-header">
        <h3>Save Request to Collection</h3>
        <button data-code="save-as.close" class="icon-btn close-modal" data-modal="saveTargetModal">✕</button>
      </div>
      <div class="field-group">
        <label>Request Name</label>
        <input data-code="save-as.name" id="saveReqNameInput" class="input" type="text" placeholder="e.g. Get Users" />
      </div>
      <div class="field-group">
        <label>Target Collection</label>
        <select data-code="save-as.collection" id="saveTargetSelect" class="select" style="max-width:none;width:100%"></select>
      </div>
      <div id="saveNewColGroup" class="field-group hidden">
        <label>New Collection File Name</label>
        <input data-code="save-as.new-file" id="saveNewColInput" class="input" type="text" placeholder="e.g. users or auth/tokens" />
      </div>
      <div class="modal-actions">
        <button data-code="save-as.cancel" class="btn btn-ghost close-modal" data-modal="saveTargetModal">Cancel</button>
        <button data-code="save-as.confirm" id="confirmSaveTargetBtn" class="btn btn-primary" type="button">Save Request</button>
      </div>
    </div>
  </div>
`
);
