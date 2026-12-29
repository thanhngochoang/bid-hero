import { defineLightElement } from "./defineLightElement";

defineLightElement(
  "bh-request-pane",
  `
  <section class="pane request-pane">
    <button id="toggleResponseBtn" class="edge-toggle edge-toggle-right" type="button" title="Drag to resize or click to toggle Response"><span class="edge-grip-bar"></span></button>
    <div id="noRequest" class="no-request-hint">
      <p>No request open</p>
      <button id="emptyNewRequestBtn" class="btn btn-primary" type="button">New Request (⌘N)</button>
      <button id="emptyAddWorkspaceBtn" class="btn btn-secondary" type="button">Open a Workspace</button>
    </div>
    <div class="pane-toolbar">
      <div class="file-title-group">
        <span id="activeCollectionLabel" class="collection-crumb">Collection</span>
        <span class="crumb-sep">/</span>
        <input id="reqNameInput" class="req-name-input" type="text" placeholder="Request name..." />
        <span id="reqAuthorBadge" class="author-pill hidden"></span>
      </div>
      <div class="toolbar-actions">
        <div class="split-btn-group method-dropdown">
          <button id="saveFileBtn" class="btn btn-secondary split-main" type="button">Save (⌘S)</button>
          <button id="saveSplitTrigger" class="btn btn-secondary split-arrow" type="button" aria-haspopup="menu" aria-expanded="false" title="Move / Save options">▾</button>
          <div id="saveSplitMenu" class="method-menu hidden" style="right:0;left:auto;min-width:195px;"></div>
        </div>
        <button id="closeRequestBtn" class="icon-btn" type="button" title="Close request">✕</button>
      </div>
    </div>

    <div class="url-bar">
      <div id="methodDropdown" class="custom-select method-dropdown" data-value="GET">
        <button id="methodTrigger" type="button" class="method-trigger method-pill-GET" aria-haspopup="listbox" aria-expanded="false">
          <span id="methodTriggerLabel">GET</span>
          <span class="chevron">▾</span>
        </button>
        <div id="methodMenu" class="method-menu hidden" role="listbox">
          <button type="button" class="method-option method-pill-GET" data-method="GET">GET</button>
          <button type="button" class="method-option method-pill-QUERY" data-method="QUERY">QUERY</button>
          <button type="button" class="method-option method-pill-POST" data-method="POST">POST</button>
          <button type="button" class="method-option method-pill-PUT" data-method="PUT">PUT</button>
          <button type="button" class="method-option method-pill-PATCH" data-method="PATCH">PATCH</button>
          <button type="button" class="method-option method-pill-DELETE" data-method="DELETE">DELETE</button>
          <button type="button" class="method-option method-pill-HEAD" data-method="HEAD">HEAD</button>
          <button type="button" class="method-option method-pill-OPTIONS" data-method="OPTIONS">OPTIONS</button>
          <button type="button" class="method-option method-pill-WEBSOCKET" data-method="WEBSOCKET">WS</button>
          <button type="button" class="method-option method-pill-SSE" data-method="SSE">SSE</button>
          <button type="button" class="method-option method-pill-GRPC" data-method="GRPC">gRPC</button>
          <button type="button" class="method-option method-pill-MQTT" data-method="MQTT">MQTT</button>
        </div>
      </div>
      <div class="url-input-wrap">
        <div id="urlHighlight" class="url-highlight" aria-hidden="true"></div>
        <input id="urlInput" class="url-input" type="text" placeholder="Enter request URL (e.g. {{baseUrl}}/users)" />
        <div id="urlPreviewTooltip" class="url-preview-tooltip hidden"></div>
      </div>
      <button id="sendBtn" class="btn btn-send">Send</button>
    </div>

    <div class="builder-tabs">
      <button class="btab active" data-btab="params">Params <span id="paramsCount" class="count-pill"></span></button>
      <button class="btab" data-btab="auth">Auth</button>
      <button class="btab" data-btab="headers">Headers <span id="headersCount" class="count-pill"></span></button>
      <button class="btab" data-btab="body">Body</button>
      <button class="btab" data-btab="tests">Tests <span id="testsCount" class="count-pill"></span></button>
      <button class="btab" data-btab="vars">Variables <span id="varsCount" class="count-pill"></span></button>
    </div>

    <div class="builder-panels">
      <div id="panel-params" class="bpanel">
        <div class="kv-header">
          <span>Query Parameters</span>
          <button id="addParamBtn" class="btn btn-ghost btn-xs">+ Add Param</button>
        </div>
        <div id="paramsTable" class="kv-table"></div>
      </div>

      <div id="panel-auth" class="bpanel hidden">
        <div class="auth-row">
          <label>Type</label>
          <select id="authTypeSelect" class="select">
            <option value="none">No Auth</option>
            <option value="inherit">Inherit from Collection</option>
            <option value="bearer">Bearer Token</option>
            <option value="basic">Basic Auth</option>
            <option value="apikey">API Key</option>
            <option value="oauth2">OAuth 2.0</option>
            <option value="digest">Digest Auth</option>
            <option value="awssigv4">AWS SigV4</option>
          </select>
        </div>
        <div id="authFields" class="auth-fields"></div>
      </div>

      <div id="panel-headers" class="bpanel hidden">
        <div class="kv-header">
          <span>Headers</span>
          <button id="addHeaderBtn" class="btn btn-ghost btn-xs">+ Add Header</button>
        </div>
        <div id="headersTable" class="kv-table"></div>
      </div>

      <div id="panel-body" class="bpanel hidden">
        <div class="kv-header">
          <select id="bodyTypeSelect" class="select">
            <option value="none">none</option>
            <option value="json">JSON</option>
            <option value="form-data">form-data (multipart)</option>
            <option value="urlencoded">x-www-form-urlencoded</option>
            <option value="graphql">GraphQL</option>
            <option value="raw">raw</option>
          </select>
          <div class="tab-group">
            <button id="addFormFieldBtn" class="btn btn-ghost btn-xs hidden" type="button">+ Add Field</button>
            <button id="formatBodyBtn" class="btn btn-ghost btn-xs" type="button">Prettify</button>
          </div>
        </div>
        <div id="formBodyTable" class="kv-table hidden"></div>
        <textarea id="bodyEditor" class="code-editor body-editor" spellcheck="false" placeholder='{"key": "value"}'></textarea>
      </div>

      <div id="panel-tests" class="bpanel hidden">
        <div class="kv-header">
          <span>Assertions (e.g. status == 200, json.id exists, body contains "ok")</span>
          <button id="addAssertBtn" class="btn btn-ghost btn-xs" type="button">+ Add Assertion</button>
        </div>
        <div id="assertsTable" class="kv-table"></div>
        <div class="kv-header" style="margin-top:8px">
          <span>Extract Variables (for Collection Runner chaining)</span>
          <button id="addExtractBtn" class="btn btn-ghost btn-xs" type="button">+ Add Extract</button>
        </div>
        <div id="extractsTable" class="kv-table"></div>
        <div class="kv-header" style="margin-top:8px">
          <span>Response Handler (JetBrains <code>&gt; {% %}</code> script: client.test, client.assert, client.global.set)</span>
        </div>
        <textarea id="responseHandlerEditor" class="code-editor body-editor" spellcheck="false" placeholder='client.test("ok", function () { client.assert(response.status === 200, "status " + response.status); });&#10;client.global.set("token", response.body.token);'></textarea>
      </div>

      <div id="panel-vars" class="bpanel hidden">
        <div class="kv-header">
          <span>Collection Variables</span>
          <button id="addVarBtn" class="btn btn-ghost btn-xs">+ Add Variable</button>
        </div>
        <div id="varsTable" class="kv-table"></div>
      </div>
    </div>
  </section>
`
);
