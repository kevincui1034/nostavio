// Settings › About › UPDATES: this window's own installation (on a paired PC's view too, which
// says so). The status row and the buttons its state needs, the hairline while downloading, why
// installing waits, what's new (plain text; https links open through the shell's opener on a
// click), and `Automatic updates`. The words are `updates.logic.ts`; the state is the shell's
// (`host/updates.ts`), shared with the bottom-right card (`shell/update-card.tsx`). When
// applications wait on the user, the step's button first shows the warning (their names,
// `Update anyway`, `Later`; `interrupted.logic.ts`), and focus moves to `Later`.

import { useEffect, useRef } from "react";
import { openLink } from "../host/links";
import { useApps, useConn } from "../host/store";
import { useNow } from "../host/time";
import {
  cancelUpdate,
  checkForUpdates,
  downloadAndInstall,
  installUpdate,
  retryUpdate,
  setAutomaticUpdates,
  updateAnyway,
  updateLater,
  useUpdates,
} from "../host/updates";
import { cx } from "../theme/parts";
import { Toggle } from "./controls";
import { Row, Section } from "./frame";
import { waitingHere, warningWords, type WarningWords } from "./interrupted.logic";
import { display, noteParts, runningHere, type UpdateAction } from "./updates.logic";
import base from "./settings.module.css";
import styles from "./updates.module.css";

const RUN: Record<UpdateAction, () => void> = {
  check: () => void checkForUpdates(),
  download: () => void downloadAndInstall("about"),
  cancel: () => void cancelUpdate(),
  install: () => void installUpdate("about"),
  later: updateLater,
  retry: () => void retryUpdate(),
  anyway: () => void updateAnyway(),
};

export function UpdatesSection() {
  const { view, dismissed, installError, automatic, warning } = useUpdates();
  const apps = useApps();
  const { host } = useConn();
  const now = useNow(30_000, view?.state === "upToDate");
  const list = apps.status === "ready" ? apps.value : null;
  const running = runningHere(list, host);
  const warn = warning ? warningWords(warning.listed ?? waitingHere(list, host)) : null;
  const d = display({ view, running, dismissed, installError, now, warning: warn });
  const off = view?.state === "notInstalled";

  // The warning asked for here: focus goes to its safe answer.
  const laterRef = useRef<HTMLButtonElement>(null);
  const asked = d.warning !== null && warning?.origin === "about";
  useEffect(() => {
    if (asked) laterRef.current?.focus({ preventScroll: true });
  }, [asked]);

  return (
    <Section id="updates" title="UPDATES" mark={undefined}>
      <Row
        row="updates"
        name={
          <span className={cx(styles.status, d.tone === "fail" && styles.fail)} role="status" aria-live="polite">
            <span>{d.line}</span>
            {d.mono && <span className={styles.mono}>· {d.mono}</span>}
          </span>
        }
        wrap
        note={
          <div className={styles.under}>
            {d.progress !== null && (
              <div className={styles.track} role="progressbar" aria-label="Download" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(d.progress * 100)}>
                <span className={styles.fill} style={{ transform: `scaleX(${d.progress})` }} />
              </div>
            )}
            {d.warning && <Warning words={d.warning} />}
            {d.blocked && <p className={styles.blocked}>{d.blocked}</p>}
            {d.offer && d.offer.notes.trim() !== "" && <Notes version={d.offer.version} notes={d.offer.notes} />}
            {host.kind === "remote" && (
              <p className={styles.quiet}>
                These updates are for this window on this PC, not for {host.name}.
              </p>
            )}
            {view && view.state !== "notInstalled" && <p className={styles.quiet}>THIS WINDOW · {view.current}</p>}
          </div>
        }
      >
        {d.buttons.length > 0 && (
          <span className={base.pair}>
            {d.buttons.map((b) => (
              <button
                key={b.id}
                ref={b.id === "later" && d.warning ? laterRef : undefined}
                type="button"
                className={base.small}
                disabled={b.disabled}
                onClick={RUN[b.id]}
              >
                {b.label}
              </button>
            ))}
          </span>
        )}
      </Row>
      <Row
        row="automatic-updates"
        name="Automatic updates"
        note={<p className={styles.quiet}>Downloads new versions in the background. You choose when to restart.</p>}
      >
        <Toggle label="Automatic updates" on={automatic} disabled={off} onChange={setAutomaticUpdates} />
      </Row>
    </Section>
  );
}

/** The applications whose tabs the install closes: the sentence, then at most three names. */
function Warning({ words }: { words: WarningWords }) {
  return (
    <div className={styles.warning} role="alert">
      <p className={styles.blocked}>{words.sentence}</p>
      <ul className={styles.names}>
        {words.names.map((n, i) => (
          <li key={i}>{n}</li>
        ))}
        {words.more && <li className={styles.more}>{words.more}</li>}
      </ul>
    </div>
  );
}

/** `What's new in 0.3.2`: the notes as text; an https address is a link the user may click. */
function Notes({ version, notes }: { version: string; notes: string }) {
  return (
    <div className={styles.notes}>
      <p className={styles.notesHead}>What&rsquo;s new in {version}</p>
      <p className={styles.notesText}>
        {noteParts(notes).map((p, i) =>
          p.kind === "link" ? (
            <button key={i} type="button" className={styles.link} onClick={() => void openLink(p.url)}>
              {p.text}
            </button>
          ) : (
            <span key={i}>{p.text}</span>
          ),
        )}
      </p>
    </div>
  );
}
