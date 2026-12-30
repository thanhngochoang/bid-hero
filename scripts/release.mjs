// Raises the version for a release: `node scripts/release.mjs [auto|patch|minor|major] [--notes <file>]`.
// Changes Cargo.toml, Cargo.lock, and CHANGELOG.md, and prints the new version. Commits nothing.
// `current` only prints the version.

import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { pathToFileURL } from "node:url";

/** What the commits since the last release ask for: `type!:` major, `feat:` minor, the rest patch. */
export function levelOf(messages) {
  if (messages.some((m) => /^\w+(\([^)]*\))?!:/.test(m) || /^BREAKING CHANGE:/m.test(m))) return "major";
  return messages.some((m) => /^feat(\([^)]*\))?:/.test(m)) ? "minor" : "patch";
}

export function raise(version, level) {
  const [major, minor, patch] = version.split(".").map(Number);
  switch (level) {
    case "major": return `${major + 1}.0.0`;
    case "minor": return `${major}.${minor + 1}.0`;
    case "patch": return `${major}.${minor}.${patch + 1}`;
    default: throw new Error(`Unknown level '${level}'. Use auto, patch, minor, or major`);
  }
}

const VERSION = /(\[workspace\.package\]\nversion = ")(\d+\.\d+\.\d+)"/;

export function versionIn(cargoToml) {
  const found = VERSION.exec(cargoToml);
  if (!found) throw new Error("Cargo.toml has no version under [workspace.package]");
  return found[2];
}

export const setVersion = (cargoToml, version) => cargoToml.replace(VERSION, `$1${version}"`);

/** Packages without a source are the ones in this repository. */
export function setLockVersion(lock, version) {
  return lock
    .split("\n[[package]]\n")
    .map((entry) => (/^source = /m.test(entry) ? entry : entry.replace(/^(name = .*\nversion = )".*"/, `$1"${version}"`)))
    .join("\n[[package]]\n");
}

/** Moves the text under [Unreleased] to the new version. */
export function releaseNotes(changelog, version, date) {
  const heading = "## [Unreleased]\n";
  const start = changelog.indexOf(heading) + heading.length;
  const next = changelog.indexOf("\n## [", start);
  const end = next < 0 ? changelog.length : next;
  const notes = changelog.slice(start, end).trim();
  if (start < heading.length || !notes) throw new Error("CHANGELOG.md has nothing under [Unreleased]");
  const text = `${changelog.slice(0, start)}\n## [${version}] - ${date}\n\n${notes}\n${changelog.slice(end)}`;
  return { notes, text };
}

function main(args) {
  const git = (...a) => execFileSync("git", a, { encoding: "utf8", maxBuffer: 1 << 28 }).trim();
  const notesAt = args.indexOf("--notes");
  const notesFile = notesAt < 0 ? undefined : args.splice(notesAt, 2)[1];
  const [level = "auto"] = args;

  const cargoToml = readFileSync("Cargo.toml", "utf8");
  const current = versionIn(cargoToml);
  if (level === "current") return console.log(current);
  const tag = git("describe", "--tags", "--abbrev=0", "--match", "v[0-9]*");
  if (tag !== `v${current}`) throw new Error(`The last tag is ${tag}, but Cargo.toml says ${current}`);
  const messages = git("log", "--no-merges", "--format=%B%x00", `${tag}..HEAD`).split("\0").map((m) => m.trim()).filter(Boolean);
  if (!messages.length) throw new Error(`Nothing changed since ${tag}`);

  const version = raise(current, level === "auto" ? levelOf(messages) : level);
  const changelog = releaseNotes(readFileSync("CHANGELOG.md", "utf8"), version, new Date().toISOString().slice(0, 10));
  writeFileSync("Cargo.toml", setVersion(cargoToml, version));
  writeFileSync("Cargo.lock", setLockVersion(readFileSync("Cargo.lock", "utf8"), version));
  writeFileSync("CHANGELOG.md", changelog.text);
  if (notesFile) writeFileSync(notesFile, `${changelog.notes}\n`);
  console.log(version);
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) {
  try {
    main(process.argv.slice(2));
  } catch (e) {
    console.error(e.message);
    process.exit(1);
  }
}
