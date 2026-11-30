import { describe, expect, it } from "vitest";
import demo from "../host/fixtures/demo.json";
import type { DemoFixture, LibraryAnswer } from "../host/gen";
import {
  barcode,
  boldRuns,
  counts,
  factChips,
  foundProjects,
  countsLine,
  guessCategory,
  isHttpsLink,
  kindLabel,
  matchesAnswer,
  repoLine,
  noteMark,
  repoKindOf,
  scopeLabel,
  sourceLong,
  sourceMark,
} from "./model";

const fixture = demo as unknown as DemoFixture;

describe("counts", () => {
  it("counts confirmed skills and confirmed bullets only, answers and versions", () => {
    const c = counts(fixture.bank);
    // Round 4: the demo's 19 bullets include 3 proposed ones, which are not counted as usable.
    expect(c).toEqual({ skills: 26, bullets: 16, answers: 6, versions: 3, proposals: 4, unconfirmed: 3 });
    expect(countsLine(c)).toBe("26 SKILLS · 16 BULLETS · 6 ANSWERS · 3 VERSIONS");
  });

  it("an empty file and a missing one", () => {
    expect(countsLine(counts(null))).toBe("0 SKILLS · 0 BULLETS · 0 ANSWERS · 0 VERSIONS");
    expect(countsLine({ skills: 1, bullets: 1, answers: 1, versions: 1, proposals: 0, unconfirmed: 0 })).toBe(
      "1 SKILL · 1 BULLET · 1 ANSWER · 1 VERSION",
    );
  });
});

describe("guessCategory (pre-selects a chip while typing)", () => {
  it("exact terms", () => {
    expect(guessCategory("Rust")).toBe("Languages");
    expect(guessCategory("  postgres ")).toBe("Database");
    expect(guessCategory("React Native")).toBe("Frameworks/Libraries");
    expect(guessCategory("GitHub Actions")).toBe("Tools/Platforms");
    expect(guessCategory("Kafka")).toBe("Database");
  });

  it("prefixes from two characters", () => {
    expect(guessCategory("kube")).toBe("Tools/Platforms");
    expect(guessCategory("djan")).toBe("Frameworks/Libraries");
    expect(guessCategory("mongo")).toBe("Database");
  });

  it("nothing for one letter that is not a term, or an unknown word", () => {
    expect(guessCategory("k")).toBeNull();
    expect(guessCategory("c")).toBe("Languages");
    expect(guessCategory("")).toBeNull();
    expect(guessCategory("Basket weaving")).toBeNull();
  });
});

describe("marks", () => {
  it("skill sources", () => {
    expect(sourceMark({ kind: "resume" })).toBe("RESUME");
    expect(sourceMark({ kind: "user" })).toBe("YOU");
    expect(sourceMark({ kind: "repo", noteId: "tidewatch" })).toBe("REPO");
    expect(sourceLong({ kind: "repo", noteId: "tidewatch" })).toBe("REPO tidewatch");
  });

  it("notes", () => {
    const marks = fixture.bank.view.notes.map(noteMark);
    expect(marks).toEqual(["RESUME", "RESUME", "REPO", "REPO", "YOU"]);
  });

  it("answer scope and kind", () => {
    expect(scopeLabel({ kind: "global" })).toBe("EVERYWHERE");
    expect(scopeLabel({ kind: "country", value: "Germany" })).toBe("GERMANY");
    expect(kindLabel("fact")).toBe("FACT");
    expect(kindLabel("narrative")).toBe("WRITTEN");
  });

  it("answer search", () => {
    const a = fixture.bank.view.library[0] as LibraryAnswer;
    expect(matchesAnswer(a, "")).toBe(true);
    expect(matchesAnswer(a, "authorized")).toBe(true);
    expect(matchesAnswer(a, "united states")).toBe(true);
    expect(matchesAnswer(a, "salary")).toBe(false);
  });
});

describe("text", () => {
  it("bold runs", () => {
    expect(boldRuns("Moved to **Kubernetes** with **Terraform**.")).toEqual([
      { text: "Moved to ", bold: false },
      { text: "Kubernetes", bold: true },
      { text: " with ", bold: false },
      { text: "Terraform", bold: true },
      { text: ".", bold: false },
    ]);
    expect(boldRuns("No marks")).toEqual([{ text: "No marks", bold: false }]);
    expect(boldRuns("Open **end")).toEqual([{ text: "Open **end", bold: false }]);
  });

  it("repository kinds", () => {
    expect(repoKindOf("https://code.example/a/b.git")).toBe("github");
    expect(repoKindOf("git@code.example:a/b.git")).toBe("github");
    expect(repoKindOf("C:\\Users\\demo\\code\\x")).toBe("local");
    expect(isHttpsLink("https://code.example/a")).toBe(true);
    expect(isHttpsLink("http://code.example/a")).toBe(false);
  });
});

describe("barcode", () => {
  it("is stable per name and differs between names", () => {
    const a = barcode("junomarsh_resume.pdf");
    expect(barcode("junomarsh_resume.pdf")).toEqual(a);
    expect(barcode("other.pdf").bars).not.toEqual(a.bars);
    expect(a.bars.length).toBe(26);
    const [lastX, lastW] = a.bars[a.bars.length - 1];
    expect(lastX + lastW).toBeCloseTo(a.length);
  });
});

describe("a connected folder's row (round 4 correction)", () => {
  const note = (patch: Partial<{ id: string; name: string; summary: string; role: string; dates: string }> = {}) => ({
    id: "harbor-map",
    name: "Harbor Map",
    summary: "Ferry times for the  bay,\n offline.",
    role: "",
    dates: "2024 – 2026",
    ...patch,
  });
  const repo = { source: "https://code.example/juno-marsh/ferry-times.git", noteId: "harbor-map" };
  const PATH = "code.example/juno-marsh/ferry-times";

  it("leads with the project's name, description and dates as the host gives them", () => {
    expect(repoLine(repo, [note()])).toEqual({ title: "Harbor Map", about: "Ferry times for the bay, offline.", dates: "2024 – 2026", path: PATH });
  });

  it("never shows the note's id (a slug) as its name", () => {
    const line = repoLine(repo, [note({ name: "Harbor Map" })]);
    expect(line.title).not.toBe("harbor-map");
    // A note with no name yet, or none at all: the path, not the id.
    expect(repoLine(repo, [note({ name: "  " })]).title).toBe(PATH);
    expect(repoLine({ ...repo, noteId: "gone" }, [note()]).title).toBe(PATH);
  });

  it("falls back to the role when there is no description, and to nothing", () => {
    expect(repoLine(repo, [note({ summary: "", role: "Maintainer" })]).about).toBe("Maintainer");
    expect(repoLine(repo, [note({ summary: "", dates: "" })])).toMatchObject({ about: "", dates: "" });
  });

  it("the fixture's projects all carry a name that is not their id", () => {
    for (const n of fixture.bank.view.notes.filter((x) => x.kind === "project")) {
      expect(n.name.trim()).not.toBe("");
      expect(n.name).not.toBe(n.id);
    }
  });
});

describe("round 5: WORK's sources strip and fact chips", () => {
  const fixture = demo as unknown as DemoFixture;
  const snap = fixture.bank;
  const base = snap.view.notes[0];

  it("lists projects found on this PC that no repository feeds", () => {
    const found = { ...base, id: "saltwater-sync", kind: "project" as const, source: { kind: "local" as const, ref: "C:/Users/demo/code/saltwater-sync", lastSynced: null } };
    const fed = { ...found, id: "fed" };
    const view = { ...snap.view, notes: [...snap.view.notes, found, fed] };
    const repos = [...snap.repos, { ...snap.repos[0], id: "repo-fed", noteId: "fed" }];
    expect(foundProjects({ view, repos }).map((n) => n.id)).toEqual(["saltwater-sync"]);
  });

  it("shows a project's stack and where it was read", () => {
    const p = { kind: "project" as const, tech: ["Tokio", "SQLite", "Docker"], skills: ["Rust"], source: { kind: "local" as const, ref: "C:/Users/demo/code/saltwater-sync/", lastSynced: null } };
    expect(factChips(p)).toEqual({ stack: ["Tokio", "SQLite", "Docker"], more: 0, where: "FOLDER · saltwater-sync" });
    expect(factChips({ ...p, source: { kind: "local", ref: String.raw`C:\Users\demo\Documents\recipe-box`, lastSynced: null } }).where).toBe("FOLDER · recipe-box");
    expect(factChips({ ...p, tech: [] }).stack).toEqual(["Rust"]);
    expect(factChips({ ...p, tech: ["a", "b", "c"] }, 2)).toMatchObject({ stack: ["a", "b"], more: 1 });
    expect(factChips({ ...p, source: { kind: "github", ref: "https://github.com/juno/buoy-feed.git", lastSynced: null } }).where).toBe("GITHUB · juno/buoy-feed");
    expect(factChips({ ...p, kind: "job" })).toEqual({ stack: [], more: 0, where: null });
  });
});
