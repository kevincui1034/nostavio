// Shared primitives (forked from the website's flightdeck/parts.tsx, plus the window's
// additions). Stateless and render-pure. Shared file: other areas may add, not change.

import type { ButtonHTMLAttributes, CSSProperties, ReactNode } from "react";
import type { StageId, Status } from "../deck/model";
import styles from "./parts.module.css";

/* ------------------------------------------------------------------ */
/* Words (copy deck)                                                  */
/* ------------------------------------------------------------------ */

export const STATUS_LABEL: Record<Status, string> = {
  queued: "Queued",
  flying: "In flight",
  "needs-you": "Needs you",
  submitted: "Sent",
  stopped: "Stopped",
};

/** `Uncertain` on the host. */
export const CHECK_LABEL = "Check it";

export const STAGE_LABEL: Record<StageId, string> = {
  read: "Read",
  tailor: "Tailor",
  fill: "Fill",
  submit: "Submit",
};

/** Joins class names, skipping falsy ones. */
export function cx(...names: (string | false | null | undefined)[]): string {
  return names.filter(Boolean).join(" ");
}

/* ------------------------------------------------------------------ */
/* Icon                                                               */
/* ------------------------------------------------------------------ */

export type IconName =
  | "arrow"
  | "arrowUpRight"
  | "check"
  | "cross"
  | "plus"
  | "copy"
  | "chevron"
  | "rotate"
  | "flip"
  | "lock"
  | "terminal"
  | "device"
  | "file";

const ICONS: Record<IconName, ReactNode> = {
  arrow: <path d="M2.5 8h10.5M9 3.75 13.25 8 9 12.25" />,
  arrowUpRight: <path d="M4.5 11.5 11.5 4.5M5.75 4.5h5.75v5.75" />,
  check: <path d="M3.25 8.4 6.5 11.5l6.25-7" />,
  cross: <path d="M4.25 4.25l7.5 7.5M11.75 4.25l-7.5 7.5" />,
  plus: <path d="M8 3v10M3 8h10" />,
  copy: (
    <>
      <rect x="5.5" y="5.5" width="8" height="8" rx="1.75" />
      <path d="M10.5 5.5V4a1.5 1.5 0 0 0-1.5-1.5H4A1.5 1.5 0 0 0 2.5 4v5A1.5 1.5 0 0 0 4 10.5h1.5" />
    </>
  ),
  chevron: <path d="M4 6.25 8 10.25l4-4" />,
  rotate: <path d="M13 8a5 5 0 1 1-1.47-3.54M13.25 2.75v3h-3" />,
  flip: <path d="M2.5 5.5h10.5l-2.5-2.5M13.5 10.5H3l2.5 2.5" />,
  lock: (
    <>
      <rect x="3.25" y="7" width="9.5" height="6.75" rx="1.75" />
      <path d="M5.5 7V5a2.5 2.5 0 0 1 5 0v2" />
    </>
  ),
  terminal: (
    <>
      <rect x="1.75" y="2.75" width="12.5" height="10.5" rx="2" />
      <path d="M4.5 6.25 6.5 8l-2 1.75M8 10h3" />
    </>
  ),
  device: (
    <>
      <rect x="4.25" y="1.75" width="7.5" height="12.5" rx="1.75" />
      <path d="M7 12h2" />
    </>
  ),
  file: (
    <>
      <path d="M9 1.75H4.25a1.5 1.5 0 0 0-1.5 1.5v9.5a1.5 1.5 0 0 0 1.5 1.5h7.5a1.5 1.5 0 0 0 1.5-1.5V6L9 1.75Z" />
      <path d="M9 1.75V6h4.25" />
    </>
  ),
};

export function Icon({ name, size = 16, className }: { name: IconName; size?: number; className?: string }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 16 16"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.5"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      focusable="false"
      className={className}
    >
      {ICONS[name]}
    </svg>
  );
}

/* ------------------------------------------------------------------ */
/* StatusChip                                                         */
/* ------------------------------------------------------------------ */

export function StatusChip({ status, check = false, className }: { status: Status; check?: boolean; className?: string }) {
  return (
    <span className={cx(styles.chip, className)} data-status={status} data-check={check || undefined}>
      <ChipGlyph status={status} check={check} />
      <span>{check ? CHECK_LABEL : STATUS_LABEL[status]}</span>
    </span>
  );
}

function ChipGlyph({ status, check }: { status: Status; check: boolean }) {
  if (status === "flying") return <span className={styles.chipDot} aria-hidden="true" />;
  if (status === "queued") return <span className={styles.chipRing} aria-hidden="true" />;
  const d = check
    ? "M4.4 4.4a1.7 1.7 0 1 1 2.4 1.55c-.5.25-.8.6-.8 1.15v.4M6 8.95v.05"
    : status === "needs-you"
      ? "M6 2.75v3.6M6 8.9v.05"
      : status === "submitted"
        ? "M2.6 6.2 4.9 8.4 9.4 3.6"
        : "M3.4 3.4l5.2 5.2M8.6 3.4 3.4 8.6";
  return (
    <svg
      className={styles.chipGlyph}
      width="12"
      height="12"
      viewBox="0 0 12 12"
      fill="none"
      stroke="currentColor"
      strokeWidth={status === "needs-you" ? 1.9 : 1.6}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      focusable="false"
    >
      <path d={d} />
    </svg>
  );
}

/* ------------------------------------------------------------------ */
/* ProgressGlyph                                                      */
/* ------------------------------------------------------------------ */

export function ProgressGlyph({
  status,
  progress,
  check = false,
  size = 26,
  className,
}: {
  status: Status;
  progress: number;
  check?: boolean;
  size?: number;
  className?: string;
}) {
  const p = Math.max(0, Math.min(1, progress));
  const svg = (
    <svg
      className={cx(styles.glyph, className)}
      data-status={status}
      width={size}
      height={size}
      viewBox="0 0 26 26"
      fill="none"
      aria-hidden="true"
      focusable="false"
    >
      {status === "queued" && <circle className={styles.glyphQueued} cx="13" cy="13" r="10.5" />}
      {status === "flying" && (
        <>
          <circle className={styles.glyphRing} cx="13" cy="13" r="11" />
          <circle
            className={styles.glyphArc}
            cx="13"
            cy="13"
            r="11"
            pathLength={100}
            strokeDasharray="100"
            style={{ strokeDashoffset: 100 - Math.max(3, p * 100) } as CSSProperties}
            transform="rotate(-90 13 13)"
          />
          <circle className={styles.glyphCore} cx="13" cy="13" r="2" />
        </>
      )}
      {status === "needs-you" && (
        <>
          <circle className={styles.glyphNeeds} cx="13" cy="13" r="10" />
          {check ? (
            <path
              className={styles.glyphMark}
              d="M10.6 10.4a2.4 2.4 0 1 1 3.4 2.2c-.7.35-1 .85-1 1.6v.3M13 17.3v.05"
              strokeLinejoin="round"
            />
          ) : (
            <path className={styles.glyphMark} d="M13 8.4v5.2M13 17.3v.05" />
          )}
        </>
      )}
      {status === "submitted" && (
        <>
          <circle className={styles.glyphDone} cx="13" cy="13" r="11" />
          <path className={styles.glyphCheck} d="M8.6 13.4l3 2.9 5.8-6.4" pathLength={1} />
        </>
      )}
      {status === "stopped" && (
        <>
          <circle className={styles.glyphStopped} cx="13" cy="13" r="10.5" />
          <path className={styles.glyphCross} d="M10.2 10.2l5.6 5.6M15.8 10.2l-5.6 5.6" />
        </>
      )}
    </svg>
  );
  if (status !== "needs-you") return svg;
  // The citron halo pulses behind the disc as an HTML ring, not an SVG circle: moved by the
  // ambient clock, an SVG shape is laid out and repainted (with the tag or row around it) every
  // tick; an HTML one is only re-composited.
  return (
    <span className={styles.glyphBox} style={{ width: size, height: size }} aria-hidden="true">
      <span className={styles.glyphHalo} />
      {svg}
    </span>
  );
}

/* ------------------------------------------------------------------ */
/* Dart — the flat paper plane icon                                   */
/* ------------------------------------------------------------------ */

/** Nose up-right like the hero. Recolour the keel with `--dart-keel`. */
export function Dart({ size = 24, className }: { size?: number; className?: string }) {
  return (
    <svg
      className={cx(styles.dart, className)}
      width={size}
      height={size}
      viewBox="-8 -48 252 252"
      fill="none"
      aria-hidden="true"
      focusable="false"
    >
      <path d="M236 6 L30 102 L98 150 Z" className={styles.dartFar} />
      <path d="M236 6 L30 102 L84 122 Z" className={styles.dartKeel} />
      <path d="M236 6 L0 44 L30 102 Z" className={styles.dartTop} />
      <path d="M236 6 L30 102" className={styles.dartFold} />
    </svg>
  );
}

/* ------------------------------------------------------------------ */
/* The compass mark (website brand.tsx `OnwardMark`)                  */
/* ------------------------------------------------------------------ */

/** A fine ring with a two-tone needle pointing onward. `needleStyle` turns the needle. */
export function CompassMark({
  size = 22,
  className,
  needleStyle,
}: {
  size?: number;
  className?: string;
  needleStyle?: CSSProperties;
}) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" aria-hidden="true" className={className}>
      <circle cx="12" cy="12" r="10.75" stroke="currentColor" strokeWidth="1.1" />
      <g stroke="currentColor" strokeWidth="1" strokeLinecap="round" opacity="0.55">
        <path d="M12 1.6v1.6M12 20.8v1.6M1.6 12h1.6M20.8 12h1.6" />
      </g>
      <g style={{ transformOrigin: "12px 12px", transformBox: "view-box", ...needleStyle }}>
        <path d="M12 12 L17.6 6.4 L13.3 13.3 Z" fill="var(--cobalt)" />
        <path d="M12 12 L6.4 17.6 L10.7 10.7 Z" fill="currentColor" opacity="0.85" />
        <path d="M12 12 L17.6 6.4 L10.7 10.7 Z" fill="currentColor" />
      </g>
      <circle cx="12" cy="12" r="1.05" fill="var(--ivory)" stroke="currentColor" strokeWidth="0.6" />
    </svg>
  );
}

/* ------------------------------------------------------------------ */
/* Ink pill, eyebrow, FIG., glass, tag                                */
/* ------------------------------------------------------------------ */

/** The hero's ink pill with the cobalt circle arrow (rotates −45° on hover). */
export function InkPill({
  children,
  icon = "arrow",
  className,
  ...rest
}: ButtonHTMLAttributes<HTMLButtonElement> & { icon?: IconName }) {
  return (
    <button type="button" {...rest} className={cx(styles.pill, className)}>
      <span>{children}</span>
      <span className={styles.pillArrow} aria-hidden="true">
        <Icon name={icon} size={14} />
      </span>
    </button>
  );
}

/** Mono caps eyebrow. */
export function Eyebrow({ children, className }: { children: ReactNode; className?: string }) {
  return <p className={cx(styles.eyebrow, className)}>{children}</p>;
}

/** `FIG. 04` / `THE FILE` with the 150px hairline. Decorative. */
export function Fig({ n, label, className }: { n: string; label: string; className?: string }) {
  return (
    <p className={cx(styles.fig, className)} aria-hidden="true">
      <span>FIG. {n}</span>
      <span className={styles.figSub}>{label}</span>
      <span className={styles.figRule} />
    </p>
  );
}

/** The glass card (hero `.card`). */
export function Glass({ children, className, as: As = "div" }: { children: ReactNode; className?: string; as?: "div" | "section" | "aside" }) {
  return <As className={cx(styles.glass, className)}>{children}</As>;
}

/**
 * `ON THAT PC ONLY`: on another PC, an action the host refuses for a paired device (import, a
 * template file, local folders, pairing, revoking, Chrome set-up, the website token). The
 * control stays, disabled, with this beside it.
 */
export function ThatPcOnly({ className }: { className?: string }) {
  return <Tag className={cx(styles.thatPc, className)}>ON THAT PC ONLY</Tag>;
}

/** A long call in progress: a spinning arc and `SCANNING 4s` (from `useLong(task).seconds`). */
export function LongCall({ word, seconds, className }: { word: string; seconds: number | null; className?: string }) {
  return (
    <span className={cx(styles.long, className)} role="status">
      <svg className={styles.longSpin} width="12" height="12" viewBox="0 0 12 12" fill="none" aria-hidden="true" focusable="false">
        <circle cx="6" cy="6" r="4.75" stroke="currentColor" strokeOpacity="0.22" strokeWidth="1.5" />
        <path d="M6 1.25a4.75 4.75 0 0 1 4.75 4.75" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" />
      </svg>
      {word} {seconds ?? 0}s
    </span>
  );
}

/**
 * The save mark every view shows after a change that saves at once: `✓ SAVED` (cobalt wash),
 * or `NOT SAVED` (citron) when the old value came back. Lasts `SAVED_MS` / `FAILED_MS`
 * (theme/marks.ts); the caller clears it.
 */
export function SaveMark({ state, className }: { state: "saved" | "failed"; className?: string }) {
  return state === "saved" ? (
    <span className={cx(styles.saveMark, className)} data-state="saved">
      <Icon name="check" size={12} />
      SAVED
    </span>
  ) : (
    <span className={cx(styles.saveMark, className)} data-state="failed">
      NOT SAVED
    </span>
  );
}

/** Small mono caps tag. `added`: the citron ring of keywords added from the posting. */
export function Tag({
  children,
  tone = "plain",
  className,
}: {
  children: ReactNode;
  tone?: "plain" | "cobalt" | "citron" | "ink" | "added";
  className?: string;
}) {
  return (
    <span className={cx(styles.tag, className)} data-tone={tone}>
      {children}
    </span>
  );
}
