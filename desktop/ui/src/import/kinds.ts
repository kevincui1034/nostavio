// What a dropped or chosen file is, from its name alone (round 5, area E). The person is never
// asked: the extension names the door, and the host's answer settles the rest (a zip that is not
// a LinkedIn export, a PDF with no text layer). Pure; tested in kinds.test.ts.

import type { ImportSource } from "../host/gen";

/** The doors a file can go through, or `unreadable` with the reason (never sent to the host). */
export type FileKind =
  | { kind: "resume" }
  | { kind: "linkedin" }
  | { kind: "applications" }
  | { kind: "notesFolder" }
  | { kind: "unreadable"; why: string };

/** The last part of a path (`C:\a\b.pdf` → `b.pdf`), either slash. */
export function baseName(path: string): string {
  const parts = path.split(/[\\/]/).filter(Boolean);
  return parts[parts.length - 1] ?? path;
}

/** The extension in lower case, without the dot (`""` when there is none). */
export function extOf(name: string): string {
  const base = baseName(name);
  const dot = base.lastIndexOf(".");
  return dot > 0 ? base.slice(dot + 1).toLowerCase() : "";
}

const PICTURES = new Set(["png", "jpg", "jpeg", "gif", "heic", "webp", "bmp", "tif", "tiff"]);

/**
 * The door for a file by its name. `folder`: the drop said it is a folder (a native drop of a
 * path without an extension is taken as one: the host answers if it is not).
 */
export function kindOf(name: string, folder = false): FileKind {
  if (folder) return { kind: "notesFolder" };
  const ext = extOf(name);
  switch (ext) {
    case "pdf":
    case "docx":
    case "txt":
      return { kind: "resume" };
    case "zip":
      return { kind: "linkedin" };
    case "csv":
    case "xlsx":
      return { kind: "applications" };
    case "doc":
      return { kind: "unreadable", why: "old Word file: save it as .docx" };
    case "xls":
      return { kind: "unreadable", why: "old Excel file: save it as .xlsx or .csv" };
    case "pages":
    case "numbers":
      return { kind: "unreadable", why: "export it as PDF or CSV first" };
    case "":
      return { kind: "notesFolder" };
    default:
      if (PICTURES.has(ext)) return { kind: "unreadable", why: "a picture has no text to read" };
      return { kind: "unreadable", why: `.${ext} is not a kind we read` };
  }
}

/** The source a readable file goes in as. */
export function sourceFor(kind: Exclude<FileKind, { kind: "unreadable" }>, nameOrPath: string): ImportSource {
  const file = baseName(nameOrPath);
  switch (kind.kind) {
    case "resume":
      return { kind: "resume", file };
    case "linkedin":
      return { kind: "linkedin", file };
    case "applications":
      return { kind: "applications", file };
    case "notesFolder":
      return { kind: "notesFolder", path: nameOrPath, layout: null };
  }
}

/** The mono word for a door (`RESUME`, `LINKEDIN`). */
export const KIND_WORD: Record<ImportSource["kind"] | "unreadable", string> = {
  resume: "RESUME",
  linkedin: "LINKEDIN",
  applications: "TRACKER",
  notesFolder: "NOTES",
  projects: "PROJECTS",
  github: "GITHUB",
  unreadable: "FILE",
};

/** What `Choose files` accepts in the upload picker (another PC; the browser). */
export const ACCEPT = ".pdf,.docx,.txt,.zip,.csv,.xlsx";
