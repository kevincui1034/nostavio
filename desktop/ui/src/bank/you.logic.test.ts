import { describe, expect, it } from "vitest";
import demo from "../host/fixtures/demo.json";
import type { DemoFixture, Identity } from "../host/gen";
import { ELSEWHERE, EMPTY_SCHOOL, YOU_GROUPS, schoolsOf, withSchool, youUnset } from "./you.logic";

const fixture = demo as unknown as DemoFixture;
const view = fixture.bank.view;

describe("YOU: one home per fact", () => {
  const homes = YOU_GROUPS.flatMap((g) => g.facts.map((f) => [f, g.id] as const));

  it("names each fact once", () => {
    const keys = homes.map(([f]) => f);
    expect(new Set(keys).size).toBe(keys.length);
  });

  it("gives every profile and identity fact a home, here or elsewhere", () => {
    const all = [...Object.keys(view.identity).map((k) => `identity.${k}`), ...Object.keys(view.profile).map((k) => `profile.${k}`)];
    const placed = new Set<string>([...homes.map(([f]) => f), ...Object.keys(ELSEWHERE)]);
    expect(all.filter((k) => !placed.has(k))).toEqual([]);
    // Nothing here or elsewhere that does not exist.
    expect([...placed].filter((k) => !all.includes(k))).toEqual([]);
  });

  it("keeps the groups in the sheet's order", () => {
    expect(YOU_GROUPS.map((g) => g.id)).toEqual([
      "contact",
      "education",
      "standing",
      "where",
      "heard",
      "address",
      "languages",
      "pay",
      "start",
      "permits",
      "citizenship",
      "ratings",
      "employers",
    ]);
  });
});

describe("YOU: schools", () => {
  const bare: Identity = { ...view.identity, education: [] };

  it("shows one empty school to fill in when none is held", () => {
    expect(schoolsOf(bare)).toEqual([EMPTY_SCHOOL]);
  });

  it("drops a school emptied by an edit, keeps one given a field", () => {
    expect(withSchool(bare, 0, { school: "Harbor State" })).toEqual([{ ...EMPTY_SCHOOL, school: "Harbor State" }]);
    const one: Identity = { ...bare, education: [{ ...EMPTY_SCHOOL, school: "Harbor State" }] };
    expect(withSchool(one, 0, { school: "" })).toEqual([]);
    expect(withSchool(one, 0, { school: "", country: "US" })).toHaveLength(1);
  });
});

describe("YOU: not set", () => {
  it("counts the profile's and the forms' empty facts together, phone type once", () => {
    const empty = {
      identity: { ...view.identity, name: "", email: "", phone: "", location: "", website: "", linkedin: "", github: "", selfIntro: "", education: [], phoneDevice: null, languages: [], address: { ...view.identity.address, line1: "", city: "", postalCode: "", country: "" } },
      profile: {
        ...view.profile,
        workAuthorization: "",
        sponsorshipNow: "",
        sponsorshipFuture: "",
        clearance: "",
        over18: "",
        dateOfBirth: "",
        relocate: "",
        workMode: "",
        references: "",
        gender: "",
        race: "",
        veteran: "",
        disability: "",
        locationOrder: [],
        hearAboutOrder: [],
        salaryRule: null,
        startRule: null,
        workPermit: [],
        citizenship: [],
        ratingRule: null,
        workedBefore: { default: null, employers: [] },
      },
    };
    // 8 contact + 3 school + 13 one-line answers + 11 rule-backed groups.
    expect(youUnset(empty)).toBe(8 + 3 + 13 + 11);
    const named = { ...empty, identity: { ...empty.identity, name: "Juno Marsh", phoneDevice: "mobile" as const } };
    expect(youUnset(named)).toBe(8 + 3 + 13 + 11 - 2);
  });
});
