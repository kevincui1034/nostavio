// The résumé sheet's unlock line (round 5, area E): when the host's fill report says confirmed
// bullets were held back because they name skills the user has not confirmed, one quiet line
// under SHORT OF MATERIAL: `CONFIRM 3 SKILLS TO UNLOCK 4 BULLETS`, a link to the Bank's Skills
// sheet, whose `TO CONFIRM` band (the proposed skills) comes first. The report carries counts
// only (`FillReport.namesUnconfirmedSkill`), so `n` is the bank's proposed skills. Pure; tested
// in resume-unlock.test.ts.

import type { FillReport } from "../../host/gen";

const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

/** The report on a version's checks (`DraftChecks.fill`), read defensively. */
export function fillOf(checks: unknown): FillReport | null {
  const fill = (checks as { fill?: FillReport | null } | null | undefined)?.fill;
  return fill ?? null;
}

/** The line, or `null` when no bullet waits on a skill. */
export function unlockLine(fill: Pick<FillReport, "namesUnconfirmedSkill"> | null | undefined, proposedSkills: number): string | null {
  const bullets = fill?.namesUnconfirmedSkill ?? 0;
  if (bullets <= 0) return null;
  const skills = proposedSkills > 0 ? plural(proposedSkills, "SKILL", "SKILLS") : "THEIR SKILLS";
  return `CONFIRM ${skills} TO UNLOCK ${plural(bullets, "BULLET", "BULLETS")}`;
}
