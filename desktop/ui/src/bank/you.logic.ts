// Bank › YOU (round 5, `plans/nostavio-import-simplify.md` §6): Profile and Forms on one sheet,
// one home per fact. The groups in order, the facts each one edits, and the sheet's `n NOT SET`.
// Pure; tested in you.logic.test.ts.

import type { ApplicationProfile, Education, Identity, WorkspaceView } from "../host/gen";
import { unsetCount } from "./forms.logic";

export type YouGroupId =
  | "contact"
  | "education"
  | "standing"
  | "where"
  | "heard"
  | "address"
  | "languages"
  | "pay"
  | "start"
  | "permits"
  | "citizenship"
  | "ratings"
  | "employers";

/** A fact by where it lives: `identity.<field>` or `profile.<field>`. */
export type FactKey = `identity.${keyof Identity}` | `profile.${keyof ApplicationProfile}`;

/**
 * The sheet's groups, top to bottom, with every fact each one edits. A fact has exactly one
 * home (`you.logic.test.ts` checks it). `where` and `heard` sit with the standing answers: they
 * are the order a form's drop-down is answered in.
 */
export const YOU_GROUPS: readonly { id: YouGroupId; title: string; facts: readonly FactKey[] }[] = [
  {
    id: "contact",
    title: "Contact",
    facts: ["identity.name", "identity.email", "identity.phone", "identity.phoneDevice", "identity.location", "identity.website", "identity.linkedin", "identity.github", "identity.selfIntro"],
  },
  { id: "education", title: "Education", facts: ["identity.education"] },
  {
    id: "standing",
    title: "Standing answers",
    facts: [
      "profile.workAuthorization",
      "profile.sponsorshipNow",
      "profile.sponsorshipFuture",
      "profile.clearance",
      "profile.over18",
      "profile.dateOfBirth",
      "profile.relocate",
      "profile.workMode",
      "profile.references",
      "profile.gender",
      "profile.race",
      "profile.veteran",
      "profile.disability",
      "profile.legal",
    ],
  },
  { id: "where", title: "Where", facts: ["profile.locationOrder"] },
  { id: "heard", title: "How you heard", facts: ["profile.hearAboutOrder", "profile.hearAbout"] },
  { id: "address", title: "Address", facts: ["identity.address"] },
  { id: "languages", title: "Languages", facts: ["identity.languages"] },
  { id: "pay", title: "Pay", facts: ["profile.salaryRule", "profile.salary"] },
  { id: "start", title: "Start", facts: ["profile.startRule", "profile.startDate"] },
  { id: "permits", title: "Permits", facts: ["profile.workPermit", "profile.residencePermit"] },
  { id: "citizenship", title: "Citizenship", facts: ["profile.citizenship"] },
  { id: "ratings", title: "Ratings", facts: ["profile.ratingRule", "profile.selfRatings"] },
  { id: "employers", title: "Past employers", facts: ["profile.workedBefore"] },
];

/** Facts not on YOU, and where they live instead. */
export const ELSEWHERE: Readonly<Partial<Record<FactKey, string>>> = {
  "identity.experiences": "WORK (each job's line)",
  "identity.prefix": "not asked for",
  "identity.coursework": "not asked for",
  "identity.centerpiece": "not asked for",
};

export const GROUP_TITLE = Object.fromEntries(YOU_GROUPS.map((g) => [g.id, g.title])) as Record<YouGroupId, string>;

/** Contact's text facts, in order (phone type is a set of pills between PHONE and PLACE). */
export const CONTACT_FIELDS: readonly { field: "name" | "email" | "phone" | "location" | "website" | "linkedin" | "github" | "selfIntro"; label: string; multiline?: boolean }[] = [
  { field: "name", label: "NAME" },
  { field: "email", label: "EMAIL" },
  { field: "phone", label: "PHONE" },
  { field: "location", label: "PLACE" },
  { field: "website", label: "WEBSITE" },
  { field: "linkedin", label: "LINKEDIN" },
  { field: "github", label: "GITHUB" },
  { field: "selfIntro", label: "INTRODUCTION", multiline: true },
];

type OneLine = Exclude<
  { [K in keyof ApplicationProfile]: ApplicationProfile[K] extends string ? K : never }[keyof ApplicationProfile],
  "startDate" | "salary" | "hearAbout" | "selfRatings"
>;

/** The one-line form answers under STANDING ANSWERS (the four old one-liners live with their rule). */
export const ONE_LINE: readonly { field: OneLine; label: string }[] = [
  { field: "workAuthorization", label: "WORK AUTHORISATION" },
  { field: "sponsorshipNow", label: "SPONSORSHIP NOW" },
  { field: "sponsorshipFuture", label: "SPONSORSHIP LATER" },
  { field: "clearance", label: "CLEARANCE" },
  { field: "over18", label: "OVER 18" },
  { field: "dateOfBirth", label: "DATE OF BIRTH" },
  { field: "relocate", label: "RELOCATE" },
  { field: "workMode", label: "WORK MODE" },
  { field: "references", label: "REFERENCES" },
  { field: "gender", label: "GENDER" },
  { field: "race", label: "ETHNICITY" },
  { field: "veteran", label: "VETERAN" },
  { field: "disability", label: "DISABILITY" },
];

export const SCHOOL_FIELDS: readonly { field: "school" | "degree" | "dates"; label: string }[] = [
  { field: "school", label: "SCHOOL" },
  { field: "degree", label: "DEGREE" },
  { field: "dates", label: "YEARS" },
];

export const EMPTY_SCHOOL: Education = { school: "", degree: "", dates: "", location: "", fieldOfStudy: [], country: "" };

/** The schools shown: those held, else one empty school to fill in. */
export function schoolsOf(identity: Identity): Education[] {
  return identity.education.length > 0 ? identity.education : [EMPTY_SCHOOL];
}

/** The education list after one school's edit (a school left with nothing in it goes). */
export function withSchool(identity: Identity, i: number, patch: Partial<Education>): Education[] {
  return schoolsOf(identity)
    .map((e, j) => (j === i ? { ...e, ...patch } : e))
    .filter((e) => e.school || e.degree || e.dates || e.country || e.fieldOfStudy.length > 0);
}

/**
 * `n NOT SET` for the whole sheet: each empty contact fact, each empty school fact, each empty
 * one-line answer, and each empty rule-backed group (phone type counted once, with contact).
 */
export function youUnset(view: Pick<WorkspaceView, "identity" | "profile">): number {
  const { identity, profile } = view;
  const a = identity.address;
  const hasAddress = Boolean(a.line1 || a.city || a.postalCode || a.country);
  return (
    CONTACT_FIELDS.filter(({ field }) => !identity[field].trim()).length +
    schoolsOf(identity).reduce((n, s) => n + SCHOOL_FIELDS.filter(({ field }) => !s[field].trim()).length, 0) +
    ONE_LINE.filter(({ field }) => !profile[field].trim()).length +
    unsetCount(profile, hasAddress, identity.phoneDevice !== null, identity.languages.length)
  );
}
