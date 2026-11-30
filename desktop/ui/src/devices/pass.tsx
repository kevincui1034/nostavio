// The two cards that sit over the orbit: the pairing pass (a boarding pass with the
// perforation: the one-time code, its countdown ring, ADDRESS and EXPIRES) and the citron
// `Pair this device?` request, which outranks it.

import { useEffect, useRef } from "react";
import type { DeviceKind, PairCode } from "../host/gen";
import { clock } from "../host/time";
import { Icon, InkPill, cx } from "../theme/parts";
import { countdown, groupCode, kindLabel } from "./model";
import styles from "./pass.module.css";

export type PairPassProps = {
  /** `null` when `pair.start` failed (Tailscale not found). */
  code: PairCode | null;
  issued: number;
  now: number;
  address: { text: string; known: boolean };
  busy: boolean;
  onNewCode: () => void;
  onDone: () => void;
};

const RING = 2 * Math.PI * 19;

export function PairPass({ code, issued, now, address, busy, onNewCode, onDone }: PairPassProps) {
  const left = code ? countdown(code.expires, issued, now) : null;
  const expired = !left || left.expired;
  const doneRef = useRef<HTMLButtonElement>(null);
  // The pass takes focus when it opens, so Esc and Tab start here.
  useEffect(() => {
    doneRef.current?.focus({ preventScroll: true });
  }, []);

  return (
    <div className={styles.wrap} data-state={!code ? "none" : expired ? "expired" : "live"}>
      <section
        className={styles.pass}
        role="dialog"
        aria-label="Pairing code"
        onKeyDown={(e) => {
          if (e.key === "Escape") {
            e.stopPropagation();
            onDone();
          }
        }}
      >
        <div className={styles.top}>
          <div className={styles.head}>
            <p className={styles.eyebrow}>ONE-TIME CODE</p>
            {code && (
              <span className={styles.timer} aria-live="off">
                <svg width="46" height="46" viewBox="0 0 46 46" fill="none" aria-hidden="true">
                  <circle cx="23" cy="23" r="19" className={styles.ringTrack} />
                  <circle
                    cx="23"
                    cy="23"
                    r="19"
                    className={styles.ringLeft}
                    strokeDasharray={RING.toFixed(2)}
                    strokeDashoffset={(RING * (1 - (left?.fraction ?? 0))).toFixed(2)}
                    transform="rotate(-90 23 23)"
                  />
                </svg>
                <span className={styles.left}>{expired ? "0:00" : left?.label}</span>
              </span>
            )}
          </div>

          <p className={cx(styles.code, expired && styles.codeOff)} aria-label={code ? `Code ${code.code.split("").join(" ")}` : "No code"}>
            {code ? groupCode(code.code) : "–––– ––––"}
          </p>

          <p className={styles.line}>
            {!code ? "Install Tailscale, then try again." : expired ? <span className={styles.expired}>EXPIRED</span> : "A paired device can use this PC's terminals."}
          </p>
        </div>

        <div className={styles.perf} aria-hidden="true">
          <span className={styles.perfLine} />
        </div>

        <div className={styles.stub}>
          <dl className={styles.rows}>
            <div className={styles.row}>
              <dt>ADDRESS</dt>
              <dd className={cx(!address.known && styles.unknown)}>{address.text}</dd>
            </div>
            <div className={styles.row}>
              <dt>EXPIRES</dt>
              <dd>{code ? (expired ? "EXPIRED" : clock(code.expires)) : "—"}</dd>
            </div>
          </dl>
          <div className={styles.actions}>
            {(expired || !code) && (
              <InkPill icon="rotate" onClick={onNewCode} disabled={busy}>
                {code ? "New code" : "Try again"}
              </InkPill>
            )}
            <button ref={doneRef} type="button" className={styles.done} onClick={onDone}>
              Done
            </button>
          </div>
        </div>
      </section>
    </div>
  );
}

export type RequestCardProps = {
  name: string;
  kind: DeviceKind;
  more: number;
  busy: boolean;
  error: string | null;
  onAnswer: (accept: boolean) => void;
};

export function RequestCard({ name, kind, more, busy, error, onAnswer }: RequestCardProps) {
  const actionsRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    actionsRef.current?.querySelector<HTMLButtonElement>("button")?.focus({ preventScroll: true });
  }, []);
  return (
    <section className={styles.request} role="alertdialog" aria-label="Pair this device?">
      <div className={styles.reqHead}>
        <p className={styles.eyebrow}>PAIR REQUEST</p>
        {more > 0 && <p className={styles.eyebrow}>+{more} WAITING</p>}
      </div>
      <h2 className={styles.ask}>Pair this device?</h2>
      <div className={styles.device}>
        <span className={styles.deviceName}>{name}</span>
        <span className={styles.kindTag}>{kindLabel(kind)}</span>
      </div>
      <p className={styles.grant}>
        <Icon name="terminal" size={14} />
        It can use this PC&apos;s terminals.
      </p>
      <div ref={actionsRef} className={styles.reqActions}>
        <InkPill icon="check" disabled={busy} onClick={() => onAnswer(true)}>
          Accept
        </InkPill>
        <button type="button" className={styles.done} disabled={busy} onClick={() => onAnswer(false)}>
          Reject
        </button>
      </div>
      {error && <p className={styles.error}>{error}</p>}
    </section>
  );
}
