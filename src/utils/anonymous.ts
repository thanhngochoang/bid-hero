import type { SavedWorkspace } from "../types";

/** Adds the place for requests that belong to no workspace: a folder of the app's own. */
export function withAnonymous(workspaces: SavedWorkspace[], path: string | null): SavedWorkspace[] {
  if (!path || workspaces.some((w) => w.path === path)) return workspaces;
  return [...workspaces, { name: "Anonymous", path, local_only: true, format: "http" }];
}
