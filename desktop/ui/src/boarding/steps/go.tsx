// GO (round 5, the last step): what the flight carries, in four mono rows (WORK, ROLES, WHERE,
// TERMS), and `Find my roles`, which saves what WHAT YOU WANT still holds, asks the feed for roles
// and clears the flight to the deck. What still waits in the Bank is one quiet line.

import { useState } from "react";
import { nowMs } from "../../host/time";
import { asHostError } from "../../host/transport";
import { cx } from "../../theme/parts";
import { nextDraft, savedWant, termsDraft, whereDraft } from "../drafts";
import { toConfirm, workCounts } from "../flow";
import { levelsFor } from "../levels";
import { EMPTY_PREFERENCES, thousands } from "../prefs";
import type { Boarding } from "../use-boarding";
import { Disc, FaceHead, Facts, Message, parts } from "./step-parts";
import styles from "./go.module.css";

const MODE: Record<string, string> = { remote: "REMOTE", hybrid: "HYBRID", onsite: "ON-SITE" };

export function GoFace({ b }: { b: Boarding }) {
  const saved = b.settings?.preferences ?? EMPTY_PREFERENCES;
  const experiences = b.bank?.view.identity.experiences ?? [];
  const p = savedWant(
    saved,
    nextDraft(b.drafts, b.settings?.preferences ?? null, levelsFor(experiences, nowMs())),
    whereDraft(b.drafts, b.settings?.preferences ?? null),
    termsDraft(b.drafts, b.settings?.preferences ?? null),
  );
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const w = workCounts(b.bank);
  const waiting = toConfirm(b.bank);
  const wait = waiting.skills + waiting.bullets;

  // Jobs and projects; the skills only when one of the two is missing (the row is one line).
  const kinds = [w.jobs > 0 && `${w.jobs} ${w.jobs === 1 ? "JOB" : "JOBS"}`, w.projects > 0 && `${w.projects} ${w.projects === 1 ? "PROJECT" : "PROJECTS"}`].filter(Boolean);
  const work = kinds.length === 0 ? (w.skills > 0 ? `${w.skills} SKILLS` : "LATER") : kinds.length === 1 && w.skills > 0 ? `${kinds[0]} · ${w.skills} SKILLS` : kinds.join(" · ");
  const roles = p.roles.length === 0 ? "—" : p.roles.length === 1 ? p.roles[0] : `${p.roles[0]} +${p.roles.length - 1}`;
  const where = [p.workModes.length >= 3 ? "ANY" : p.workModes.map((m) => MODE[m]).join(" "), p.locations[0]].filter(Boolean).join(" · ") || "—";
  const terms = [p.salaryMin !== null ? `${p.currency} ${thousands(p.salaryMin)}+` : null, p.authorizedIn.length > 0 ? p.authorizedIn.join(", ") : null].filter(Boolean).join(" · ") || "ANY";

  const go = async () => {
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      await b.findRoles(p);
    } catch (e) {
      setError(asHostError(e).message);
      setBusy(false);
    }
  };

  return (
    <div className={cx(parts.face, styles.face)}>
      <FaceHead label="FLIGHT PLAN" />
      <Facts
        rows={[
          { label: "WORK", value: work },
          { label: "ROLES", value: roles },
          { label: "WHERE", value: where },
          { label: "TERMS", value: terms },
        ]}
      />
      <div className={styles.slot}>
        {error ? (
          <Message>{error}</Message>
        ) : wait > 0 ? (
          <p className={styles.note}>
            {wait} TO CONFIRM IN THE BANK
          </p>
        ) : null}
      </div>
      <div className={styles.foot}>
        <button type="button" className={parts.ink} data-disc="" data-first="" disabled={busy} aria-busy={busy || undefined} onClick={() => void go()}>
          <span>Find my roles</span>
          <Disc />
        </button>
      </div>
    </div>
  );
}
