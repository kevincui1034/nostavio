// Settings › PORTALS (round 3, spec §6.5): the company sites that need an account. One row per
// site: its name, the system tag, the sign-in state with its glyph (`SIGNED IN`, `SIGNED OUT`,
// `STALE`, `NOT SEEN`), when it was last signed in, and two switches, `Continue by itself` and
// `Submit on approval` (`setTrust`). Both are off until the user switches them on; switching one
// on asks once (`Only after a run you watched.`). Until the host says the site has had one
// watched run (an application there sent with its confirmation captured, `watchedRun`) they
// cannot be switched on: `AFTER ONE WATCHED RUN`. On another PC they are locked (`ON THAT PC
// ONLY`); a site flagged as saving and submitting through one endpoint can never be automatic
// (`SHARED ENDPOINT`). Under each site, collapsed, the requests the host saw there (`REQUESTS
// SEEN · 5`: what each was when the path says, method and path shape, how often): facts, not
// notes to judge. Under the sites, NOTES: what the app proposed it learned (`Accept`,
// `Reject`), what was accepted (`Remove`), and a note of the user's own for a site.

import { useEffect, useId, useRef, useState, type FormEvent } from "react";
import { addNote, decideNote, removeNote, setTrust } from "../host/actions";
import type { PortalNote, PortalSession } from "../host/gen";
import { useConn, usePortalNotes, useSessions } from "../host/store";
import { useNow } from "../host/time";
import { asHostError } from "../host/transport";
import { useConfirmOnce } from "../theme/confirm";
import { SAVED_MS } from "../theme/marks";
import { SaveMark, Tag, ThatPcOnly, cx } from "../theme/parts";
import { PORTAL_WORD } from "./boards.logic";
import { StateWord } from "./controls";
import { Advanced } from "./level";
import controls from "./controls.module.css";
import {
  NOTE_KIND,
  SESSION_TONE,
  SESSION_WORD,
  asksFirst,
  cleanNote,
  noteSite,
  requestWords,
  requestsOf,
  seenWords,
  signedWords,
  siteKey,
  sortNotes,
  switchLocked,
  trustLock,
  withTrust,
  type TrustKey,
} from "./portals.logic";
import styles from "./portals.module.css";

const reasonOf = (e: unknown) => asHostError(e).message.replace(/\.$/, "");

const SWITCHES: { key: TrustKey; label: string }[] = [
  { key: "autoAdvance", label: "Continue by itself" },
  { key: "autoSubmit", label: "Submit on approval" },
];

export function PortalsSection() {
  const sessions = useSessions();
  const notes = usePortalNotes();
  const { host } = useConn();
  const remote = host.kind === "remote";
  const now = useNow(60_000);
  const list = sessions.status === "ready" ? sessions.value : [];
  const allNotes = notes.status === "ready" ? notes.value : [];

  return (
    <section className={styles.section} aria-labelledby="settings-portals">
      <div className={styles.head}>
        <h2 id="settings-portals" className={styles.heading}>
          PORTALS
        </h2>
        {list.length > 0 && <span className={styles.summary}>{list.length === 1 ? "1 COMPANY SITE" : `${list.length} COMPANY SITES`}</span>}
      </div>

      {sessions.status === "loading" && <p className={styles.note}>LOADING</p>}
      {sessions.status === "failed" && (
        <p className={styles.failLine} role="alert">
          {sessions.error}
        </p>
      )}
      {sessions.status === "ready" && list.length === 0 && (
        <div className={styles.empty}>
          <p className={styles.emptyWord}>NO COMPANY SITES YET</p>
          <p className={styles.emptyLine}>Sites appear after their first sign-in.</p>
        </div>
      )}
      {list.length > 0 && (
        <ul className={styles.list} aria-label="Company sites" data-row="sites">
          {list.map((s) => (
            <SiteRow key={siteKey(s)} session={s} remote={remote} now={now} requests={requestsOf(allNotes, s)} />
          ))}
        </ul>
      )}

      {/* Settings pages: what the app learned (notes) and the requests it saw are Advanced. */}
      <Advanced row="notes">
        <Notes notes={notes.status === "ready" ? notes.value : null} loading={notes.status === "loading"} failed={notes.status === "failed" ? notes.error : null} sessions={list} />
      </Advanced>
    </section>
  );
}

/* ------------------------------------------------------------------ */
/* A company site                                                     */
/* ------------------------------------------------------------------ */

function SiteRow({ session: s, remote, now, requests }: { session: PortalSession; remote: boolean; now: number; requests: PortalNote[] }) {
  const lock = trustLock(s, remote);
  const confirm = useConfirmOnce<TrustKey>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [saved, setSaved] = useState(false);
  const timer = useRef<number | undefined>(undefined);
  useEffect(() => () => window.clearTimeout(timer.current), []);
  const uid = useId();

  const put = (key: TrustKey, on: boolean) => {
    if (busy) return;
    setBusy(true);
    setError(null);
    setTrust(s.portal, s.tenant, withTrust(s.trust, key, on)).then(
      () => {
        setBusy(false);
        confirm.cancel();
        setSaved(true);
        window.clearTimeout(timer.current);
        timer.current = window.setTimeout(() => setSaved(false), SAVED_MS);
      },
      (e) => {
        setBusy(false);
        confirm.cancel();
        setError(reasonOf(e));
      },
    );
  };

  const flip = (key: TrustKey, on: boolean) => {
    if (switchLocked(s, key, remote) || busy) return;
    if (asksFirst(s.trust, key, on)) confirm.ask(key);
    else put(key, on);
  };

  const asking = confirm.asking;
  return (
    <li className={styles.site} data-state={s.state} data-lock={lock ?? undefined}>
      <div className={styles.siteLine}>
        <span className={styles.who}>
          <span className={styles.name}>{s.company || s.tenant}</span>
          <span className={styles.tenant}>{s.tenant}</span>
        </span>
        <Tag className={styles.system}>{PORTAL_WORD[s.portal]}</Tag>
        <StateWord tone={SESSION_TONE[s.state]}>{SESSION_WORD[s.state]}</StateWord>
        <span className={styles.when}>{signedWords(s.lastSignedIn, now)}</span>
      </div>

      <div className={styles.switches} role="group" aria-label={`${s.company || s.tenant}: what it may do by itself`}>
        {SWITCHES.map(({ key, label }) => (
          <span key={key} className={styles.switch}>
            <span className={styles.switchName} id={`${uid}-${key}`}>
              {label}
            </span>
            {/* The settings sheet's pill switch, with the confirm-once hooks on the button itself. */}
            <button
              type="button"
              role="switch"
              aria-checked={s.trust[key]}
              aria-labelledby={`${uid}-${key}`}
              className={controls.toggle}
              disabled={switchLocked(s, key, remote) || busy}
              {...confirm.trigger(key)}
              onClick={() => flip(key, !s.trust[key])}
            >
              <span className={controls.toggleWord}>{s.trust[key] ? "ON" : "OFF"}</span>
              <span className={controls.knob} aria-hidden="true" />
            </button>
          </span>
        ))}
        <span className={styles.switchMark} aria-live="polite">
          {lock === "remote" ? <ThatPcOnly /> : saved && <SaveMark state="saved" />}
        </span>
      </div>

      {asking && (
        <p className={styles.ask} aria-label={`Switch on ${SWITCHES.find((x) => x.key === asking)?.label}?`} {...confirm.group}>
          <span className={styles.askWord}>Only after a run you watched.</span>
          <button type="button" className={styles.inkSmall} aria-disabled={busy || undefined} onClick={() => put(asking, true)}>
            Switch on
          </button>
          <button type="button" className={styles.link} {...confirm.safe(asking)} onClick={confirm.cancel}>
            Cancel
          </button>
        </p>
      )}
      {lock === "shared" && (
        <p className={styles.lockLine}>
          <Tag tone="ink">SHARED ENDPOINT</Tag>
          <span>This site cannot be automatic.</span>
        </p>
      )}
      {lock === "watch" && <p className={styles.watchLine}>AFTER ONE WATCHED RUN</p>}
      {requests.length > 0 && (
        <Advanced row="requests">
          <Requests requests={requests} site={s.company || s.tenant} />
        </Advanced>
      )}
      {error && (
        <p className={styles.failLine} role="alert">
          {error}
        </p>
      )}
    </li>
  );
}

/** The requests the host saw on a site: one quiet line, opened on demand. Nothing to judge. */
function Requests({ requests, site }: { requests: PortalNote[]; site: string }) {
  const [open, setOpen] = useState(false);
  const listId = useId();
  return (
    <div className={styles.requests} data-row="requests">
      <button type="button" className={styles.requestsToggle} aria-expanded={open} aria-controls={listId} aria-label={`Requests seen on ${site}: ${requests.length}`} onClick={() => setOpen((o) => !o)}>
        <span>REQUESTS SEEN · {requests.length}</span>
        <span className={styles.requestsCaret} aria-hidden="true">
          {open ? "−" : "+"}
        </span>
      </button>
      {open && (
        <ul id={listId} className={styles.requestList} aria-label={`Requests seen on ${site}`}>
          {requests.map((n) => {
            const w = requestWords(n);
            return (
              <li key={n.id} className={styles.requestRow}>
                {w.kind && <span className={styles.requestKind}>{w.kind}</span>}
                <span className={styles.requestShape}>{w.request}</span>
                <span className={styles.requestSeen}>{w.seen}</span>
              </li>
            );
          })}
        </ul>
      )}
    </div>
  );
}

/* ------------------------------------------------------------------ */
/* Notes                                                              */
/* ------------------------------------------------------------------ */

function Notes({
  notes,
  loading,
  failed,
  sessions,
}: {
  notes: PortalNote[] | null;
  loading: boolean;
  failed: string | null;
  sessions: PortalSession[];
}) {
  const { proposed, accepted } = sortNotes(notes ?? []);
  const headId = useId();
  return (
    <div className={styles.notes} aria-labelledby={headId} role="region" data-row="notes">
      <div className={styles.subHead}>
        <h3 id={headId} className={styles.subHeading}>
          NOTES
        </h3>
        {notes && (proposed.length > 0 || accepted.length > 0) && (
          <span className={styles.summary}>
            {proposed.length > 0 && <>{proposed.length} PROPOSED · </>}
            {accepted.length} IN USE
          </span>
        )}
      </div>
      {loading && <p className={styles.note}>LOADING</p>}
      {failed && (
        <p className={styles.failLine} role="alert">
          {failed}
        </p>
      )}
      {notes && proposed.length === 0 && accepted.length === 0 && (
        <div className={styles.empty}>
          <p className={styles.emptyWord}>NO NOTES YET</p>
          <p className={styles.emptyLine}>Notes are proposed after a run.</p>
        </div>
      )}
      {proposed.length > 0 && (
        <ul className={styles.noteList} aria-label="Proposed notes">
          {proposed.map((n) => (
            <NoteRow key={n.id} note={n} site={noteSite(n, sessions)} />
          ))}
        </ul>
      )}
      {accepted.length > 0 && (
        <ul className={styles.noteList} aria-label="Notes in use">
          {accepted.map((n) => (
            <NoteRow key={n.id} note={n} site={noteSite(n, sessions)} />
          ))}
        </ul>
      )}
      {sessions.length > 0 && <AddNote sessions={sessions} />}
    </div>
  );
}

function NoteRow({ note: n, site }: { note: PortalNote; site: string }) {
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const run = (label: string, call: () => Promise<unknown>) => {
    if (busy) return;
    setBusy(label);
    setError(null);
    call().then(
      () => setBusy(null),
      (e) => {
        setBusy(null);
        setError(reasonOf(e));
      },
    );
  };
  const proposed = n.state === "proposed";
  const seen = seenWords(n.seen);
  return (
    <li className={styles.noteRow} data-state={n.state}>
      {proposed && <span className={styles.noteDot} aria-hidden="true" />}
      <span className={styles.noteBody}>
        <span className={styles.noteText}>{n.text}</span>
        <span className={styles.noteMeta}>
          <span>{NOTE_KIND[n.kind]}</span>
          <span aria-hidden="true">·</span>
          <span>{site.toUpperCase()}</span>
          {n.field && (
            <>
              <span aria-hidden="true">·</span>
              <span className={styles.noteField}>{n.field.toUpperCase()}</span>
            </>
          )}
          {seen && (
            <>
              <span aria-hidden="true">·</span>
              <span>{seen}</span>
            </>
          )}
          {n.source === "user" && (
            <>
              <span aria-hidden="true">·</span>
              <span>YOURS</span>
            </>
          )}
        </span>
      </span>
      <span className={styles.noteActs}>
        {proposed ? (
          <>
            <button type="button" className={styles.inkSmall} aria-disabled={busy !== null || undefined} onClick={() => run("accept", () => decideNote(n.id, true))}>
              Accept
            </button>
            <button type="button" className={styles.link} aria-disabled={busy !== null || undefined} onClick={() => run("reject", () => decideNote(n.id, false))}>
              Reject
            </button>
          </>
        ) : (
          <button type="button" className={styles.link} aria-disabled={busy !== null || undefined} aria-label={`Remove the note: ${n.text}`} onClick={() => run("remove", () => removeNote(n.id))}>
            Remove
          </button>
        )}
      </span>
      {error && (
        <p className={cx(styles.failLine, styles.noteError)} role="alert">
          {error}
        </p>
      )}
    </li>
  );
}

function AddNote({ sessions }: { sessions: PortalSession[] }) {
  const id = useId();
  const [site, setSite] = useState(siteKey(sessions[0]));
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const chosen = sessions.find((s) => siteKey(s) === site) ?? sessions[0];
  const clean = cleanNote(text);

  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (!clean || busy || !chosen) return;
    setBusy(true);
    setError(null);
    addNote({ portal: chosen.portal, tenant: chosen.tenant, kind: "other", field: "", text: clean }).then(
      () => {
        setBusy(false);
        setText("");
      },
      (err) => {
        setBusy(false);
        setError(reasonOf(err));
      },
    );
  };

  return (
    <form className={styles.addNote} onSubmit={submit}>
      <label className={styles.srOnly} htmlFor={`${id}-site`}>
        Site
      </label>
      <select id={`${id}-site`} className={styles.siteSelect} value={site} onChange={(e) => setSite(e.target.value)}>
        {sessions.map((s) => (
          <option key={siteKey(s)} value={siteKey(s)}>
            {s.company || s.tenant}
          </option>
        ))}
      </select>
      <label className={styles.srOnly} htmlFor={`${id}-text`}>
        Your note
      </label>
      <input
        id={`${id}-text`}
        className={styles.noteInput}
        value={text}
        maxLength={200}
        placeholder="A note of your own"
        autoComplete="off"
        onChange={(e) => setText(e.target.value)}
      />
      <button type="submit" className={styles.addButton} disabled={!clean || busy}>
        Add
      </button>
      {text.length > 140 && <span className={styles.count}>{clean.length}/160</span>}
      {error && (
        <p className={cx(styles.failLine, styles.noteError)} role="alert">
          {error}
        </p>
      )}
    </form>
  );
}
