/** What an agent may do in the app, checked for the control it uses and for the backend command behind it. */

export interface AgentContext {
  /** A recording script is playing. It must leave no trace. */
  recording: boolean;
  /** Every unsaved change on screen was made by the agent. */
  ownEdits: boolean;
}

const USER_ONLY: [RegExp, string][] = [
  [/^(tree\.delete-draft:|menu\.delete-|env\.delete$)/, "deletes something"],
  [/^(ws\.close:|ask\.close$)/, "closes a workspace"],
  [/^git\.(push|pull|abort|resolve:)/, "changes the Git repository"],
  [/^settings\.(save$|allow-)/, "changes settings and permissions"],
  [/-auth\.authorize$/, "signs in through the browser"],
  [
    /^(ws\.add|empty\.add-workspace|import\.bid|menu\.(import|export)|import-text\.browse|settings\.browse-drafts|body-form\.\d+\.browse)$/,
    "opens a system file dialog",
  ],
];

/** Backend commands an agent never triggers, whatever control led to them. */
const USER_ONLY_CALLS = new Set([
  "delete_http_file",
  "remove_workspace",
  "set_workspace_local_only",
  "set_workspace_format",
  "save_settings",
  "git_pull",
  "git_commit_push",
  "git_abort_merge",
  "resolve_git_conflict",
  "oauth2_pkce_authorize",
  "pick_folder",
  "pick_file",
  "pick_save_file",
]);

/** The only backend commands allowed during a recording: they read, or go to the mock server. */
const RECORDING_CALLS = new Set([
  "convert_curl",
  "execute_http_request",
  "generate_docs",
  "get_environments",
  "get_git_changes",
  "get_git_info",
  "get_mock_status",
  "get_settings",
  "get_workspace_tree",
  "parse_http_content",
  "read_env_file",
  "read_http_file",
  "run_collection",
  "serialize_http_content",
]);

/** Changes that the end of a recording does not undo, or that could show values it does not mask. */
const NOT_WHILE_RECORDING = /^(ws\.(open:|reload$)|settings\.theme$|layout\.|load\.)/;

/** Why an agent may not use this control, or null if it may. */
export function refuseCode(code: string, { recording, ownEdits }: AgentContext): string | null {
  if (code === "ask.discard" && !ownEdits) return "it throws away the user's unsaved changes, so only the user can click it";
  const rule = USER_ONLY.find(([pattern]) => pattern.test(code));
  if (rule) return `it ${rule[1]}, so only the user can click it`;
  if (recording && NOT_WHILE_RECORDING.test(code)) return "it is not available while recording";
  return null;
}

/** Why a backend command may not run right now, or null if it may. */
export function refuseCall(command: string, { recording }: AgentContext): string | null {
  if (USER_ONLY_CALLS.has(command)) return `${command} is left to the user`;
  if (recording && !RECORDING_CALLS.has(command)) return `${command} is blocked while recording`;
  return null;
}
