import { describe, expect, it } from "vitest";
import { fillOf, unlockLine } from "./resume-unlock";

describe("unlock line", () => {
  it("is absent when no bullet waits on a skill", () => {
    expect(unlockLine(null, 3)).toBeNull();
    expect(unlockLine({ namesUnconfirmedSkill: 0 }, 3)).toBeNull();
  });

  it("names the proposed skills and the held bullets", () => {
    expect(unlockLine({ namesUnconfirmedSkill: 4 }, 3)).toBe("CONFIRM 3 SKILLS TO UNLOCK 4 BULLETS");
    expect(unlockLine({ namesUnconfirmedSkill: 1 }, 1)).toBe("CONFIRM 1 SKILL TO UNLOCK 1 BULLET");
  });

  it("says their skills when none is proposed in the bank", () => {
    expect(unlockLine({ namesUnconfirmedSkill: 2 }, 0)).toBe("CONFIRM THEIR SKILLS TO UNLOCK 2 BULLETS");
  });

  it("reads the report off a version's checks", () => {
    expect(fillOf({})).toBeNull();
    expect(fillOf(null)).toBeNull();
    expect(fillOf({ fill: { namesUnconfirmedSkill: 2 } })?.namesUnconfirmedSkill).toBe(2);
  });
});
