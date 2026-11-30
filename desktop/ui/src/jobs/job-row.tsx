// One row of the Jobs list (spec §6.2): the company's icon tile (32px), the role over
// `company · place`, a mono line of up to three tags (`REMOTE  $180K  SENIOR`), the age, the
// four fit bars and the state glyph: new (cobalt dot), saved (filled bookmark), added (a small
// dart), applied (ink check), ruled out (dashed ring, the reason on hover), closed (`CLOSED`).
// Round 5: a job applied to before (an imported tracker row, or an application here) carries a
// quiet mono `APPLIED BEFORE` at the end of the tag line.
// Content only: the list (window-list.tsx) owns the option element, hover and selection.

import { memo } from "react";
import type { JobCard } from "../host/gen";
import { ago } from "../host/time";
import { CompanyIcon } from "../theme/company-icon";
import { Dart } from "../theme/parts";
import { appliedMark } from "./actions-bar.logic";
import { LEVEL_WORD, MODE_WORD } from "./query";
import styles from "./job-row.module.css";

/** The top of the posted pay (`$165K – $195K` → `$195K`), as a tag. */
export function payTag(comp: string | null): string | null {
  if (!comp) return null;
  const all = comp.match(/[$€£]\s?\d[\d.,]*\s?[KkMm]?/g);
  return all && all.length ? all[all.length - 1].replace(/\s/g, "").toUpperCase() : null;
}

/** Up to three mono tags: mode, pay, level (only what the posting states). */
export function tagsOf(c: JobCard): string[] {
  const out: string[] = [];
  if (c.facts.workMode) out.push(MODE_WORD[c.facts.workMode]);
  const pay = payTag(c.facts.comp);
  if (pay) out.push(pay);
  if (c.facts.seniority) out.push(LEVEL_WORD[c.facts.seniority]);
  return out.slice(0, 3);
}

export type RowGlyph = "closed" | "applied" | "added" | "ruled" | "hidden" | "saved" | "new" | null;

/** The one state a row shows (most telling first). */
export function glyphOf(c: JobCard): RowGlyph {
  if (c.closed) return "closed";
  if (c.state === "applied") return "applied";
  if (c.state === "added") return "added";
  if (c.hardRule) return "ruled";
  if (c.state === "hidden") return "hidden";
  if (c.saved || c.state === "saved") return "saved";
  if (c.state === "new") return "new";
  return null;
}

export const GLYPH_WORD: Record<Exclude<RowGlyph, null>, string> = {
  closed: "Closed",
  applied: "Applied",
  added: "On deck",
  ruled: "Ruled out",
  hidden: "Hidden",
  saved: "Saved",
  new: "New",
};

/** What a screen reader hears for the row. */
export function rowLabel(c: JobCard, now: number): string {
  const g = glyphOf(c);
  const parts = [c.role, [c.company, c.location].filter(Boolean).join(", "), ...tagsOf(c)];
  if (c.posted) parts.push(`${ago(c.posted, now)} ago`);
  parts.push(`fit ${c.fit} of 4`);
  if (g) parts.push(g === "ruled" ? `ruled out: ${c.hardNote}` : GLYPH_WORD[g]);
  const before = appliedMark(c);
  if (before) parts.push(before);
  return parts.join(", ");
}

export function FitBars({ fit, className }: { fit: number; className?: string }) {
  return (
    <span className={`${styles.fit} ${className ?? ""}`} aria-hidden="true">
      {[1, 2, 3, 4].map((i) => (
        <i key={i} data-on={i <= fit ? "" : undefined} />
      ))}
    </span>
  );
}

/** The state glyph, alone (also used by the field's label and the company sheet). */
export function StateGlyph({ card }: { card: JobCard }) {
  const g = glyphOf(card);
  switch (g) {
    case null:
      return null;
    case "closed":
      return <span className={styles.word}>CLOSED</span>;
    case "hidden":
      return <span className={styles.word}>HIDDEN</span>;
    case "new":
      return <span className={styles.newDot} />;
    case "saved":
      return (
        <svg className={styles.glyph} width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
          <path d="M3 1.75h6v8.5L6 8.1l-3 2.15z" className={styles.bookmark} />
        </svg>
      );
    case "added":
      return <Dart size={15} className={styles.dart} />;
    case "applied":
      return (
        <svg className={styles.glyph} width="13" height="13" viewBox="0 0 12 12" aria-hidden="true">
          <path d="M2.4 6.3 4.9 8.7l4.7-5.3" className={styles.check} />
        </svg>
      );
    case "ruled":
      return (
        <span className={styles.ruled}>
          <svg className={styles.glyph} width="13" height="13" viewBox="0 0 12 12" aria-hidden="true">
            <circle cx="6" cy="6" r="4.6" className={styles.dashed} />
          </svg>
          <span className={styles.why} role="tooltip">
            {card.hardNote || "Ruled out"}
          </span>
        </span>
      );
  }
}

export const JobRow = memo(function JobRow({ card, now }: { card: JobCard; now: number }) {
  const mark = appliedMark(card);
  // The mark takes the room of the pay and level tags (the line never cuts it short).
  const tags = tagsOf(card).slice(0, mark ? 1 : 3);
  const where = [card.company, card.location].filter(Boolean).join(" · ");
  const dim = card.closed || card.state === "hidden";
  return (
    <span className={styles.inner} data-dim={dim ? "" : undefined}>
      <CompanyIcon id={card.companyId} name={card.company} etag={card.iconEtag} size={32} className={styles.icon} />
      <span className={styles.role}>{card.role}</span>
      <span className={styles.text}>
        <span className={styles.where}>{where}</span>
        {(tags.length > 0 || mark) && (
          <span className={styles.tags}>
            {tags.join("  ")}
            {mark && (
              <span className={styles.before} title={mark}>
                {tags.length > 0 ? "  " : ""}
                <span className={styles.beforeRing} aria-hidden="true" />
                APPLIED BEFORE
              </span>
            )}
          </span>
        )}
      </span>
      <span className={styles.end}>
        <span className={styles.top}>
          <StateGlyph card={card} />
          {card.posted && <span className={styles.age}>{ago(card.posted, now).toUpperCase()}</span>}
        </span>
        <FitBars fit={card.fit} />
      </span>
    </span>
  );
});

/** A row while its block loads. */
export function SkeletonRow() {
  return (
    <span className={styles.inner} data-skeleton="">
      <span className={styles.skIcon} />
      <span className={styles.text}>
        <i className={styles.skLine} />
        <i className={styles.skLine} data-short="" />
      </span>
      <span className={styles.end}>
        <i className={styles.skBars} />
      </span>
    </span>
  );
}
