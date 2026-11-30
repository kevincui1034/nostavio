// ResumeSheet (the website's Changes sheet, grown up). Owned by area 2 (Dossier).
//
// Header `RESUME`, the upright serif count `15/21`, a chip for the rung of the ladder that made
// it (REUSED, ASSEMBLED, GAPS FILLED, REWRITTEN) and a second one: NOTHING INVENTED, or `4 ADDED`
// in a citron ring when posting keywords were added to the skills. MISSING and ADDED FROM
// POSTING chips above the page (a keyword is never in both). Round 4 correction: when the host
// filled the page with every confirmed bullet and still had room, one quiet line under the count,
// `SHORT OF MATERIAL · ADD OR CONFIRM BULLETS IN THE BANK`, links to the Bank's WORK sheet.
// Round 5: under it, when confirmed bullets were held back for naming unconfirmed skills,
// `CONFIRM 3 SKILLS TO UNLOCK 4 BULLETS` links to the Skills sheet (resume-unlock.ts).
//
// The page is the website's wipe: two full layers stacked in one cell. Original is the whole bank
// (host/resume-diff.ts `originalDoc`), every row it holds; Tailored is this application's version
// with the keyword overlay applied, drawn like the PDF: each run of rows the version left out is
// one thin marker row (`3 NOT ASKED FOR`, resume-diff.ts `foldForPage`), never blank space. The
// markers share the Tailored layer's rows (subgrid), so they sit on what they explain. The handle
// (`role="slider"`) splits them: left Original, right Tailored; the first time the sheet comes to
// the front it sweeps from 92% to 10%. Numbered markers in the gutter explain each difference
// (WAS / WHY; a folded run lists what it left out), one note at a time. While dragging or
// sweeping, `--wipe` is written to the DOM directly; React state holds only the committed value.

import {
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type KeyboardEvent,
  type PointerEvent,
  type ReactNode,
} from "react";
import { approveVersion, openResumePdf } from "../../host/actions";
import { boldSegments, diffResume, foldForPage, originalDoc, withOverlay, type EntryHead, type TailoredRow } from "../../host/resume-diff";
import { useBank } from "../../host/store";
import { hrefOf, navigate } from "../../shell/router";
import { InkPill, Tag, cx } from "../../theme/parts";
import type { SheetProps } from "../contracts";
import { failLine } from "../needs/drafts";
import { STEP_WORD } from "../needs/needs";
import { SheetHead, prefersReducedMotion } from "./sheet-parts";
import { fillOf, unlockLine } from "./resume-unlock";
import styles from "./resume.module.css";

const HEAD_ROWS = 2; // name, contact
const START = 92;
const REST = 10;
const SWEEP_MS = 1100;
const SWEEP_DELAY = 520; // let the sheet arrive at the front first

type Side = "o" | "t";

const clamp = (v: number) => Math.min(100, Math.max(0, v));
const easeInOut = (t: number) => (t < 0.5 ? 4 * t * t * t : 1 - (-2 * t + 2) ** 3 / 2);
const lower = (s: string) => s.trim().toLowerCase();

/** From here on the Original covers the gutter: its markers (for the Tailored page) step aside. */
const MARKS_OUT = 24;

function paint(page: HTMLElement | null, grip: HTMLElement | null, value: number) {
  page?.style.setProperty("--wipe", value.toFixed(2));
  page?.toggleAttribute("data-original", value >= MARKS_OUT);
  grip?.setAttribute("aria-valuenow", String(Math.round(value)));
}

export function ResumeSheet({ app, active }: SheetProps) {
  const uid = useId();
  const bankState = useBank();
  const bank = bankState.status === "ready" ? bankState.value : null;
  const r = app.resume;
  const version = bank?.versions.find((v) => v.id === r.versionId) ?? null;
  const unlock = unlockLine(fillOf(version?.checks), bank?.view.skills.filter((s) => !s.confirmed).length ?? 0);
  const keywords = app.source.coverage?.covered;

  // The two documents and their rows (pure; recomputed only when their inputs change).
  const model = useMemo(() => {
    const original = bank ? originalDoc(bank.view) : null;
    const tailored = r.doc ? withOverlay(r.doc, r.added, bank?.view.skills ?? []) : null;
    if (original && tailored) {
      const page = foldForPage(diffResume(original, tailored, { added: r.added, keywords: keywords ?? [] }));
      return { wipe: true, name: tailored.name, contact: tailored.contact, oName: original.name, oContact: original.contact, page };
    }
    const only = tailored ?? original;
    if (!only) return null;
    return { wipe: false, name: only.name, contact: only.contact, oName: only.name, oContact: only.contact, page: foldForPage(diffResume(only, only)) };
  }, [bank, r.doc, r.added, keywords]);

  const tailoredNow = !!r.doc;
  const hasWipe = !!model?.wipe;

  const [wipe, setWipe] = useState(START);
  const [openKey, setOpenKey] = useState<string | null>(null);
  const shown = active ? openKey : null;

  const rootRef = useRef<HTMLDivElement>(null);
  const pageRef = useRef<HTMLDivElement>(null);
  const gripRef = useRef<HTMLDivElement>(null);
  const live = useRef({
    value: START,
    swept: false,
    timer: 0,
    raf: 0,
    drag: null as null | { left: number; width: number; offset: number },
  });

  /* ---- first activation: the tailoring "applies" (92% → 10%) ---- */
  useEffect(() => {
    if (!active || !hasWipe) return;
    const l = live.current;
    if (l.swept) return;
    l.swept = true;
    const page = pageRef.current;
    const grip = gripRef.current;
    const set = (v: number) => {
      l.value = v;
      paint(page, grip, v);
    };
    const reduced = prefersReducedMotion();
    const from = l.value;
    let t0 = 0;
    const step = (t: number) => {
      if (!t0) t0 = t;
      const p = reduced ? 1 : Math.min(1, (t - t0) / SWEEP_MS);
      set(from + (REST - from) * easeInOut(p));
      if (p < 1) {
        l.raf = requestAnimationFrame(step);
      } else {
        l.raf = 0;
        page?.removeAttribute("data-live");
        setWipe(REST);
      }
    };
    l.timer = window.setTimeout(
      () => {
        l.timer = 0;
        page?.setAttribute("data-live", "");
        l.raf = requestAnimationFrame(step);
      },
      reduced ? 0 : SWEEP_DELAY,
    );

    return () => {
      const midway = l.timer !== 0 || l.raf !== 0;
      window.clearTimeout(l.timer);
      cancelAnimationFrame(l.raf);
      l.timer = 0;
      l.raf = 0;
      page?.removeAttribute("data-live");
      if (midway) l.swept = false; // replay next time it comes to the front
    };
  }, [active, hasWipe]);

  /* ---- an open note closes on Escape or a click elsewhere ---- */
  useEffect(() => {
    if (!shown) return;
    const onKey = (event: globalThis.KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented) return;
      event.preventDefault();
      setOpenKey(null);
      rootRef.current?.querySelector<HTMLElement>(`[data-change-mark="${CSS.escape(shown)}"]`)?.focus();
    };
    const onDown = (event: globalThis.PointerEvent) => {
      const target = event.target as Element | null;
      if (target?.closest?.("[data-change-note], [data-change-mark]")) return;
      setOpenKey(null);
    };
    document.addEventListener("keydown", onKey, true);
    document.addEventListener("pointerdown", onDown, true);
    return () => {
      document.removeEventListener("keydown", onKey, true);
      document.removeEventListener("pointerdown", onDown, true);
    };
  }, [shown]);

  /* ---- handle ---- */
  const stopSweep = () => {
    const l = live.current;
    window.clearTimeout(l.timer);
    cancelAnimationFrame(l.raf);
    l.timer = 0;
    l.raf = 0;
    l.swept = true;
  };

  const onPointerDown = (event: PointerEvent<HTMLDivElement>) => {
    if (event.pointerType === "mouse" && event.button !== 0) return;
    const page = pageRef.current;
    if (!page) return;
    stopSweep();
    const rect = page.getBoundingClientRect();
    const l = live.current;
    const lineX = rect.left + (l.value / 100) * rect.width;
    l.drag = { left: rect.left, width: rect.width, offset: event.clientX - lineX };
    event.currentTarget.setPointerCapture(event.pointerId);
    page.setAttribute("data-live", "");
  };

  const onPointerMove = (event: PointerEvent<HTMLDivElement>) => {
    const l = live.current;
    if (!l.drag) return;
    const { left, width, offset } = l.drag;
    l.value = clamp(((event.clientX - offset - left) / width) * 100);
    paint(pageRef.current, gripRef.current, l.value);
  };

  const onPointerUp = (event: PointerEvent<HTMLDivElement>) => {
    const l = live.current;
    if (!l.drag) return;
    l.drag = null;
    if (event.currentTarget.hasPointerCapture(event.pointerId)) {
      event.currentTarget.releasePointerCapture(event.pointerId);
    }
    pageRef.current?.removeAttribute("data-live");
    setWipe(l.value);
  };

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const l = live.current;
    let v = l.value;
    switch (event.key) {
      case "ArrowLeft":
      case "ArrowDown":
        v -= 5;
        break;
      case "ArrowRight":
      case "ArrowUp":
        v += 5;
        break;
      case "Home":
        v = 0;
        break;
      case "End":
        v = 100;
        break;
      default:
        return;
    }
    event.preventDefault();
    stopSweep();
    pageRef.current?.removeAttribute("data-live");
    l.value = clamp(Math.round(v));
    paint(pageRef.current, gripRef.current, l.value);
    setWipe(l.value);
  };

  /* ---- chips ---- */
  const added = r.added;
  const addedSet = new Set(added.map(lower));
  const missing = r.missing.filter((k) => !addedSet.has(lower(k)));
  const diffs = model?.page.differences.length ?? 0;

  return (
    <div ref={rootRef} className={styles.root}>
      <SheetHead
        label="RESUME"
        count={
          r.total > 0 ? (
            <span className={styles.count} aria-label={`${r.covered} of ${r.total} keywords`}>
              {r.covered}
              <span className={styles.countOf}>/{r.total}</span>
            </span>
          ) : undefined
        }
      >
        <span className={styles.chips}>
          {version?.stale && <Tag tone="ink">STALE</Tag>}
          {r.step && tailoredNow ? <Tag tone="cobalt">{STEP_WORD[r.step]}</Tag> : !tailoredNow && <Tag>NOT TAILORED YET</Tag>}
          {tailoredNow && (added.length > 0 ? <Tag tone="added">{added.length} ADDED</Tag> : <Tag>NOTHING INVENTED</Tag>)}
        </span>
      </SheetHead>

      {r.shortOfMaterial && (
        <a
          className={styles.short}
          href={hrefOf({ view: "bank", sheet: "work" })}
          onClick={(event) => {
            event.preventDefault();
            navigate({ view: "bank", sheet: "work" });
          }}
        >
          SHORT OF MATERIAL · ADD OR CONFIRM BULLETS IN THE BANK
          <span aria-hidden="true"> →</span>
        </a>
      )}
      {unlock && (
        <a
          className={cx(styles.short, r.shortOfMaterial && styles.unlockAfter)}
          href={hrefOf({ view: "bank", sheet: "skills" })}
          onClick={(event) => {
            event.preventDefault();
            navigate({ view: "bank", sheet: "skills" });
          }}
        >
          {unlock}
          <span aria-hidden="true"> →</span>
        </a>
      )}

      {(missing.length > 0 || added.length > 0) && (
        <div className={styles.keywords}>
          {missing.length > 0 && (
            <KeywordRow label="MISSING">
              {missing.map((k) => (
                <li key={k} className={styles.missing}>
                  {k}
                </li>
              ))}
            </KeywordRow>
          )}
          {added.length > 0 && (
            <KeywordRow label="ADDED FROM POSTING">
              {added.map((k) => (
                <li key={k} className={styles.added}>
                  {k}
                </li>
              ))}
            </KeywordRow>
          )}
        </div>
      )}

      {model ? (
        <div
          ref={pageRef}
          className={styles.page}
          data-wipe={hasWipe || undefined}
          data-original={(hasWipe && wipe >= MARKS_OUT) || undefined}
          style={{ "--wipe": wipe } as CSSProperties}>
          {hasWipe && <Layer side="o" name={model.oName} contact={model.oContact} rows={model.page.original} changed={model.page.changed} />}

          <div className={styles.tgrid} style={{ gridTemplateRows: `repeat(${HEAD_ROWS + model.page.tailored.length}, auto) 1fr` }}>
            <Layer side="t" name={model.name} contact={model.contact} rows={model.page.tailored} plain={!hasWipe} />

            {hasWipe && (
              <div className={styles.marks}>
                {model.page.tailored.map((row, i) => {
                  const d = row.diff;
                  if (!d) return null;
                  const open = shown === d.key;
                  const noteId = `${uid}-note-${d.n}`;
                  const what = d.items ? `${d.items.length} not asked for` : d.why.join(", ");
                  return (
                    <div key={row.key} className={styles.markCell} data-kind={kindOf(row)} style={{ gridRow: HEAD_ROWS + i + 1 }}>
                      <button
                        type="button"
                        className={styles.marker}
                        data-change-mark={d.key}
                        aria-expanded={open}
                        aria-controls={open ? noteId : undefined}
                        aria-label={`Difference ${d.n}: ${what}`}
                        onClick={() => setOpenKey(open ? null : d.key)}
                      >
                        {d.n}
                      </button>
                      {open && (
                        <div id={noteId} className={styles.note} data-change-note="" role="group" aria-label={`Difference ${d.n}`}>
                          {d.items ? (
                            <>
                              <p className={styles.noteLabel}>WAS</p>
                              <ul className={styles.wasList}>
                                {d.items.map((item, k) => (
                                  <li key={k} className={styles.was}>
                                    <s>{item}</s>
                                  </li>
                                ))}
                              </ul>
                            </>
                          ) : (
                            d.was !== null && (
                              <>
                                <p className={styles.noteLabel}>WAS</p>
                                <p className={styles.was}>
                                  <s>{d.was.replace(/\*\*/g, "")}</s>
                                </p>
                              </>
                            )
                          )}
                          <p className={styles.noteLabel}>WHY</p>
                          <div className={styles.why}>
                            {d.why.map((w) => (
                              <p key={w}>{w}</p>
                            ))}
                          </div>
                        </div>
                      )}
                    </div>
                  );
                })}
              </div>
            )}
          </div>

          {hasWipe && (
            <div className={styles.wipe}>
              <div
                ref={gripRef}
                className={styles.grip}
                role="slider"
                tabIndex={0}
                aria-label="Original or tailored"
                aria-orientation="horizontal"
                aria-valuemin={0}
                aria-valuemax={100}
                aria-valuenow={Math.round(wipe)}
                aria-valuetext={`${Math.round(wipe)}% original`}
                onPointerDown={onPointerDown}
                onPointerMove={onPointerMove}
                onPointerUp={onPointerUp}
                onPointerCancel={onPointerUp}
                onKeyDown={onKeyDown}
              >
                <span className={styles.knob} aria-hidden="true">
                  <svg width="16" height="10" viewBox="0 0 16 10" fill="currentColor">
                    <path d="M5 1.2 1 5l4 3.8z" />
                    <path d="M11 1.2 15 5l-4 3.8z" />
                  </svg>
                </span>
              </div>
            </div>
          )}
        </div>
      ) : (
        <p className={styles.empty}>NOT TAILORED YET</p>
      )}

      {tailoredNow && <Foot appId={app.id} versionId={r.versionId} awaiting={r.awaitingApproval} diffs={hasWipe ? diffs : 0} />}
    </div>
  );
}

function kindOf(row: TailoredRow): string {
  return row.kind === "section" ? "heading" : row.kind;
}

function KeywordRow({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className={styles.keywordRow}>
      <span className={styles.keywordLabel}>{label}</span>
      <ul className={styles.keywordList}>{children}</ul>
    </div>
  );
}

/* ------------------------------------------------------------------ */
/* Approve · Open PDF ↗                                               */
/* ------------------------------------------------------------------ */

function Foot({ appId, versionId, awaiting, diffs }: { appId: string; versionId: string | null; awaiting: boolean; diffs: number }) {
  const [pdf, setPdf] = useState<"idle" | "opening">("idle");
  const [approving, setApproving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const open = () => {
    if (pdf === "opening") return;
    setPdf("opening");
    setError(null);
    openResumePdf(appId).then(
      () => setPdf("idle"),
      () => {
        setPdf("idle");
        setError("PDF DID NOT OPEN");
      },
    );
  };

  const approve = () => {
    if (!versionId || approving) return;
    setApproving(true);
    setError(null);
    approveVersion(appId, versionId).then(
      () => setApproving(false),
      (e) => {
        setApproving(false);
        setError(failLine(e));
      },
    );
  };

  return (
    <div className={styles.foot}>
      <div className={styles.footRow}>
        <p className={styles.caption}>
          PREVIEW · PDF IS WHAT IS SENT
          {diffs > 0 && <span className={styles.captionCount}> · {diffs} MARKED</span>}
        </p>
        <div className={styles.footActions}>
          <button type="button" className={styles.pdf} aria-disabled={pdf === "opening" || undefined} onClick={open}>
            {pdf === "opening" ? <span className={styles.opening}>OPENING</span> : <>Open PDF ↗</>}
          </button>
          {awaiting && versionId && (
            <InkPill icon="check" aria-disabled={approving || undefined} onClick={approve}>
              Approve
            </InkPill>
          )}
        </div>
      </div>
      {error && (
        <p className={styles.error} role="alert">
          {error}
        </p>
      )}
    </div>
  );
}

/* ------------------------------------------------------------------ */
/* One full copy of the page                                          */
/* ------------------------------------------------------------------ */

function Layer({
  side,
  name,
  contact,
  rows,
  plain,
  changed,
}: {
  side: Side;
  name: string;
  contact: string[];
  rows: TailoredRow[];
  plain?: boolean;
  /** Original rows that differ (washed). The Tailored side washes the rows it marks. */
  changed?: Set<string>;
}) {
  return (
    <div
      className={cx(styles.layer, plain ? styles.plain : side === "t" ? styles.tailored : styles.original)}
      // The reader gets one copy: the tailored one (the original text is in each note's WAS).
      aria-hidden={side === "o" ? true : undefined}
    >
      {!plain && <span className={styles.corner}>{side === "o" ? "ORIGINAL" : "TAILORED"}</span>}
      <p className={styles.name}>{name}</p>
      <p className={styles.contact}>
        {contact.map((c, i) => (
          <span key={c}>
            {i > 0 && <span className={styles.sep}> · </span>}
            <span className={styles.contactItem}>{c}</span>
          </span>
        ))}
      </p>
      {rows.map((row) => (
        <Cell key={row.key} row={row} side={side} wash={!plain && (side === "o" ? !!changed?.has(row.key) : !!row.diff)} />
      ))}
    </div>
  );
}

function Cell({ row, side, wash }: { row: TailoredRow; side: Side; wash: boolean }) {
  const washClass = wash ? (side === "t" ? styles.washNew : styles.washOld) : undefined;
  switch (row.kind) {
    case "dropped":
      // A run the version left out: one thin row; its marker in the gutter lists them.
      return (
        <p className={styles.cell} data-kind="dropped">
          <span className={styles.dropped}>
            <span className={styles.droppedCount}>{row.items.length} NOT ASKED FOR</span>
          </span>
        </p>
      );
    case "section":
      return (
        <p className={cx(styles.cell, row[side] && styles.heading)} data-kind="heading">
          {row[side] && <span>{row.title}</span>}
        </p>
      );
    case "entry": {
      const e = row[side];
      return (
        <div className={styles.cell} data-kind="entry">
          {e && <Entry e={e} wash={washClass} />}
        </div>
      );
    }
    case "bullet": {
      const text = row[side];
      return (
        <p className={cx(styles.cell, text && styles.bullet)} data-kind="bullet">
          {text && (
            <span className={washClass}>
              {boldSegments(text).map((s, i) => (s.bold ? <b key={i}>{s.text}</b> : <span key={i}>{s.text}</span>))}
            </span>
          )}
        </p>
      );
    }
    case "skills": {
      const items = row[side];
      const added = new Set(side === "t" ? row.added.map(lower) : []);
      const reordered = wash && side === "t" && row.diff?.why.includes("Skills reordered");
      return (
        <p className={cx(styles.cell, items && styles.skills)} data-kind="skills">
          {items && (
            <>
              <b>{row.category}</b>
              {": "}
              {items.map((item, i) => (
                <span key={item}>
                  {added.has(lower(item)) ? (
                    <span className={styles.addedItem}>{item}</span>
                  ) : (
                    <span className={side === "o" ? washClass : reordered ? washClass : undefined}>{item}</span>
                  )}
                  {i < items.length - 1 ? ", " : ""}
                </span>
              ))}
            </>
          )}
        </p>
      );
    }
  }
}

function Entry({ e, wash }: { e: EntryHead; wash: string | undefined }) {
  return (
    <>
      <span className={styles.entryTop}>
        <b className={wash}>{e.heading}</b>
        {e.dates && <span className={styles.meta}>{e.dates}</span>}
      </span>
      {(e.sub || e.location) && (
        <span className={styles.entrySub}>
          <i>{e.sub}</i>
          {e.location && <span className={styles.meta}>{e.location}</span>}
        </span>
      )}
    </>
  );
}
