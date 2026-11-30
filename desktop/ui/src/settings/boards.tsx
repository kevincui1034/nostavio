// Settings › BOARDS (round 3, spec §6.5): the job boards the feed reads. A `Careers page link`
// field with a live preview as you type (`resolveBoard`, debounced): `GREENHOUSE · acme` with
// `Add`, `ALREADY ADDED`, or `NOT A BOARD WE READ` with the reason. Adding sweeps the board once
// (`ADDING 3s`), then its row appears. Each row: the company icon, the company and its web domain
// (editable on this PC only: `setCompanyDomain`), the system tag, open postings, the last sweep,
// a citron failure line while its sweeps fail, and `Remove` (asked once). The heading carries
// `24 BOARDS · 6,512 OPEN`.

import { useEffect, useId, useRef, useState, type FormEvent } from "react";
import { addBoard, removeBoard, resolveBoard, setCompanyDomain } from "../host/actions";
import type { BoardCandidate, BoardStatus } from "../host/gen";
import { useBoards, useConn } from "../host/store";
import { nowMs, useNow } from "../host/time";
import { asHostError } from "../host/transport";
import { CompanyIcon } from "../theme/company-icon";
import { useConfirmOnce } from "../theme/confirm";
import { Icon, LongCall, SaveMark, Tag, ThatPcOnly } from "../theme/parts";
import { PORTAL_WORD, boardKey, canAdd, cleanDomain, failingWords, previewOf, summaryOf, sweptWords } from "./boards.logic";
import styles from "./boards.module.css";

/** The resolver is asked this long after the last key. */
const DEBOUNCE_MS = 320;

const reasonOf = (e: unknown) => asHostError(e).message.replace(/\.$/, "");

export function BoardsSection() {
  const boards = useBoards();
  const { host } = useConn();
  const remote = host.kind === "remote";
  const now = useNow(60_000);
  const [fresh, setFresh] = useState<string | null>(null);
  const confirm = useConfirmOnce<string>();
  const list = boards.status === "ready" ? boards.value : [];

  return (
    <section className={styles.section} aria-labelledby="settings-boards">
      <div className={styles.head}>
        <h2 id="settings-boards" className={styles.heading}>
          BOARDS
        </h2>
        {boards.status === "ready" && list.length > 0 && <span className={styles.summary}>{summaryOf(list)}</span>}
      </div>

      <AddBoard onAdded={(key) => setFresh(key)} />

      {boards.status === "loading" && <p className={styles.note}>LOADING</p>}
      {boards.status === "failed" && (
        <p className={styles.failLine} role="alert">
          {boards.error}
        </p>
      )}
      {boards.status === "ready" && list.length === 0 && (
        <div className={styles.empty}>
          <p className={styles.emptyWord}>NO BOARDS YET</p>
          <p className={styles.emptyLine}>Paste a careers page link above.</p>
        </div>
      )}
      {list.length > 0 && (
        <ul className={styles.list} aria-label="Boards" data-row="board-list">
          {list.map((b) => (
            <BoardRow
              key={boardKey(b)}
              board={b}
              now={now}
              remote={remote}
              fresh={fresh === boardKey(b)}
              asking={confirm.asking === boardKey(b)}
              confirm={confirm}
            />
          ))}
        </ul>
      )}
      {remote && list.length > 0 && (
        <p className={styles.remoteNote}>
          <span>DOMAINS</span>
          <ThatPcOnly />
        </p>
      )}
    </section>
  );
}

/* ------------------------------------------------------------------ */
/* The link field and its live preview                                */
/* ------------------------------------------------------------------ */

type Answer = { text: string; candidate: BoardCandidate | null; error: string | null };

function AddBoard({ onAdded }: { onAdded: (key: string) => void }) {
  const id = useId();
  const [text, setText] = useState("");
  const [answer, setAnswer] = useState<Answer | null>(null);
  const [adding, setAdding] = useState<number | null>(null);
  const [error, setError] = useState<string | null>(null);
  const seq = useRef(0);
  const timer = useRef<number | undefined>(undefined);
  const now = useNow(1000, adding !== null);

  useEffect(() => () => window.clearTimeout(timer.current), []);

  const ask = (value: string) => {
    window.clearTimeout(timer.current);
    const t = value.trim();
    if (!t) return;
    const n = ++seq.current;
    timer.current = window.setTimeout(() => {
      resolveBoard(t).then(
        (candidate) => n === seq.current && setAnswer({ text: t, candidate, error: null }),
        (e) => n === seq.current && setAnswer({ text: t, candidate: null, error: reasonOf(e) }),
      );
    }, DEBOUNCE_MS);
  };

  const preview = previewOf(text, answer?.text ?? null, answer?.candidate ?? null, answer?.error ?? null);
  const busy = adding !== null;

  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (!canAdd(preview) || busy || !answer?.candidate?.board) return;
    const ref = answer.candidate.board;
    setError(null);
    setAdding(nowMs());
    addBoard(text.trim(), null, null).then(
      (row) => {
        setAdding(null);
        setText("");
        setAnswer(null);
        onAdded(boardKey(row));
      },
      (err) => {
        setAdding(null);
        setError(`${PORTAL_WORD[ref.portal]} · ${ref.board}: ${reasonOf(err)}`);
      },
    );
  };

  return (
    <form className={styles.add} onSubmit={submit} data-row="board-link">
      <label className={styles.addLabel} htmlFor={id}>
        Careers page link
      </label>
      <div className={styles.addLine}>
        <input
          id={id}
          className={styles.addInput}
          type="url"
          inputMode="url"
          value={text}
          placeholder="https://boards.greenhouse.io/acme"
          autoComplete="off"
          spellCheck={false}
          disabled={busy}
          aria-describedby={`${id}-preview`}
          onChange={(e) => {
            setText(e.target.value);
            setError(null);
            ask(e.target.value);
          }}
          onKeyDown={(e) => {
            if (e.key === "Escape" && text) {
              e.stopPropagation();
              setText("");
              setAnswer(null);
            }
          }}
        />
        {busy ? (
          <LongCall word="ADDING" seconds={Math.max(0, Math.floor((now - (adding ?? now)) / 1000))} className={styles.adding} />
        ) : (
          <button type="submit" className={styles.addButton} disabled={!canAdd(preview)}>
            <Icon name="plus" size={12} />
            Add
          </button>
        )}
      </div>
      <p id={`${id}-preview`} className={styles.preview} data-kind={preview.kind} aria-live="polite">
        {preview.kind === "empty" && <span className={styles.previewQuiet}>GREENHOUSE · LEVER · ASHBY</span>}
        {preview.kind === "checking" && <span className={styles.previewQuiet}>CHECKING</span>}
        {preview.kind === "board" && (
          <>
            <span className={styles.previewDot} aria-hidden="true" />
            <span className={styles.previewWords}>{preview.words}</span>
          </>
        )}
        {preview.kind === "added" && (
          <>
            <Icon name="check" size={12} className={styles.previewCheck} />
            <span className={styles.previewWords}>{preview.words}</span>
          </>
        )}
        {(preview.kind === "not" || preview.kind === "failed") && (
          <>
            <span className={styles.previewWords}>{preview.words}</span>
            <span className={styles.previewReason}>{preview.reason}</span>
          </>
        )}
      </p>
      {error && (
        <p className={styles.failLine} role="alert">
          {error}
        </p>
      )}
    </form>
  );
}

/* ------------------------------------------------------------------ */
/* A board                                                            */
/* ------------------------------------------------------------------ */

function BoardRow({
  board: b,
  now,
  remote,
  fresh,
  asking,
  confirm,
}: {
  board: BoardStatus;
  now: number;
  remote: boolean;
  fresh: boolean;
  asking: boolean;
  confirm: ReturnType<typeof useConfirmOnce<string>>;
}) {
  const key = boardKey(b);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const failing = failingWords(b);

  const remove = () => {
    if (busy) return;
    setBusy(true);
    removeBoard(b.portal, b.board).then(
      () => confirm.cancel(),
      (e) => {
        setBusy(false);
        confirm.cancel();
        setError(reasonOf(e));
      },
    );
  };

  return (
    <li className={styles.row} data-fresh={fresh || undefined} data-failing={failing ? "" : undefined} data-asking={asking || undefined}>
      <CompanyIcon id={b.companyId} name={b.company} size={30} className={styles.icon} probe />
      <span className={styles.who}>
        <span className={styles.company}>{b.company}</span>
        <Domain board={b} remote={remote} />
      </span>
      <Tag className={styles.system}>{PORTAL_WORD[b.portal]}</Tag>
      <span className={styles.open}>
        <span className={styles.openNum}>{b.openCount.toLocaleString("en-US")}</span> OPEN
      </span>
      <span className={styles.swept}>{sweptWords(b.lastSweep, now)}</span>
      <span className={styles.act}>
        {asking ? (
          <span className={styles.ask} aria-label={`Remove ${b.company}?`} {...confirm.group}>
            <span className={styles.askWord}>Remove?</span>
            <button type="button" className={styles.link} aria-disabled={busy || undefined} onClick={remove}>
              Yes
            </button>
            <button type="button" className={styles.link} {...confirm.safe(key)} onClick={confirm.cancel}>
              No
            </button>
          </span>
        ) : (
          <button type="button" className={styles.link} {...confirm.trigger(key)} aria-label={`Remove ${b.company}`} onClick={() => confirm.ask(key)}>
            Remove
          </button>
        )}
      </span>
      {failing && (
        <p className={styles.failing}>
          <span className={styles.failWords}>{failing}</span>
          {b.lastError && <span className={styles.failWhy}>{b.lastError}</span>}
        </p>
      )}
      {error && (
        <p className={styles.rowError} role="alert">
          {error}
        </p>
      )}
    </li>
  );
}

/** The company's web domain in mono; on this PC a click edits it (`setCompanyDomain`). */
function Domain({ board: b, remote }: { board: BoardStatus; remote: boolean }) {
  const [draft, setDraft] = useState<string | null>(null);
  const [state, setState] = useState<"idle" | "saving" | "saved" | "bad" | "failed">("idle");
  const [reason, setReason] = useState("");
  const timer = useRef<number | undefined>(undefined);
  useEffect(() => () => window.clearTimeout(timer.current), []);

  const commit = () => {
    if (draft === null) return;
    const clean = cleanDomain(draft);
    if (clean === null) {
      setState("bad");
      return;
    }
    if (clean === (b.domain ?? "")) {
      setDraft(null);
      setState("idle");
      return;
    }
    setState("saving");
    setCompanyDomain(b.companyId, clean || null).then(
      () => {
        setDraft(null);
        setState("saved");
        window.clearTimeout(timer.current);
        timer.current = window.setTimeout(() => setState("idle"), 1800);
      },
      (e) => {
        setState("failed");
        setReason(reasonOf(e));
      },
    );
  };

  if (remote) {
    return <span className={styles.domain}>{b.domain ?? "NO DOMAIN"}</span>;
  }
  if (draft !== null) {
    return (
      <span className={styles.domainEdit}>
        <input
          className={styles.domainInput}
          value={draft}
          aria-label={`${b.company} web domain`}
          placeholder="company.example"
          autoFocus
          spellCheck={false}
          disabled={state === "saving"}
          onChange={(e) => {
            setDraft(e.target.value);
            if (state === "bad" || state === "failed") setState("idle");
          }}
          onBlur={commit}
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              e.preventDefault();
              commit();
            } else if (e.key === "Escape") {
              e.preventDefault();
              e.stopPropagation();
              setDraft(null);
              setState("idle");
            }
          }}
        />
        {state === "bad" && <span className={styles.domainBad}>NOT A DOMAIN</span>}
        {state === "failed" && <span className={styles.domainBad}>{reason}</span>}
      </span>
    );
  }
  return (
    <span className={styles.domainLine}>
      <button type="button" className={styles.domain} aria-label={`${b.company} web domain: ${b.domain ?? "not set"}. Edit`} onClick={() => setDraft(b.domain ?? "")}>
        {b.domain ?? "ADD DOMAIN"}
      </button>
      {state === "saved" && <SaveMark state="saved" />}
    </span>
  );
}
