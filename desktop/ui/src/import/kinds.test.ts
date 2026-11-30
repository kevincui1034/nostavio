import { describe, expect, it } from "vitest";
import { baseName, extOf, kindOf, sourceFor } from "./kinds";

describe("file kind by name", () => {
  it("knows the doors by extension, any case", () => {
    expect(kindOf("junomarsh_resume.pdf").kind).toBe("resume");
    expect(kindOf("CV.DOCX").kind).toBe("resume");
    expect(kindOf("resume.txt").kind).toBe("resume");
    expect(kindOf("Basic_LinkedInDataExport_11-20-2026.zip").kind).toBe("linkedin");
    expect(kindOf("applications_2026.csv").kind).toBe("applications");
    expect(kindOf("tracker.xlsx").kind).toBe("applications");
  });

  it("refuses what it cannot read, with the reason, and never asks", () => {
    const doc = kindOf("old.doc");
    expect(doc).toEqual({ kind: "unreadable", why: "old Word file: save it as .docx" });
    expect(kindOf("tracker.xls").kind).toBe("unreadable");
    expect(kindOf("me.PNG")).toEqual({ kind: "unreadable", why: "a picture has no text to read" });
    expect(kindOf("notes.key")).toEqual({ kind: "unreadable", why: ".key is not a kind we read" });
  });

  it("takes a path without an extension, or a folder, as a folder of notes", () => {
    expect(kindOf("C:\\Users\\demo\\resume-notes").kind).toBe("notesFolder");
    expect(kindOf("anything.pdf", true).kind).toBe("notesFolder");
  });

  it("reads names off either slash", () => {
    expect(baseName("C:\\a\\b\\cv.pdf")).toBe("cv.pdf");
    expect(baseName("/home/x/cv.pdf")).toBe("cv.pdf");
    expect(extOf(".hidden")).toBe("");
    expect(extOf("a.tar.GZ")).toBe("gz");
  });

  it("names a file by its file name only; a notes folder keeps its path", () => {
    expect(sourceFor({ kind: "resume" }, "C:\\Users\\demo\\cv.pdf")).toEqual({ kind: "resume", file: "cv.pdf" });
    expect(sourceFor({ kind: "notesFolder" }, "C:\\Users\\demo\\notes")).toEqual({ kind: "notesFolder", path: "C:\\Users\\demo\\notes", layout: null });
  });
});
