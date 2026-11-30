// PostingSheet (round 3, spec §6.3): the posting as it was when the application was sent
// (`apps.snapshot`, frozen when the submit intent is written): the mono caption `SAVED 21 NOV`,
// or `LIVE COPY` while not yet frozen; the facts as mono rows (`NOT STATED` where the posting is
// silent) and the description in readable paragraphs and bullets. Fetched when the sheet first
// comes to the front (and again once the application is sent, to pick up the frozen copy).

import { useEffect, useMemo, useState } from "react";
import { appSnapshot } from "../../host/actions";
import type { PostingSnapshot } from "../../host/gen";
import { day } from "../../host/time";
import { asHostError } from "../../host/transport";
import { Icon, Tag } from "../../theme/parts";
import type { SheetProps } from "../contracts";
import { SheetHead } from "./sheet-parts";
import { NOT_STATED, captionOf, factRows, sectionsOf } from "./posting.logic";
import styles from "./posting.module.css";

type Got = { key: string; snap: PostingSnapshot | null; error: string | null; missing: boolean };

export function PostingSheet({ app, active }: SheetProps) {
  // One fetch per application and per sent state (a sent application's copy is the frozen one).
  const key = `${app.id}:${app.hostStatus === "submitted" ? "sent" : "open"}`;
  const [got, setGot] = useState<Got | null>(null);
  const [attempt, setAttempt] = useState(0);
  const [wanted, setWanted] = useState(false);
  // It first came to the front: from now on it keeps its copy fresh.
  if (active && !wanted) setWanted(true);

  useEffect(() => {
    if (!wanted || got?.key === key) return;
    let live = true;
    appSnapshot(app.id).then(
      (snap) => live && setGot({ key, snap, error: null, missing: false }),
      (e) => {
        if (!live) return;
        const err = asHostError(e);
        setGot({ key, snap: null, error: err.code === "not_found" ? null : err.message, missing: err.code === "not_found" });
      },
    );
    return () => {
      live = false;
    };
  }, [wanted, key, got?.key, app.id, attempt]);

  const current = got?.key === key ? got : null;
  const snap = current?.snap ?? null;

  return (
    <div className={styles.root}>
      <SheetHead label="POSTING">
        {snap && (
          <Tag tone={snap.frozen ? "ink" : "plain"} className={snap.frozen ? undefined : styles.live}>
            {captionOf(snap, day)}
          </Tag>
        )}
      </SheetHead>
      {!current ? (
        <Loading />
      ) : current.error ? (
        <div className={styles.state}>
          <p className={styles.stateWord}>COULD NOT READ THE COPY</p>
          <p className={styles.fail}>{current.error}</p>
          <button
            type="button"
            className={styles.retry}
            onClick={() => {
              setGot(null);
              setAttempt((n) => n + 1);
            }}
          >
            <Icon name="rotate" size={13} />
            Try again
          </button>
        </div>
      ) : current.missing || !snap ? (
        <div className={styles.state}>
          <p className={styles.stateWord}>NO COPY SAVED</p>
          <p className={styles.quiet}>Sent before copies of postings were kept.</p>
        </div>
      ) : (
        <Snapshot snap={snap} />
      )}
    </div>
  );
}

function Loading() {
  return (
    <div className={styles.state} aria-busy="true">
      <p className={styles.stateWord}>LOADING</p>
      <span className={styles.ghost} />
      <span className={styles.ghost} />
      <span className={styles.ghost} data-short="" />
    </div>
  );
}

function Snapshot({ snap }: { snap: PostingSnapshot }) {
  const p = snap.posting;
  const facts = factRows(snap, (iso) => day(iso).toUpperCase());
  const sections = useMemo(() => sectionsOf(p.description), [p.description]);
  return (
    <>
      <header className={styles.title}>
        <p className={styles.eyebrow}>
          <span>{p.company}</span>
          {p.location && (
            <>
              <span className={styles.dot} aria-hidden="true">
                ·
              </span>
              <span>{p.location}</span>
            </>
          )}
        </p>
        <h4 className={styles.role}>{p.role}</h4>
      </header>

      <dl className={styles.facts}>
        {facts.map((f) => (
          <div key={f.label} className={styles.fact}>
            <dt>{f.label}</dt>
            <dd data-unset={f.value === null || undefined}>{f.value ?? NOT_STATED}</dd>
          </div>
        ))}
      </dl>

      {sections.length === 0 ? (
        <p className={styles.quiet}>NO DESCRIPTION SAVED</p>
      ) : (
        <div className={styles.body}>
          {sections.map((s, i) => (
            <section key={`${i}-${s.heading}`} className={styles.section}>
              {s.heading && <h5 className={styles.heading}>{s.heading}</h5>}
              {s.paragraphs.map((t, j) => (
                <p key={j} className={styles.para}>
                  {t}
                </p>
              ))}
              {s.bullets.length > 0 && (
                <ul className={styles.bullets}>
                  {s.bullets.map((b, j) => (
                    <li key={j}>{b}</li>
                  ))}
                </ul>
              )}
            </section>
          ))}
        </div>
      )}
      {p.fetchedAt && <p className={styles.foot}>READ {day(p.fetchedAt).toUpperCase()}</p>}
    </>
  );
}
