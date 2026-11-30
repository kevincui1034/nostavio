// Round 4, window A's mock flags (boarding and the deck rail). Wired into mock.ts with one
// spread in its handler table; `handlers(ctx)` answers no method of its own, it only shapes the
// mock's state once, when the mock starts.
//
// - `skills=many`: fourteen more proposed skills (fictional), so 04 CHECK's block scrolls.

import type { Skill, SkillCategory } from "./gen";
import type { MockCtx, MockHandlers } from "./mock-types";

export const R4A_FLAGS: Record<string, string> = {
  skills: "many: eighteen proposed skills in all, so the first run's CHECK block scrolls (round 4)",
};

const MORE: [string, SkillCategory][] = [
  ["Elixir", "Languages"],
  ["Zig", "Languages"],
  ["Svelte", "Frameworks/Libraries"],
  ["Actix", "Frameworks/Libraries"],
  ["ClickHouse", "Database"],
  ["DuckDB", "Database"],
  ["NATS", "Tools/Platforms"],
  ["Nomad", "Tools/Platforms"],
  ["Pulumi", "Tools/Platforms"],
  ["Argo CD", "Tools/Platforms"],
  ["Envoy", "Tools/Platforms"],
  ["Vault", "Tools/Platforms"],
  ["Bazel", "Tools/Platforms"],
  ["Temporal", "Tools/Platforms"],
];

export function handlers(ctx: MockCtx): Partial<MockHandlers<never>> {
  if (ctx.flag("skills") === "many" && ctx.db.bank.view.skills.length > 0) {
    const extra: Skill[] = MORE.map(([name, category]) => ({
      id: name.toLowerCase().replace(/[^a-z0-9]+/g, "-"),
      name,
      aliases: [],
      category,
      sources: [{ kind: "repo", noteId: "tidewatch" }],
      confirmed: false,
    }));
    ctx.db.bank.view.skills = [...ctx.db.bank.view.skills, ...extra];
  }
  return {};
}
