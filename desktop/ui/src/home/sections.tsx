// Home's blocks that read the applications: the pick-up card, Needs you, In flight and While
// you were away. Each is drawn only when it has something to show (home.tsx decides,
// blocks.logic.ts); none draws an empty box or a zero. Every button lands on the exact place:
// the dossier with the need showing, the import review, the chat, the job, the deck under the
// status chip the line speaks of.

import type { ReactNode } from "react";
import { NO_FILTER, type StatusChip } from "../deck/manifest-filter.logic";
import type { DeckApp } from "../deck/model";
import { setAppFilter } from "../deck/use-app-filter";
import { useInterruptedMarks } from "../host/interrupted-marks";
import { ago } from "../host/time";
import { MARK_TAG } from "../settings/interrupted.logic";
import { navigate } from "../shell/router";
import { Icon, InkPill, ProgressGlyph, Tag } from "../theme/parts";
import { ageWords, type AwayLine, type AwayTarget } from "./away.logic";
import { flightWord } from "./flight.logic";
import type { MoreLink, NeedRow } from "./needs.logic";
import type { PickUp } from "./pickup.logic";
import styles from "./sections.module.css";

/** The deck under one status chip (the search cleared), as the line or link says. */
export function openDeck(status: StatusChip): void {
  setAppFilter({ ...NO_FILTER, status });
  navigate({ view: "deck", appId: null });
}

function go(target: AwayTarget): void {
  if ("deck" in target) openDeck(target.deck);
  else navigate(target.route);
}

/** A block: its mono heading over a hairline, an optional link at the right. */
export function Block({ id, title, end, children, className }: { id: string; title: string; end?: ReactNode; children: ReactNode; className?: string }) {
  return (
    <section className={`${styles.block} ${className ?? ""}`} aria-labelledby={id}>
      <div className={styles.head}>
        <h2 id={id} className={styles.heading}>
          {title}
        </h2>
        {end && <span className={styles.headEnd}>{end}</span>}
      </div>
      {children}
    </section>
  );
}

/** A quiet text link (`All in the deck`). */
export function TextLink({ children, onClick, label }: { children: ReactNode; onClick: () => void; label?: string }) {
  return (
    <button type="button" className={styles.textLink} onClick={onClick} aria-label={label}>
      {children}
    </button>
  );
}

/* ------------------------------------------------------------------ */
/* Pick up where you left off                                         */
/* ------------------------------------------------------------------ */

export function PickUpCard({ pick, now }: { pick: PickUp; now: number }) {
  return (
    <section className={styles.pickUp} aria-labelledby="home-pickup" data-pickup="">
      <div className={styles.pickHead}>
        <h2 id="home-pickup" className={styles.heading}>
          WHERE YOU LEFT OFF
        </h2>
        <span className={styles.pickTime}>{ageWords(pick.at, now)}</span>
      </div>
      <div className={styles.pickBody}>
        <p className={styles.pickLine}>
          {pick.lead} <strong className={styles.pickObject}>{pick.object}</strong>
        </p>
        <InkPill className={styles.pickGo} onClick={() => navigate(pick.target)} aria-label={`Continue, ${pick.spoken}`}>
          Continue
        </InkPill>
      </div>
    </section>
  );
}

/* ------------------------------------------------------------------ */
/* Needs you                                                          */
/* ------------------------------------------------------------------ */

function waitedWords(row: NeedRow, now: number): string {
  if (row.due) return row.due;
  if (!row.since) return "";
  const a = ago(row.since, now).toUpperCase();
  return a === "NOW" || a === "" ? "JUST NOW" : `WAITING ${a}`;
}

export function NeedsBlock({ rows, more, now }: { rows: NeedRow[]; more: MoreLink | null; now: number }) {
  // An application whose tab an update closed (the deck's rows only, not its follow-ups).
  const marks = useInterruptedMarks();
  return (
    <Block id="home-needs" title="NEEDS YOU" end={more ? <TextLink onClick={() => openDeck(more.status)}>{more.label}</TextLink> : null}>
      <ul className={styles.rows}>
        {rows.map((row) => (
          <li key={row.key} className={styles.row} data-kind={row.kind}>
            <span className={styles.mark} data-kind={row.kind} aria-hidden="true" />
            <span className={styles.text}>
              <span className={styles.title} title={row.title}>
                {row.title}
              </span>
              <span className={styles.what} title={row.what}>
                {row.what}
                {row.more > 0 && <span className={styles.more}> · {row.more} more</span>}
              </span>
              {row.key.startsWith("app:") && row.appId && marks.has(row.appId) && <Tag className={styles.interrupted}>{MARK_TAG}</Tag>}
            </span>
            <span className={styles.time}>{waitedWords(row, now)}</span>
            <button type="button" className={styles.act} onClick={() => navigate(row.target)} aria-label={`${row.act}, ${row.spoken}`} data-row-act="">
              {row.act}
            </button>
          </li>
        ))}
      </ul>
    </Block>
  );
}

/* ------------------------------------------------------------------ */
/* In flight                                                          */
/* ------------------------------------------------------------------ */

export function InFlightBlock({ apps, total, paused }: { apps: DeckApp[]; total: number; paused: ReactNode }) {
  return (
    <Block id="home-flight" title="IN FLIGHT" end={total > 0 ? <TextLink onClick={() => openDeck("flying")}>All in the deck</TextLink> : null}>
      {paused}
      {apps.length > 0 && (
        <ul className={styles.rows}>
          {apps.map((app) => {
            const title = app.role ? `${app.company} · ${app.role}` : app.company;
            return (
              <li key={app.id} className={styles.row} data-kind="flight">
                <ProgressGlyph status={app.status} progress={app.progress} size={22} className={styles.glyph} />
                <span className={styles.text}>
                  <span className={styles.title} title={title}>
                    {title}
                  </span>
                </span>
                <span className={styles.stateWord} data-status={app.status}>
                  {flightWord(app)}
                </span>
                <button
                  type="button"
                  className={styles.act}
                  onClick={() => navigate({ view: "deck", appId: app.id })}
                  aria-label={`Open, ${app.role ? `${app.company}, ${app.role}` : app.company}`}
                  data-row-act=""
                >
                  Open
                </button>
              </li>
            );
          })}
        </ul>
      )}
    </Block>
  );
}

/* ------------------------------------------------------------------ */
/* While you were away                                                */
/* ------------------------------------------------------------------ */

export function AwayBlock({ lines }: { lines: AwayLine[] }) {
  return (
    <Block id="home-away" title="WHILE YOU WERE AWAY">
      <ul className={styles.lines}>
        {lines.map((line) => (
          <li key={line.key}>
            <button type="button" className={styles.line} data-key={line.key} onClick={() => go(line.target)}>
              <span>{line.text}</span>
              <Icon name="arrow" size={13} className={styles.lineArrow} />
            </button>
          </li>
        ))}
      </ul>
    </Block>
  );
}
