// A job, opened (spec §6.2): the dossier's two columns. Left: the company's icon (56px), the
// eyebrow `COMPANY · PLACE`, the role in the serif italic, the facts as mono label and value rows
// (an unknown reads `NOT STATED`), flags as mono tags, a ruled-out job's reason on a citron edge,
// then the actions (round 5: under them, `APPLIED 12 AUG AS <role>` when the host found a past
// application here, and `Launch` asks once first). Right: the pile with five sheets, ROLE in front. Opening a job marks it
// viewed. Keyed by the job's key, so the pile's entrance plays for each job.

import { Fragment, useEffect, useId, useMemo, useRef, useState } from "react";
import type { JobDetail, PostingFlagKind } from "../host/gen";
import { ago, day, useNow } from "../host/time";
import { CompanyIcon } from "../theme/company-icon";
import { Icon, Tag } from "../theme/parts";
import { Pile } from "../deck/pile/pile";
import { ActionsBar } from "./actions-bar";
import { appliedLine } from "./actions-bar.logic";
import { LEVEL_WORD, MODE_WORD, PORTAL_WORD, TYPE_WORD } from "./query";
import { CompanySheet } from "./sheets/company";
import { FormSheet } from "./sheets/form";
import { MatchSheet } from "./sheets/match";
import { RoleSheet } from "./sheets/role";
import { SkillsSheet, skillsCount } from "./sheets/skills";
import type { JobsCache } from "./use-jobs";
import styles from "./detail.module.css";

export const NOT_STATED = "NOT STATED";

const FLAG_WORD: Record<PostingFlagKind, string> = {
  clearance: "CLEARANCE",
  citizenship: "CITIZENSHIP",
  country: "WORK COUNTRY",
  experience: "EXPERIENCE",
  onsite: "ON-SITE",
  stale: "STALE",
  closed: "CLOSED",
};

/** `5+`, `3–7`, or null. */
export function yearsWord(min: number | null, max: number | null): string | null {
  if (min !== null && max !== null) return `${min}–${max}`;
  if (min !== null) return `${min}+`;
  if (max !== null) return `UP TO ${max}`;
  return null;
}

/**
 * The facts grid, as label and value (null: not stated), whether the row spans both columns,
 * and whether its value must be read whole (a host name: it wraps rather than being cut).
 */
export function factRows(d: JobDetail, now: number): [string, string | null, boolean?, boolean?][] {
  const f = d.facts;
  const c = d.card;
  const posted = c.posted ? `${day(c.posted).toUpperCase()} · ${ago(c.posted, now).toUpperCase()}` : null;
  return [
    ["MODE", f.workMode ? MODE_WORD[f.workMode] : null],
    ["TYPE", f.employment ? TYPE_WORD[f.employment] : null],
    ["LEVEL", f.seniority ? LEVEL_WORD[f.seniority] : null],
    ["YEARS", yearsWord(f.yearsMin, f.yearsMax)],
    ["PAY", f.comp?.display || null, true],
    ["POSTED", posted],
    ["TEAM", f.team || null],
    ["COUNTRY", f.country ? [f.country, f.region].filter(Boolean).join(" · ") : null],
    ["REQ", f.requisitionId || null],
    ["BOARD", PORTAL_WORD[c.portal], true],
    ["APPLY AT", f.applyHost || null, true, true],
  ];
}

/** A host name with a line break allowed after each dot (`careers.<wbr>palletmaps.<wbr>example`). */
function atDots(host: string) {
  const parts = host.split(".");
  return parts.map((p, i) => (
    <Fragment key={i}>
      {p}
      {i < parts.length - 1 && (
        <>
          .<wbr />
        </>
      )}
    </Fragment>
  ));
}

type SheetId = "role" | "skills" | "match" | "form" | "company";

function Ready({ d, cache, onClose, onOpen }: { d: JobDetail; cache: JobsCache; onClose: () => void; onOpen: (key: string) => void }) {
  const headingId = useId();
  const headingRef = useRef<HTMLHeadingElement>(null);
  const [front, setFront] = useState<SheetId>("role");
  const now = useNow(60_000);
  const c = d.card;
  const applied = c.appliedBefore ? appliedLine(c.appliedBefore, new Date(now).getFullYear()) : null;

  // Focus the heading, unless the list kept it (browsing with the keys).
  useEffect(() => {
    const at = document.activeElement;
    if (!at || !at.closest("[role='listbox']")) headingRef.current?.focus({ preventScroll: true });
  }, []);

  const sheets = useMemo(() => {
    const skills = skillsCount(d);
    return [
      { id: "role", label: "ROLE", node: <RoleSheet detail={d} /> },
      { id: "skills", label: "SKILLS", ...(skills ? { count: skills } : {}), node: <SkillsSheet detail={d} /> },
      { id: "match", label: "MATCH", node: <MatchSheet detail={d} /> },
      { id: "form", label: "FORM", ...(d.questionsKnown ? { count: d.questions.length } : {}), node: <FormSheet detail={d} /> },
      { id: "company", label: "COMPANY", count: d.siblings.length, node: <CompanySheet detail={d} onOpen={onOpen} /> },
    ];
  }, [d, onOpen]);

  const flags = d.facts.flags;
  const where = [c.company, c.location].filter(Boolean);

  return (
    <article className={styles.root} aria-labelledby={headingId} data-ruled={c.hardRule ? "" : undefined}>
      <div className={styles.top}>
        <button type="button" className={styles.back} onClick={onClose}>
          <Icon name="arrow" size={15} className={styles.backArrow} />
          <span>Jobs</span>
        </button>
      </div>

      <div className={styles.left}>
        <header className={styles.identity}>
          <CompanyIcon id={c.companyId} name={c.company} etag={c.iconEtag} size={56} className={styles.icon} />
          <p className={styles.eyebrow}>
            {where.map((w, i) => (
              <span key={w}>
                {i > 0 && (
                  <span aria-hidden="true" className={styles.dot}>
                    ·
                  </span>
                )}
                {w}
              </span>
            ))}
          </p>
          <h2 id={headingId} ref={headingRef} tabIndex={-1} className={styles.role}>
            {c.role}
          </h2>
        </header>

        <dl className={styles.facts}>
          {factRows(d, now).map(([label, value, wide, whole]) => (
            <div key={label} className={styles.fact} data-wide={wide ? "" : undefined}>
              <dt>{label}</dt>
              <dd data-unknown={value === null ? "" : undefined} data-whole={whole ? "" : undefined} title={value ?? undefined}>
                {value === null ? NOT_STATED : whole ? atDots(value) : value}
              </dd>
            </div>
          ))}
        </dl>

        {(flags.length > 0 || c.closed || d.facts.sponsorship || d.facts.clearance) && (
          <p className={styles.flags}>
            {c.closed && <Tag>CLOSED</Tag>}
            {flags.map((f) => (
              <Tag key={f.kind + f.note} tone={f.hard ? "added" : "plain"}>
                <span title={f.note}>{FLAG_WORD[f.kind]}</span>
              </Tag>
            ))}
            {d.facts.clearance && !flags.some((f) => f.kind === "clearance") && <Tag tone="added">CLEARANCE</Tag>}
            {d.facts.sponsorship === "offers" && <Tag tone="cobalt">SPONSORS</Tag>}
            {d.facts.sponsorship === "refuses" && <Tag>NO SPONSORSHIP</Tag>}
          </p>
        )}

        {c.hardRule && (
          <p className={styles.ruled}>
            <span className={styles.ruledWord}>RULED OUT</span>
            <span>{c.hardNote || "A hard rule"}</span>
          </p>
        )}

        <ActionsBar key={c.key} detail={d} cache={cache} onHidden={onClose} />
        {applied && (
          <p className={styles.applied}>
            <span className={styles.appliedRing} aria-hidden="true" />
            <span className={styles.appliedLead}>{applied.lead}</span> <span className={styles.appliedRole} title={applied.role}>{applied.role}</span>
          </p>
        )}
      </div>

      <Pile className={styles.pile} sheets={sheets} front={front} onFront={(id) => setFront(id as SheetId)} label="Job sheets" />
    </article>
  );
}

export function JobDetailView({ jobKey, cache, onClose, onOpen }: { jobKey: string; cache: JobsCache; onClose: () => void; onOpen: (key: string) => void }) {
  useEffect(() => {
    cache.loadDetail(jobKey);
  }, [cache, jobKey]);
  const d = cache.detail(jobKey);

  // Opening a job marks it viewed (once).
  const viewed = useRef<string | null>(null);
  const isNew = d.status === "ready" && d.value.card.state === "new";
  useEffect(() => {
    if (!isNew || viewed.current === jobKey) return;
    viewed.current = jobKey;
    void cache.mark([jobKey], "viewed").catch(() => {});
  }, [cache, jobKey, isNew]);

  if (d.status === "ready") return <Ready d={d.value} cache={cache} onClose={onClose} onOpen={onOpen} />;
  return (
    <div className={styles.root} data-state={d.status}>
      <div className={styles.top}>
        <button type="button" className={styles.back} onClick={onClose}>
          <Icon name="arrow" size={15} className={styles.backArrow} />
          <span>Jobs</span>
        </button>
      </div>
      {d.status === "loading" ? (
        <div className={styles.left} aria-busy="true">
          <span className={styles.skIcon} />
          <i className={styles.skLine} />
          <i className={styles.skTitle} />
          <i className={styles.skTitle} data-short="" />
        </div>
      ) : (
        <div className={styles.gone}>
          <p className={styles.goneWord}>{d.error === "not_found" ? "NO LONGER LISTED" : "COULD NOT LOAD"}</p>
          {d.error !== "not_found" && <p className={styles.goneLine}>{d.error}</p>}
          <button type="button" className={styles.goneBack} onClick={onClose}>
            <Icon name="arrow" size={14} className={styles.backArrow} />
            JOBS
          </button>
        </div>
      )}
    </div>
  );
}
