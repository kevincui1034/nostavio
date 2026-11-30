// Bank › WORK's `SOURCES` strip (round 5: the Sources sheet folded into WORK). Where the work
// came from, at the top of the sheet: every résumé import (the two newest, then `ALL n`), the
// connected repositories (name, path or link, last sync, short head, `Sync`, `Remove`), and the
// projects found on this PC (`FOUND`, its folder, `Remove`, which asks once: it takes the
// project and its bullets out of the bank). `Connect a folder or link` opens the round 4 connect
// field. Long calls read `SCANNING 4s`; a failure shows the host's sentence once, as given, on
// its row. A folder without history reads `NO HISTORY · FILES ONLY`; a repository that attached
// to an existing project says `ADDED TO <project>`. On another PC only an `https://` link can be
// connected: the rest says `ON THAT PC ONLY`.

import { useId, useState, type FormEvent } from "react";
import { LONG, connectRepo, mergedInto, pickFile, removeRepo, syncRepo, updateBank } from "../host/actions";
import type { BankSnapshot, ProjectNote, RepoSource } from "../host/gen";
import { useLong } from "../host/store";
import { agoWords, day } from "../host/time";
import { asHostError } from "../host/transport";
import { useConfirmOnce } from "../theme/confirm";
import { Icon, LongCall, Tag, ThatPcOnly, cx } from "../theme/parts";
import { addedWord, importLines } from "./experience.logic";
import { foundProjects, isHttpsLink, repoKindOf, repoLine, shortSource } from "./model";
import { InkButton, Mono, OutlineButton, SectionLabel, TextButton, bankParts } from "./parts";
import styles from "./sources.module.css";

export function SourcesStrip({ snap, remote, now }: { snap: BankSnapshot; remote: boolean; now: number }) {
  const [all, setAll] = useState(false);
  const [connecting, setConnecting] = useState(false);
  const busy = useLong(LONG.connectRepo).seconds !== null;
  const { shown: imports, more } = importLines(snap.view.resumeImports, all);
  const found = foundProjects(snap);
  const total = snap.view.resumeImports.length + snap.repos.length + found.length;
  const open = connecting || busy;

  return (
    <section className={styles.strip} aria-label="Sources">
      <SectionLabel
        aside={
          <span className={styles.stripAside}>
            <Mono tone="muted">{total === 0 ? "NONE YET" : `${total} ${total === 1 ? "SOURCE" : "SOURCES"}`}</Mono>
            {!open && (
              <button type="button" className={styles.connectToggle} onClick={() => setConnecting(true)}>
                <Icon name="plus" size={11} />
                Connect a folder or link
              </button>
            )}
          </span>
        }
      >
        Sources
      </SectionLabel>

      <div className={styles.list}>
        {imports.map((file, i) => (
          <div key={`${file.fileName}-${file.importedAt}`} className={cx(styles.row, styles.importRow)} data-older={i > 0 || undefined}>
            <span className={styles.glyph} aria-hidden="true">
              <Icon name="file" size={15} />
            </span>
            <span className={styles.source} title={file.fileName}>{file.fileName}</span>
            <Mono tone="muted">
              RESUME · {day(file.importedAt).toUpperCase()} · {addedWord(file.bulletsAdded)}
            </Mono>
          </div>
        ))}
        {(more > 0 || all) && snap.view.resumeImports.length > 2 && (
          <button type="button" className={styles.all} aria-expanded={all} onClick={() => setAll((a) => !a)}>
            {all ? "FEWER" : `ALL ${snap.view.resumeImports.length} IMPORTS`}
          </button>
        )}
        {snap.repos.map((r) => (
          <RepoRow key={r.id} repo={r} now={now} into={joinedProject(r, snap)} line={repoLine(r, snap.view.notes)} />
        ))}
        {found.map((note) => (
          <FoundRow key={note.id} note={note} />
        ))}
        {total === 0 && (
          <div className={styles.row}>
            <span className={styles.glyph} aria-hidden="true">
              <Icon name="file" size={15} />
            </span>
            <Mono tone="muted">NO RESUME, REPOSITORY OR PROJECT YET</Mono>
          </div>
        )}
      </div>

      {open && <Connect remote={remote} onClose={() => setConnecting(false)} />}
    </section>
  );
}

/** A project found on this PC: its name and dates, its folder, `Remove` (asks once). */
function FoundRow({ note }: { note: ProjectNote }) {
  const confirm = useConfirmOnce<"remove">();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const remove = () => {
    confirm.cancel();
    setBusy(true);
    setError(null);
    updateBank({ kind: "removeNote", noteId: note.id })
      .catch((e: unknown) => setError(asHostError(e).message))
      .finally(() => setBusy(false));
  };
  return (
    <div className={styles.repo}>
      <div className={styles.row}>
        <span className={styles.glyph} aria-hidden="true">
          <FolderGlyph />
        </span>
        <span className={styles.repoText}>
          <span className={styles.source} title={note.source.ref}>
            {note.name}
            {note.dates.trim() && <span className={styles.repoDates}>{note.dates}</span>}
          </span>
          {note.source.ref && (
            <span className={styles.repoPath} title={note.source.ref}>
              {shortSource(note.source.ref)}
            </span>
          )}
          <span className={styles.repoMeta}>
            <Tag>FOUND ON THIS PC</Tag>
          </span>
        </span>
        <span className={styles.actions}>
          {confirm.asking === "remove" ? (
            <span className={styles.ask} {...confirm.group} aria-label={`Remove ${note.name}?`}>
              <Mono tone="ink">REMOVE PROJECT?</Mono>
              <TextButton onClick={remove}>Remove</TextButton>
              <button type="button" className={bankParts.text} {...confirm.safe("remove")} onClick={confirm.cancel}>
                Keep
              </button>
            </span>
          ) : (
            <button type="button" className={bankParts.text} disabled={busy} aria-label={`Remove ${note.name}`} {...confirm.trigger("remove")} onClick={() => confirm.ask("remove")}>
              Remove
            </button>
          )}
        </span>
      </div>
      {error && <Sentence className={styles.rowFail}>{error}</Sentence>}
    </div>
  );
}

/**
 * The existing project a repository attached to (round 4): the one the host named when it was
 * connected in this window, or a project the résumé or the user made that the repository feeds.
 */
function joinedProject(repo: RepoSource, snap: BankSnapshot): string | null {
  const id = mergedInto(repo.id);
  const note = snap.view.notes.find((n) => n.id === (id ?? repo.noteId));
  if (!note) return null;
  if (id) return note.name;
  return note.source.kind === "import" || note.source.kind === "manual" ? note.name : null;
}

/** A repository's error: a plain sentence from the host, shown as given. */
function Sentence({ children, className }: { children: string; className?: string }) {
  return (
    <p className={cx(styles.sentence, className)} role="alert">
      {children}
    </p>
  );
}

function RepoRow({ repo, now, into, line }: { repo: RepoSource; now: number; into: string | null; line: ReturnType<typeof repoLine> }) {
  const sync = useLong(LONG.syncRepo(repo.id));
  const [error, setError] = useState<string | null>(null);
  const [removing, setRemoving] = useState(false);
  const syncing = sync.seconds !== null;
  const failed = error ?? sync.failed;
  const synced = repo.lastSynced ? `SYNCED ${agoWords(repo.lastSynced, now)}` : "NOT SYNCED";
  // A folder without git, or a repository without commits, is read from its files alone.
  const head = repo.head.trim() ? repo.head.slice(0, 7).toUpperCase() : "NO HISTORY · FILES ONLY";

  return (
    <div className={styles.repo}>
      <div className={styles.row}>
        <span className={styles.glyph} aria-hidden="true">
          {repo.kind === "github" ? <LinkGlyph /> : <FolderGlyph />}
        </span>
        <span className={styles.repoText}>
          <span className={styles.source} title={repo.source}>
            {line.title}
            {line.dates && <span className={styles.repoDates}>{line.dates}</span>}
          </span>
          {line.about && <span className={styles.repoAbout}>{line.about}</span>}
          {line.title !== line.path && (
            <span className={styles.repoPath} title={repo.source}>
              {line.path}
            </span>
          )}
          {syncing ? (
            <LongCall word="SCANNING" seconds={sync.seconds} />
          ) : (
            <span className={styles.repoMeta}>
              <Mono tone="muted">
                {synced} · {head}
              </Mono>
              {into && <Tag tone="cobalt">ADDED TO {into.toUpperCase()}</Tag>}
            </span>
          )}
        </span>
        <span className={styles.actions}>
          <OutlineButton icon="rotate" disabled={syncing} onClick={() => void syncRepo(repo.id)}>
            Sync
          </OutlineButton>
          <TextButton
            disabled={syncing || removing}
            onClick={() => {
              setRemoving(true);
              setError(null);
              void removeRepo(repo.id)
                .catch((e: unknown) => setError(asHostError(e).message))
                .finally(() => setRemoving(false));
            }}
          >
            Remove
          </TextButton>
        </span>
      </div>
      {failed && !syncing && <Sentence className={styles.rowFail}>{failed}</Sentence>}
    </div>
  );
}

/** `Folder or GitHub link` + `Connect` + the folder picker; `Close` folds it away again. */
function Connect({ remote, onClose }: { remote: boolean; onClose: () => void }) {
  const uid = useId();
  const [source, setSource] = useState("");
  const connecting = useLong(LONG.connectRepo);
  const [pending, setPending] = useState<string | null>(null);
  const busy = connecting.seconds !== null;
  const allowed = !remote || isHttpsLink(source);
  const canConnect = source.trim() !== "" && !busy && allowed;

  const connect = async (value: string) => {
    const s = value.trim();
    if (!s) return;
    setPending(s);
    const repo = await connectRepo(s, repoKindOf(s));
    setPending(null);
    if (repo) {
      setSource("");
      onClose();
    }
  };
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (canConnect) void connect(source);
  };

  return (
    <form className={styles.connect} onSubmit={submit}>
      {busy && pending && (
        <div className={styles.row} data-ghost="">
          <span className={styles.glyph} aria-hidden="true">
            {repoKindOf(pending) === "github" ? <LinkGlyph /> : <FolderGlyph />}
          </span>
          <span className={styles.repoText}>
            <span className={styles.source}>{shortSource(pending)}</span>
            <LongCall word="SCANNING" seconds={connecting.seconds} />
          </span>
        </div>
      )}
      <label htmlFor={`${uid}-src`} className={styles.hidden}>
        Folder or GitHub link
      </label>
      <div className={styles.field}>
        <input
          id={`${uid}-src`}
          className={styles.input}
          placeholder="Folder or GitHub link"
          value={source}
          autoComplete="off"
          spellCheck={false}
          disabled={busy}
          onChange={(e) => setSource(e.target.value)}
        />
        <InkButton type="submit" disabled={!canConnect}>
          Connect
        </InkButton>
        <button
          type="button"
          className={bankParts.iconButton}
          aria-label="Choose a folder"
          title="Choose a folder"
          disabled={remote || busy}
          onClick={() =>
            void pickFile("folder").then((path) => {
              if (path) void connect(path);
            })
          }
        >
          <FolderGlyph />
        </button>
      </div>
      <div className={styles.under}>
        <span className={styles.remote}>
          <Mono tone="muted">ONLY WORK YOU CAN DESCRIBE</Mono>
          {!busy && <TextButton onClick={onClose}>Close</TextButton>}
        </span>
        {remote && (
          <span className={styles.remote}>
            <Mono tone="muted">FOLDERS</Mono>
            <ThatPcOnly />
          </span>
        )}
      </div>
      {connecting.failed && !busy && <Sentence>{connecting.failed}</Sentence>}
    </form>
  );
}

function LinkGlyph() {
  return (
    <svg width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round">
      <path d="M6.75 9.25a2.75 2.75 0 0 0 3.9.1l2-2a2.75 2.75 0 0 0-3.9-3.9l-.9.9" />
      <path d="M9.25 6.75a2.75 2.75 0 0 0-3.9-.1l-2 2a2.75 2.75 0 0 0 3.9 3.9l.9-.9" />
    </svg>
  );
}

export function FolderGlyph() {
  return (
    <svg width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round">
      <path d="M1.75 4.25a1.5 1.5 0 0 1 1.5-1.5h3l1.5 1.75h5a1.5 1.5 0 0 1 1.5 1.5v6.25a1.5 1.5 0 0 1-1.5 1.5h-9.5a1.5 1.5 0 0 1-1.5-1.5Z" />
    </svg>
  );
}
