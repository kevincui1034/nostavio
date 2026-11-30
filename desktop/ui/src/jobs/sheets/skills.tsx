// SKILLS: what the posting asks for, `REQUIRED` and `PREFERRED`, each skill a chip. Have (the
// host says so) = an ink chip with a check; on hover or focus, the user's own spelling and where
// it comes from (`PostgreSQL · RESUME`). Missing = outlined. Nothing is "have" unless the host
// marked it. A posting that names none says `NONE NAMED`.

import type { JobDetail, Skill, SkillMark } from "../../host/gen";
import { useBank } from "../../host/store";
import { Icon } from "../../theme/parts";
import { SheetGroup, SheetHead, SheetLine } from "./sheet-head";
import styles from "./skills.module.css";

const SOURCE_WORD = { resume: "RESUME", user: "YOU", repo: "REPO" } as const;

/** `9/12`: required skills had, of required skills named (null when none are named). */
export function skillsCount(detail: JobDetail): string | null {
  const must = detail.skills.must;
  if (must.length === 0) return null;
  return `${must.filter((s) => s.have).length}/${must.length}`;
}

/** The user's own skill behind a mark: its spelling and sources (or null when unknown here). */
export function ownSkill(mark: SkillMark, skills: Skill[]): { name: string; sources: string[] } | null {
  if (!mark.have) return null;
  const want = (mark.via ?? mark.name).toLowerCase();
  const s = skills.find((x) => x.name.toLowerCase() === want || x.aliases.some((a) => a.toLowerCase() === want));
  if (!s) return mark.via ? { name: mark.via, sources: [] } : null;
  const sources = [...new Set(s.sources.map((src) => SOURCE_WORD[src.kind]))];
  return { name: s.name, sources };
}

function Chips({ marks, skills }: { marks: SkillMark[]; skills: Skill[] }) {
  return (
    <ul className={styles.chips}>
      {marks.map((m) => {
        const own = ownSkill(m, skills);
        const why = own ? [own.name, ...own.sources].join(" · ") : null;
        return (
          <li
            key={m.name}
            className={styles.chip}
            data-have={m.have ? "" : undefined}
            tabIndex={m.have ? 0 : undefined}
            aria-label={m.have ? `${m.name}: you have it${why ? ` (${why})` : ""}` : `${m.name}: missing`}
          >
            {m.have && <Icon name="check" size={12} className={styles.check} />}
            <span>{m.name}</span>
            {why && (
              <span className={styles.why} aria-hidden="true">
                {why}
              </span>
            )}
          </li>
        );
      })}
    </ul>
  );
}

export function SkillsSheet({ detail }: { detail: JobDetail }) {
  const bank = useBank();
  const skills = bank.status === "ready" ? bank.value.view.skills : [];
  const { must, nice } = detail.skills;
  const had = must.filter((s) => s.have).length;
  return (
    <div className={styles.root}>
      <SheetHead label="SKILLS" count={skillsCount(detail) ?? undefined} />
      {must.length === 0 && nice.length === 0 ? (
        <p className={styles.none}>NONE NAMED</p>
      ) : (
        <>
          {must.length > 0 && (
            <SheetLine>
              {had} OF {must.length} REQUIRED
            </SheetLine>
          )}
          <section className={styles.group}>
            <SheetGroup>REQUIRED</SheetGroup>
            {must.length ? <Chips marks={must} skills={skills} /> : <p className={styles.none}>NONE NAMED</p>}
          </section>
          <section className={styles.group}>
            <SheetGroup>PREFERRED</SheetGroup>
            {nice.length ? <Chips marks={nice} skills={skills} /> : <p className={styles.none}>NONE NAMED</p>}
          </section>
          <p className={styles.key}>
            <span className={styles.keyHave}>
              <Icon name="check" size={10} />
            </span>
            YOU HAVE IT
            <span className={styles.keyMissing} />
            MISSING
          </p>
        </>
      )}
    </div>
  );
}
