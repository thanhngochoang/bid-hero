export interface SavedWorkspace {
  name: string;
  path: string;
  local_only?: boolean;
  format?: "http" | "bru" | "json" | "yaml" | "auto";
}

export interface CollectionRequestItem {
  index: number;
  name: string;
  method: string;
  url: string;
  author?: string | null;
  author_email?: string | null;
  updated_at?: string | null;
}

export interface GitChangedFile {
  status: string;
  path: string;
  last_author?: string | null;
  last_author_email?: string | null;
  updated_at?: string | null;
}

export interface GitRepoInfo {
  is_git_repo: boolean;
  branch: string;
  user_name: string;
  user_email: string;
  remote_url: string;
  ahead?: number;
  behind?: number;
  changed_count?: number;
}

export interface CollectionNode {
  display_name: string;
  file_path: string;
  is_draft: boolean;
  requests: CollectionRequestItem[];
}

export interface AssertionOutcome {
  rule: string;
  passed: boolean;
  detail: string;
}

export interface ParsedRequest {
  index: number;
  name: string;
  method: string;
  url: string;
  protocol: string;
  headers: [string, string][];
  body: string | null;
  start_line: number;
  asserts?: string[];
  extracts?: [string, string][];
  inherit_auth?: boolean;
  response_handler?: string | null;
  comments?: string[];
}

export interface ParsedHttpFile {
  file_vars: Record<string, string>;
  collection_auth?: [string, string][];
  requests: ParsedRequest[];
}

export interface ExecutionResult {
  status: number;
  status_text: string;
  elapsed_ms: number;
  size_bytes: number;
  headers: [string, string][];
  body: string;
  assertions?: AssertionOutcome[];
  extracted_vars?: Record<string, string>;
  logs?: string[];
}

export interface CollectionRunReport {
  collection_name: string;
  total: number;
  passed: number;
  failed: number;
  total_elapsed_ms: number;
  steps: {
    index: number;
    name: string;
    method: string;
    url: string;
    status?: number | null;
    elapsed_ms: number;
    passed: boolean;
    error?: string | null;
    assertions: AssertionOutcome[];
    extracted_vars: Record<string, string>;
    logs?: string[];
  }[];
}

export interface MockStatusDto {
  running: boolean;
  port?: number | null;
  routes: { method: string; path: string; collection: string; name: string }[];
}

export interface AppSettings {
  theme: string;
  drafts_dir: string | null;
  allow_recording?: boolean;
  allow_live_recording?: boolean;
  allow_agent_control?: boolean;
}

/** One action of a recording script. Mirrors `Step` in crates/core/src/recording.rs. */
/** Use a control by its `data-code`. */
export type AgentStep =
  | { action: "click"; code: string }
  | { action: "menu"; code: string }
  | { action: "type"; code: string; text: string };

export type RecorderStep =
  | AgentStep
  | { action: "list" }
  | { action: "begin_snapshot"; labels: boolean }
  | { action: "end_snapshot" }
  | { action: "begin"; workspace: string | null }
  | { action: "end" }
  | { action: "open_request"; file: string; index: number }
  | { action: "set_url"; url: string }
  | { action: "set_body"; body: string }
  | { action: "select_tab"; tab: string }
  | { action: "send" }
  | { action: "run_collection"; file: string }
  | { action: "set_theme"; theme: string };

export interface FormFieldRow {
  key: string;
  kind: "text" | "file";
  value: string;
}
