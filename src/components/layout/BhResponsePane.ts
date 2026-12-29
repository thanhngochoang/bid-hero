import { defineLightElement } from "./defineLightElement";

defineLightElement(
  "bh-response-pane",
  `
  <section id="responsePane" class="pane response-pane">
    <div class="pane-toolbar">
      <div class="response-meta">
        <span id="respStatus" class="status-pill">Ready</span>
        <span id="respTime" class="meta-text"></span>
        <span id="respSize" class="meta-text"></span>
      </div>
      <div class="tab-group">
        <button data-code="resp.copy" id="copyRespBtn" class="btn btn-ghost btn-xs">Copy</button>
        <button data-code="resp.body" id="tabBodyBtn" class="tab-btn active">Body</button>
        <button data-code="resp.headers" id="tabHeadersBtn" class="tab-btn">Headers</button>
        <button data-code="resp.tests" id="tabRespTestsBtn" class="tab-btn">Tests <span id="respTestsBadge" class="count-pill"></span></button>
        <button data-code="resp.request" id="tabReqPreviewBtn" class="tab-btn">Request</button>
      </div>
    </div>
    <pre id="responseBody" class="response-view">Click "Send" (or ⌘↵) to run the request.</pre>
    <div id="responseHeaders" class="headers-view hidden"></div>
    <div id="responseTests" class="headers-view hidden"></div>
    <pre id="requestPreviewPane" class="response-view hidden"></pre>
  </section>
`
);
