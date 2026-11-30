// ProofSheet (forked from the website): a boarding-pass receipt that flips to the captured page.
// Live data through the adapter; times in local time with the zone. Owned by area 2 (Dossier).

import { useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { openUrl } from "../../host/actions";
import { clockSeconds, dateParts, day, zone } from "../../host/time";
import { Dart, Icon, cx } from "../../theme/parts";
import type { SheetProps } from "../contracts";
import type { Proof } from "../model";
import { SheetHead, prefersReducedMotion } from "./sheet-parts";
import styles from "./proof.module.css";

export function ProofSheet({ app, active }: SheetProps) {
  const proof = app.proof;
  const rootRef = useRef<HTMLDivElement>(null);

  // The perforation runs to the sheet's edges: mirror the frame's real side padding.
  useLayoutEffect(() => {
    const root = rootRef.current;
    const body = root?.parentElement;
    if (!root || !body) return;
    const sync = () => {
      const css = getComputedStyle(body);
      root.style.setProperty("--pad-l", css.paddingLeft);
      root.style.setProperty("--pad-r", css.paddingRight);
    };
    sync();
    const observer = new ResizeObserver(sync);
    observer.observe(root);
    return () => observer.disconnect();
  }, []);

  // The site may show no number: say so, never stand one in.
  const id = app.source.proof?.confirmationId?.trim() || null;

  return (
    <div ref={rootRef} className={styles.root}>
      {proof ? (
        <Receipt key={proof.submittedAt} proof={proof} id={id} url={app.url} active={active} />
      ) : (
        <Awaiting state={app.status === "stopped" ? "stopped" : app.check ? "uncertain" : "waiting"} reason={app.stopReason} />
      )}
    </div>
  );
}

/* ------------------------------------------------------------------ */
/* Receipt (front) ⟷ captured page (back)                             */
/* ------------------------------------------------------------------ */

function Receipt({ proof, id, url, active }: { proof: Proof; id: string | null; url: string; active: boolean }) {
  const [flipped, setFlipped] = useState(false);
  const stampRef = useRef<HTMLDivElement>(null);
  const ringRef = useRef<HTMLSpanElement>(null);
  const toBackRef = useRef<HTMLButtonElement>(null);
  const toFrontRef = useRef<HTMLButtonElement>(null);
  const moveFocus = useRef(false);

  // The postmark stamps in every time the sheet comes to the front.
  useLayoutEffect(() => {
    if (!active || prefersReducedMotion()) return;
    const stamp = stampRef.current;
    const ring = ringRef.current;
    if (!stamp || !ring) return;
    const delay = 260; // let the sheet arrive first
    const hit = stamp.animate(
      [
        // relative to the resting -11deg, which lives inside the SVG
        { transform: "rotate(-13deg) scale(2.2)", opacity: 0 },
        { transform: "rotate(0deg) scale(0.94)", opacity: 1, offset: 0.7 },
        { transform: "rotate(0deg) scale(1)", opacity: 1 },
      ],
      { duration: 520, delay, easing: "cubic-bezier(.2,1.4,.4,1)", fill: "backwards" },
    );
    const wave = ring.animate(
      [
        { transform: "scale(0.86)", opacity: 0.34 },
        { transform: "scale(1.65)", opacity: 0 },
      ],
      { duration: 760, delay: delay + 330, easing: "cubic-bezier(0.22, 1, 0.36, 1)", fill: "backwards" },
    );
    return () => {
      hit.cancel();
      wave.cancel();
    };
  }, [active]);

  // After a flip, keep keyboard focus on the face that is now visible.
  useEffect(() => {
    if (!moveFocus.current) return;
    moveFocus.current = false;
    (flipped ? toFrontRef : toBackRef).current?.focus({ preventScroll: true });
  }, [flipped]);

  const flip = (next: boolean) => {
    moveFocus.current = true;
    setFlipped(next);
  };

  return (
    <div className={styles.flip}>
      <div className={cx(styles.flipper, flipped && styles.flipped)}>
        {/* Front: the receipt */}
        <section className={cx(styles.face, styles.front)} inert={flipped} aria-label="Receipt">
          <div className={styles.mark} aria-hidden="true">
            <span ref={ringRef} className={styles.ring} />
            <div ref={stampRef} className={styles.stamp}>
              <Postmark iso={proof.submittedAt} />
            </div>
          </div>

          <SheetHead label="PROOF OF SUBMISSION" />

          <div className={styles.idRow}>
            {id ? (
              <>
                <p className={styles.id}>{id}</p>
                <CopyButton value={id} />
              </>
            ) : (
              <p className={styles.noId}>NO ID GIVEN</p>
            )}
          </div>

          <dl className={styles.list}>
            <div className={styles.row}>
              <dt>SENT</dt>
              <dd>
                {day(proof.submittedAt)} <span className={styles.soft}>{clockSeconds(proof.submittedAt)}</span>{" "}
                <span className={styles.zone}>{zone(proof.submittedAt)}</span>
              </dd>
            </div>
            <div className={styles.row}>
              <dt>TO</dt>
              <dd>{proof.host}</dd>
            </div>
            <div className={styles.row}>
              <dt>PACKET</dt>
              <dd className={styles.packet}>
                <span>{proof.resumeFile}</span>
                <span className={cx(styles.soft, styles.keep)}>{proof.answers} answers</span>
              </dd>
            </div>
            <div className={styles.row}>
              <dt>PRINT</dt>
              <dd className={styles.print}>{groups(proof.fingerprint)}</dd>
            </div>
          </dl>

          <Perforation />

          <div className={styles.stub}>
            <Barcode hex={proof.fingerprint} />
            <div className={styles.actions}>
              <button ref={toBackRef} type="button" className={styles.flipButton} onClick={() => flip(true)}>
                <span>Captured page</span>
                <span className={styles.flipDisc}>
                  <Icon name="flip" size={14} />
                </span>
              </button>
              <a
                className={styles.posting}
                href={url}
                onClick={(event) => {
                  event.preventDefault();
                  void openUrl(url).catch(() => {});
                }}
              >
                Open posting
                <Icon name="arrowUpRight" size={13} />
              </a>
            </div>
          </div>
        </section>

        {/* Back: the captured confirmation page */}
        <section className={cx(styles.face, styles.back)} inert={!flipped} aria-label="Captured page">
          <figure className={styles.browser}>
            <div className={styles.chrome} aria-hidden="true">
              <span className={styles.dots}>
                <i />
                <i />
                <i />
              </span>
              <span className={styles.address}>
                <Icon name="lock" size={11} />
                <span className={styles.addressHost}>{proof.host}</span>
              </span>
            </div>
            <div className={styles.site}>
              <div className={styles.siteBar} aria-hidden="true">
                <span className={styles.siteLogo}>
                  <i />
                  <b />
                </span>
                <span className={styles.siteNav}>
                  <b />
                  <b />
                  <b />
                </span>
              </div>
              <div className={styles.confirm}>
                <span className={styles.confirmCheck} aria-hidden="true">
                  <Icon name="check" size={22} />
                </span>
                <p className={styles.headline}>{proof.headline}</p>
                <span className={styles.skel} style={{ width: "58%" }} aria-hidden="true" />
                <span className={styles.skel} style={{ width: "40%" }} aria-hidden="true" />
                <span className={styles.skelButton} aria-hidden="true" />
              </div>
            </div>
          </figure>
          <div className={styles.backFoot}>
            <p className={styles.caption}>CAPTURED {clockSeconds(proof.submittedAt)}</p>
            <button ref={toFrontRef} type="button" className={styles.receiptButton} onClick={() => flip(false)}>
              <Icon name="flip" size={14} />
              <span>Receipt</span>
            </button>
          </div>
        </section>
      </div>
    </div>
  );
}

/* ------------------------------------------------------------------ */
/* Not submitted yet / stopped                                        */
/* ------------------------------------------------------------------ */

function Awaiting({ state, reason }: { state: "waiting" | "stopped" | "uncertain"; reason?: string }) {
  const stopped = state === "stopped";
  return (
    <div className={styles.awaiting} data-stopped={stopped || undefined} data-uncertain={state === "uncertain" || undefined}>
      <div className={styles.waitMark} aria-hidden="true">
        <svg viewBox="0 0 132 132" className={styles.waitRing}>
          <g className={styles.waitSpin}>
            <circle cx="66" cy="66" r="62" pathLength={100} />
            <circle cx="66" cy="66" r="44" pathLength={100} />
          </g>
        </svg>
        <span className={styles.waitGlyph}>
          {stopped ? (
            <Icon name="cross" size={22} />
          ) : state === "uncertain" ? (
            <svg width="22" height="22" viewBox="0 0 12 12" fill="none" stroke="currentColor" strokeWidth="1.3" strokeLinecap="round" strokeLinejoin="round">
              <path d="M4.4 4.4a1.7 1.7 0 1 1 2.4 1.55c-.5.25-.8.6-.8 1.15v.4M6 8.95v.05" />
            </svg>
          ) : (
            <Dart size={30} />
          )}
        </span>
      </div>

      <SheetHead label="PROOF OF SUBMISSION" />

      <div className={styles.waitCopy}>
        <p className={styles.display}>{stopped ? "Not submitted." : state === "uncertain" ? "Not confirmed." : "Proof lands here."}</p>
        {stopped && reason && <p className={styles.reason}>{reason}</p>}
        {state === "uncertain" && <p className={styles.reason}>Check the site, then say.</p>}
      </div>

      <dl className={cx(styles.list, styles.ghostList)} aria-hidden="true">
        {["SENT", "TO", "PACKET", "PRINT"].map((label) => (
          <div key={label} className={styles.row}>
            <dt>{label}</dt>
            <dd>
              <span className={styles.leader} />
            </dd>
          </div>
        ))}
      </dl>

      <Perforation />
      <div className={cx(styles.stub, styles.ghostStub)} aria-hidden="true">
        <span className={styles.ghostCode} />
      </div>
    </div>
  );
}

/* ------------------------------------------------------------------ */
/* Pieces                                                             */
/* ------------------------------------------------------------------ */

function CopyButton({ value }: { value: string }) {
  const [copied, setCopied] = useState(false);
  const timer = useRef({ id: 0 });

  useEffect(() => {
    const t = timer.current;
    return () => window.clearTimeout(t.id);
  }, []);

  const confirm = () => {
    setCopied(true);
    window.clearTimeout(timer.current.id);
    timer.current.id = window.setTimeout(() => setCopied(false), 1600);
  };

  const fallback = () => {
    try {
      const area = document.createElement("textarea");
      area.value = value;
      area.setAttribute("readonly", "");
      area.style.position = "fixed";
      area.style.opacity = "0";
      document.body.appendChild(area);
      area.select();
      const ok = document.execCommand("copy");
      area.remove();
      if (ok) confirm();
    } catch {
      /* silent */
    }
  };

  const copy = () => {
    try {
      if (navigator.clipboard?.writeText) {
        navigator.clipboard.writeText(value).then(confirm, fallback);
        return;
      }
    } catch {
      /* fall through */
    }
    fallback();
  };

  return (
    <>
      <button
        type="button"
        className={styles.copy}
        data-copied={copied || undefined}
        onClick={copy}
        aria-label="Copy confirmation ID"
      >
        <span className={styles.copyIcons}>
          <Icon name="copy" size={15} className={styles.copyIcon} />
          <Icon name="check" size={15} className={styles.checkIcon} />
        </span>
        <span className={styles.copyLabel} aria-hidden="true">
          Copied
        </span>
      </button>
      <span className="sr-only" role="status">
        {copied ? "Copied" : ""}
      </span>
    </>
  );
}

function Perforation() {
  return (
    <div className={styles.perf} aria-hidden="true">
      <span className={styles.notch} data-side="left" />
      <span className={styles.perfLine} />
      <span className={styles.notch} data-side="right" />
    </div>
  );
}

/** Deterministic bars from the fingerprint's hex digits. */
function barsOf(hex: string) {
  const bars: { x: number; w: number }[] = [];
  let x = 0;
  const put = (w: number, gap: number) => {
    bars.push({ x, w });
    x += w + gap;
  };
  put(1, 1);
  put(1, 2);
  for (const ch of hex) {
    const d = Number.parseInt(ch, 16) || 0;
    put(1 + (d & 3), 1 + ((d >> 3) & 1));
    put(0.8 + ((d >> 2) & 3) * 0.7, 1.6 + ((d >> 1) & 1) * 0.8);
  }
  put(1, 1);
  put(1, 0);
  return { bars, width: x };
}

function Barcode({ hex }: { hex: string }) {
  const { bars, width } = barsOf(hex);
  return (
    <div className={styles.code} aria-hidden="true">
      <svg
        className={styles.codeBars}
        viewBox={`0 0 ${width} 10`}
        preserveAspectRatio="none"
        shapeRendering="crispEdges"
      >
        {bars.map((b, i) => (
          <rect key={i} x={b.x} y="0" width={b.w} height="10" />
        ))}
      </svg>
      <span className={styles.codeText}>{hex}</span>
    </div>
  );
}

function groups(hex: string) {
  return hex.match(/.{1,4}/g)?.join(" ") ?? hex;
}

const RING_TEXT = "SUBMITTED · NOSTAVIO · SUBMITTED · NOSTAVIO · ";

function Postmark({ iso }: { iso: string }) {
  const uid = useId().replace(/[^a-zA-Z0-9_-]/g, "");
  const pathId = `pm-path-${uid}`;
  const inkId = `pm-ink-${uid}`;
  const r = 46.5;
  const { year, date, month } = dateParts(iso);
  return (
    <svg viewBox="0 0 132 132" className={styles.postmark} focusable="false">
      <defs>
        <path id={pathId} d={`M ${66 - r} 66 a ${r} ${r} 0 1 1 ${2 * r} 0 a ${r} ${r} 0 1 1 ${-2 * r} 0`} />
        <filter id={inkId} x="-5%" y="-5%" width="110%" height="110%">
          <feTurbulence type="fractalNoise" baseFrequency="0.95" numOctaves="2" seed="7" result="grain" />
          <feColorMatrix
            in="grain"
            type="matrix"
            values="0 0 0 0 0  0 0 0 0 0  0 0 0 0 0  0 0 0 -1 1.42"
            result="speck"
          />
          <feComposite in="SourceGraphic" in2="speck" operator="in" result="inked" />
          <feTurbulence type="fractalNoise" baseFrequency="0.06" numOctaves="1" seed="3" result="warp" />
          <feDisplacementMap in="inked" in2="warp" scale="1.6" />
        </filter>
      </defs>
      <g filter={`url(#${inkId})`} transform="rotate(-11 66 66)">
        <g fill="none" stroke="currentColor">
          <circle cx="66" cy="66" r="62" strokeWidth="2.8" />
          <circle cx="66" cy="66" r="58.2" strokeWidth="1" />
          <circle cx="66" cy="66" r="40" strokeWidth="1.6" />
          <path d="M46 81h40" strokeWidth="1" />
        </g>
        <text className={styles.pmRing} fill="currentColor">
          <textPath href={`#${pathId}`} textLength={2 * Math.PI * r - 2} lengthAdjust="spacing">
            {RING_TEXT}
          </textPath>
        </text>
        <text x="66" y="45.5" textAnchor="middle" className={styles.pmYear} fill="currentColor">
          {year}
        </text>
        <text x="66" y="76" textAnchor="middle" className={styles.pmDay} fill="currentColor">
          {date}
        </text>
        <text x="66" y="92" textAnchor="middle" className={styles.pmMonth} fill="currentColor">
          {month}
        </text>
      </g>
    </svg>
  );
}
