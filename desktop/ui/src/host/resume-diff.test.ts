import { describe, expect, it } from "vitest";
import demo from "./fixtures/demo.json";
import type { DemoFixture, ResumeDoc, ResumeEntry, Skill } from "./gen";
import {
  boldSegments,
  boldTerms,
  bulletChange,
  categoryOf,
  diffResume,
  foldForPage,
  mergeKeyed,
  originalDoc,
  plain,
  withOverlay,
  writtenFor,
} from "./resume-diff";

const fixture = demo as unknown as DemoFixture;
const view = fixture.bank.view;
const version = (id: string) => {
  const v = fixture.bank.versions.find((x) => x.id === id);
  if (!v) throw new Error(id);
  return v.doc;
};

const entry = (noteId: string, bullets: [string, string][], heading = noteId): ResumeEntry => ({
  noteId,
  heading,
  sub: "Engineer",
  dates: "2024",
  location: "",
  link: "",
  bullets: bullets.map(([id, text]) => ({ id, text, noteId, bankId: id })),
});

const doc = (experience: ResumeEntry[], skills: ResumeDoc["skills"] = [], projects: ResumeEntry[] = []): ResumeDoc => ({
  name: "Juno Marsh",
  contact: [],
  education: [],
  experience,
  projects,
  skills,
});

describe("bold", () => {
  it("splits bold spans and strips markers", () => {
    expect(boldSegments("Moved to **Kubernetes** with **Terraform**.")).toEqual([
      { text: "Moved to ", bold: false },
      { text: "Kubernetes", bold: true },
      { text: " with ", bold: false },
      { text: "Terraform", bold: true },
      { text: ".", bold: false },
    ]);
    expect(boldTerms("a **b** c **d**")).toEqual(["b", "d"]);
    expect(plain("a **b** c")).toBe("a b c");
    expect(boldSegments("no bold")).toEqual([{ text: "no bold", bold: false }]);
  });
});

describe("originalDoc", () => {
  const o = originalDoc(view);

  it("holds every job and project with every confirmed bullet", () => {
    expect(o.experience.map((e) => e.noteId)).toEqual(["brightwater", "quillmark"]);
    expect(o.projects.map((e) => e.noteId)).toEqual(["tidewatch", "ledgerline", "harbor-map"]);
    const ids = [...o.experience, ...o.projects].flatMap((e) => e.bullets.map((b) => b.id));
    // bw-oncall is unconfirmed (`verified: false`): never on the page.
    expect(ids).not.toContain("bw-oncall");
    expect(ids).toHaveLength(15);
  });

  it("lists confirmed skills only, in the template's groups", () => {
    expect(o.skills.map((l) => l.category)).toEqual(["Languages", "Frameworks/Libraries", "Database", "Tools/Platforms"]);
    const all = o.skills.flatMap((l) => l.items);
    expect(all).toContain("Rust");
    expect(all).not.toContain("WebAssembly");
    expect(all).not.toContain("Helm");
  });

  it("takes name and contact from the identity", () => {
    expect(o.name).toBe("Juno Marsh");
    expect(o.contact[0]).toBe("555-0187");
  });
});

describe("withOverlay", () => {
  const skills = view.skills as Skill[];

  it("appends posting keywords to their group, or Tools/Platforms", () => {
    const base = version("v-platform");
    const out = withOverlay(base, ["Datadog", "Envoy", "Kubernetes"], skills);
    const tools = out.skills.find((l) => l.category === "Tools/Platforms")?.items ?? [];
    expect(tools.slice(-2)).toEqual(["Datadog", "Envoy"]);
    // Already listed: not repeated.
    expect(tools.filter((i) => i === "Kubernetes")).toHaveLength(1);
    // Bullets are untouched.
    expect(out.experience).toBe(base.experience);
  });

  it("uses the bank's category and inserts a missing group in order", () => {
    expect(categoryOf("postgres", [{ ...skills[0], name: "PostgreSQL", aliases: ["Postgres"], category: "Database" }])).toBe("Database");
    const base: ResumeDoc = { ...version("v-platform"), skills: [{ category: "Tools/Platforms", items: ["AWS"] }] };
    const out = withOverlay(base, ["Rust"], skills);
    expect(out.skills.map((l) => l.category)).toEqual(["Languages", "Tools/Platforms"]);
  });

  it("returns the same doc when nothing is added", () => {
    const base = version("v-platform");
    expect(withOverlay(base, [], skills)).toBe(base);
  });
});

describe("mergeKeyed", () => {
  it("keeps the tailored order and places original-only items before their next shared item", () => {
    const merged = mergeKeyed(["a", "b", "c", "d"], ["c", "a", "x"], (s) => s);
    expect(merged.map((m) => [m.key, m.o ?? null, m.t ?? null])).toEqual([
      ["b", "b", null],
      ["c", "c", "c"],
      ["a", "a", "a"],
      ["x", null, "x"],
      ["d", "d", null],
    ]);
  });
});

describe("bullet reasons", () => {
  it("names where the bold moved", () => {
    expect(bulletChange("on a **Kubernetes** platform with **Terraform**", "on a **Kubernetes** platform with **Terraform**", [])).toBeNull();
    expect(bulletChange("on a Kubernetes platform with **Terraform**", "on a **Kubernetes** platform with Terraform", [])).toBe(
      "Bold moved to Kubernetes",
    );
    expect(bulletChange("**a** b", "a b", [])).toBe("Bold moved");
  });

  it("prefers a posting keyword", () => {
    expect(bulletChange("x y z", "**x** **y** z", ["y"])).toBe("Bold moved to y");
    expect(writtenFor("Served **gRPC** from **Go**", ["Go"])).toBe("Written for Go");
    expect(writtenFor("Served gRPC from Go", ["grpc"])).toBe("Written for grpc");
    expect(writtenFor("No terms", [])).toBe("Written for the posting");
  });

  it("treats changed words on a kept bullet as written for a keyword", () => {
    expect(bulletChange("Built **Go** services", "Built **Go** and **gRPC** services", ["gRPC"])).toBe("Written for gRPC");
  });
});

describe("diffResume", () => {
  it("is empty when the version is the bank", () => {
    const o = originalDoc(view);
    expect(diffResume(o, o).differences).toEqual([]);
  });

  it("marks left-out bullets, new bullets, moved bold and reordered skills, keyed on ids", () => {
    const original = doc(
      [
        entry("bw", [
          ["bw-1", "Moved to a Kubernetes platform with **Terraform**."],
          ["bw-2", "Cut CI from 22 to 7 minutes."],
        ]),
      ],
      [{ category: "Languages", items: ["Rust", "Go", "Python"] }],
    );
    const tailored = doc(
      [
        entry("bw", [
          // Same id, bold re-aimed.
          ["bw-1", "Moved to a **Kubernetes** platform with Terraform."],
          // A gap bullet whose text happens to match an original one is still new: ids decide.
          ["gap-1", "Cut CI from 22 to 7 minutes."],
        ]),
      ],
      [{ category: "Languages", items: ["Go", "Rust"] }],
    );
    const { rows, differences } = diffResume(original, tailored, { keywords: ["Kubernetes"] });
    expect(differences.map((d) => [d.n, d.why, d.was])).toEqual([
      [1, ["Bold moved to Kubernetes"], "Moved to a Kubernetes platform with **Terraform**."],
      [2, ["Written for the posting"], null],
      [3, ["Not asked for"], "Cut CI from 22 to 7 minutes."],
      [4, ["Skills reordered"], "Rust, Go, Python"],
    ]);
    const bullets = rows.filter((r) => r.kind === "bullet");
    expect(bullets.map((r) => r.key)).toEqual(["b:exp:bw:bw-1", "b:exp:bw:gap-1", "b:exp:bw:bw-2"]);
  });

  it("matches a tailored bullet by its bank id", () => {
    const original = doc([entry("bw", [["note-1", "Text."]])]);
    const tailored = doc([{ ...entry("bw", []), bullets: [{ id: "bank-9", text: "Text.", noteId: "bw", bankId: "note-1" }] }]);
    expect(diffResume(original, tailored).differences).toEqual([]);
  });

  it("marks a whole left-out entry once", () => {
    const original = doc([], [], [entry("a", [["a1", "One."]]), entry("b", [["b1", "Two."], ["b2", "Three."]], "Harbor Map")]);
    const tailored = doc([], [], [entry("a", [["a1", "One."]])]);
    const { differences, rows } = diffResume(original, tailored);
    expect(differences).toEqual([{ n: 1, key: "proj:b", was: "Harbor Map", why: ["Not asked for"] }]);
    expect(rows.filter((r) => r.kind === "bullet" && !r.t)).toHaveLength(2);
  });

  it("marks posting keywords in the skills as from the posting, never as reordered", () => {
    const original = doc([], [{ category: "Tools/Platforms", items: ["Kubernetes", "AWS"] }]);
    const tailored = doc([], [{ category: "Tools/Platforms", items: ["Kubernetes", "AWS", "Datadog"] }]);
    const { differences, rows } = diffResume(original, tailored, { added: ["Datadog"] });
    expect(differences.map((d) => d.why)).toEqual([["From the posting"]]);
    const skills = rows.find((r) => r.kind === "skills");
    expect(skills && skills.kind === "skills" ? skills.added : []).toEqual(["Datadog"]);
  });

  it("folds each run of left-out rows into one marker row on the tailored page", () => {
    const original = doc([
      entry("bw", [
        ["bw-1", "Kept."],
        ["bw-2", "Dropped **one**."],
        ["bw-3", "Dropped two."],
        ["bw-4", "Dropped three."],
        ["bw-5", "Kept too."],
        ["bw-6", "Dropped at the end."],
      ]),
      entry("qm", [["qm-1", "Whole entry left out."]], "Quillmark"),
    ]);
    const tailored = doc([
      entry("bw", [
        ["bw-1", "Kept."],
        ["gap-1", "Written for **Go**."],
        ["bw-5", "Kept too."],
      ]),
    ]);
    const page = foldForPage(diffResume(original, tailored, { keywords: ["Go"] }));
    const drawn = page.tailored.map((r) => (r.kind === "dropped" ? `drop ${r.items.length}` : r.key));
    expect(drawn).toEqual([
      "s:exp",
      "exp:bw",
      "b:exp:bw:bw-1",
      // A new bullet keeps its place; the left-out ones sit before the next kept one.
      "b:exp:bw:gap-1",
      "drop 3",
      "b:exp:bw:bw-5",
      // The last bullet and the whole Quillmark entry that follows it are one run.
      "drop 3",
    ]);
    const runs = page.tailored.filter((r) => r.kind === "dropped");
    expect(runs[0].kind === "dropped" && runs[0].items).toEqual(["Dropped one.", "Dropped two.", "Dropped three."]);
    expect(runs[1].kind === "dropped" && runs[1].items).toEqual(["Dropped at the end.", "Quillmark", "Whole entry left out."]);
    // Numbered once per run, in the tailored page's order.
    expect(page.differences.map((d) => [d.n, d.why[0], d.items?.length ?? 0])).toEqual([
      [1, "Written for Go", 0],
      [2, "Not asked for", 3],
      [3, "Not asked for", 3],
    ]);
    // The Original side still holds every bullet, and washes the ones that differ.
    expect(page.original.filter((r) => r.kind === "bullet")).toHaveLength(7);
    expect([...page.changed].sort()).toEqual(["b:exp:bw:bw-2", "b:exp:bw:bw-3", "b:exp:bw:bw-4", "b:exp:bw:bw-6", "b:exp:qm:qm-1", "exp:qm"]);
  });

  it("folds nothing when the version is the bank", () => {
    const o = originalDoc(view);
    const page = foldForPage(diffResume(o, o));
    expect(page.differences).toEqual([]);
    expect(page.tailored.some((r) => r.kind === "dropped")).toBe(false);
    expect(page.tailored).toHaveLength(page.original.length);
  });

  it("finds the fixture's real differences between the bank and v-platform", () => {
    const { differences } = diffResume(originalDoc(view), version("v-platform"), {});
    const why = differences.map((d) => `${d.key} ${d.why.join("+")}`);
    expect(why).toEqual([
      "b:exp:brightwater:bw-ci Not asked for",
      "b:exp:quillmark:qm-react Not asked for",
      "b:proj:tidewatch:tw-users Not asked for",
      "b:proj:ledgerline:ll-grpc Not asked for",
      "proj:harbor-map Not asked for",
      "k:Languages Skills reordered",
      "k:Frameworks/Libraries Skills reordered",
    ]);
  });
});
