/** Where the user was working, so the app can start there again. */
export interface Place {
  workspace: string;
  /** The open request's file, relative to the workspace. Null: no request was open. */
  file: string | null;
  index: number;
}

/** The saved place, or the first workspace if it is unusable or its workspace was closed. */
export function startingPlace(raw: string | null, workspaces: string[]): Place | null {
  if (workspaces.length === 0) return null;
  let saved: Partial<Place> | null = null;
  try {
    saved = JSON.parse(raw ?? "null");
  } catch {
    // Damaged: start as if nothing was saved.
  }
  const workspace = workspaces.find((path) => path === saved?.workspace);
  if (!saved || !workspace) return { workspace: workspaces[0], file: null, index: 0 };
  const { file, index } = saved;
  return typeof file === "string" && Number.isInteger(index) && index! >= 0
    ? { workspace, file, index: index! }
    : { workspace, file: null, index: 0 };
}
