/** The workspace path of the `.http` file for a collection name typed by the user. Throws if it is not usable. */
export function collectionFile(name: string): string {
  const path = name.trim().replace(/\.http$/, "");
  if (!path) throw new Error("Enter a collection name");
  const parts = path.split(/[\\/]/);
  if (/^[A-Za-z]:/.test(path) || parts.some((p) => p.trim() === "" || p === "." || p === "..")) {
    throw new Error("Use a name such as orders or auth/tokens, inside the workspace");
  }
  return `${path}.http`;
}
