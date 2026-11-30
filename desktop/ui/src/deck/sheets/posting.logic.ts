// The POSTING sheet's pure logic: the snapshot's facts as mono rows (`NOT STATED` when the
// posting does not say) and its description cut into readable sections. No React.

import type { EmploymentType, PostingSnapshot, Seniority, WorkMode } from "../../host/gen";

export const NOT_STATED = "NOT STATED";

const MODE: Record<WorkMode, string> = { remote: "Remote", hybrid: "Hybrid", onsite: "On-site" };
const TYPE: Record<EmploymentType, string> = {
  fullTime: "Full-time",
  partTime: "Part-time",
  contract: "Contract",
  internship: "Internship",
  temporary: "Temporary",
};
const LEVEL: Record<Seniority, string> = {
  intern: "Intern",
  entry: "Entry",
  mid: "Mid",
  senior: "Senior",
  staff: "Staff",
  principal: "Principal",
  manager: "Manager",
  director: "Director",
  executive: "Executive",
};

export type FactRow = { label: string; value: string | null };

/** `3+`, `3–5`, or null. */
function years(min: number | null, max: number | null): string | null {
  if (min === null && max === null) return null;
  if (min !== null && max !== null && max !== min) return `${min}–${max}`;
  if (min !== null) return `${min}+`;
  return `Up to ${max}`;
}

/** The facts the sheet lists, in the Jobs page's order. `day` formats the posted date. */
export function factRows(s: PostingSnapshot, day: (iso: string) => string): FactRow[] {
  const f = s.facts;
  const p = s.posting;
  const mode = f.workMode ?? p.workMode;
  return [
    { label: "MODE", value: mode ? MODE[mode] : null },
    { label: "TYPE", value: f.employment ? TYPE[f.employment] : p.employmentRaw || null },
    { label: "LEVEL", value: f.seniority ? LEVEL[f.seniority] : null },
    { label: "YEARS", value: years(f.yearsMin, f.yearsMax) },
    { label: "PAY", value: (f.comp ?? p.comp)?.display || null },
    { label: "POSTED", value: p.posted ? day(p.posted) : null },
    { label: "TEAM", value: [f.department || p.department, f.team || p.team].filter(Boolean).join(" · ") || null },
    { label: "COUNTRY", value: [f.region, f.country].filter(Boolean).join(", ") || p.countryRaw || null },
    { label: "REQ", value: f.requisitionId || p.requisitionId || null },
    { label: "APPLY AT", value: f.applyHost || hostOf(p.applyUrl || p.url) },
  ];
}

function hostOf(url: string): string | null {
  try {
    return new URL(url).hostname || null;
  } catch {
    return null;
  }
}

export type TextSection = { heading: string; paragraphs: string[]; bullets: string[] };

const BULLET = /^(?:[-*•·]|\d+[.)])\s+/;

/**
 * The description as sections: a short line ending in `:` (or a short line in capitals) is a
 * heading; `- `, `* `, `• ` and `1.` lines are bullets; other lines are paragraphs.
 */
export function sectionsOf(description: string): TextSection[] {
  const out: TextSection[] = [{ heading: "", paragraphs: [], bullets: [] }];
  for (const raw of description.replace(/\r\n?/g, "\n").split("\n")) {
    const line = raw.trim();
    if (!line) continue;
    const heading =
      (line.endsWith(":") && line.length <= 60 && !BULLET.test(line)) ||
      (line.length <= 40 && /^[A-Z][A-Z &/,'-]+$/.test(line) && /[A-Z]{3}/.test(line));
    if (heading) {
      out.push({ heading: line.replace(/:$/, ""), paragraphs: [], bullets: [] });
      continue;
    }
    const cur = out[out.length - 1];
    if (BULLET.test(line)) cur.bullets.push(line.replace(BULLET, ""));
    else cur.paragraphs.push(line);
  }
  return out.filter((s) => s.paragraphs.length > 0 || s.bullets.length > 0);
}

/** The caption: `SAVED 21 NOV` once frozen, `LIVE COPY` before. */
export function captionOf(s: Pick<PostingSnapshot, "frozen" | "takenAt">, day: (iso: string) => string): string {
  return s.frozen ? `SAVED ${day(s.takenAt).toUpperCase()}` : "LIVE COPY";
}
