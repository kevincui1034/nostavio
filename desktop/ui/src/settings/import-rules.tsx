// Settings › RULES (round 5, area E; `plans/nostavio-import-simplify.md` §6,
// `plans/nostavio-round5-build.md` §2.2): every table the import decides with, one block each
// (skill words, aliases, topics, dependency skills, marker files, level words, résumé headings,
// date formats), then WHERE TO LOOK (the project finder's scan rules). Each block: what it
// decides in one quiet line, the user's additions and removals as chips (a removed built-in
// entry can be put back), `+ Add`, a per-table `Reset`, and the built-in entries behind
// `BUILT IN · n`, read-only but for `Remove`, searchable, drawn as a window over the rows (the
// dependency table has about 700). The whole set: `Export rules`, `Import rules` (a file is
// checked here first and refused with the reason), `Reset all` (asks once). Every change saves
// at once with the section's mark; a refusal keeps the old rules and says why. On another PC
// WHERE TO LOOK is `ON THAT PC ONLY` (the host refuses a scan change from a paired device).

import { useEffect, useId, useRef, useState, type ChangeEvent, type KeyboardEvent } from "react";
import { saveExport, pickFile, pickFiles } from "../host/actions";
import { exportRulesFile, getRules, heldRules, importRules, resetRules, setRules } from "../host/actions-rules";
import type { RuleSet, RuleTable, RulesView, ScanRules } from "../host/gen";
import { useConn } from "../host/store";
import { asHostError } from "../host/transport";
import { useConfirmOnce } from "../theme/confirm";
import { FAILED_MS, SAVED_MS } from "../theme/marks";
import { Icon, SaveMark, Tag, ThatPcOnly, cx } from "../theme/parts";
import { ChipList, Segmented, Stepper } from "./controls";
import { Row } from "./frame";
import {
  DEPTH,
  LIST_H,
  ROW_H,
  TABLE_KEYS,
  TABLE_SPECS,
  addEntry,
  addFolder,
  anyEdits,
  checkRulesFile,
  editCount,
  listRows,
  putBack,
  removeEntry,
  removeFolder,
  resetAllTables,
  searchRows,
  windowOf,
  type EntryOf,
  type ListRow,
  type TableKey,
} from "./import-rules.logic";
import { reasonOf } from "./model";
import styles from "./import-rules.module.css";

type Load = { status: "loading" } | { status: "ready"; view: RulesView } | { status: "failed"; error: string };
type Mark = { state: "saved" } | { state: "failed"; reason: string } | null;
type Note = { tone: "ok" | "fail"; text: string } | null;

export function ImportRulesSection() {
  const { host } = useConn();
  const remote = host.kind === "remote";
  // The rules last read on this PC show at once when the page opens again (then the host's answer).
  const [load, setLoad] = useState<Load>(() => {
    const view = heldRules();
    return view ? { status: "ready", view } : { status: "loading" };
  });
  const [mark, setMark] = useState<Mark>(null);
  const [note, setNote] = useState<Note>(null);
  const [busy, setBusy] = useState(false);
  const timer = useRef<number | undefined>(undefined);
  const fileRef = useRef<HTMLInputElement>(null);
  const confirm = useConfirmOnce<"all">();

  const request = () =>
    getRules().then(
      (view) => setLoad({ status: "ready", view }),
      (e: unknown) => setLoad({ status: "failed", error: reasonOf(asHostError(e)) }),
    );
  const fetchRules = () => {
    setLoad({ status: "loading" });
    void request();
  };
  useEffect(() => {
    void request();
    // Once, on mount.
  }, []);
  useEffect(() => () => window.clearTimeout(timer.current), []);

  const flash = (m: Mark) => {
    setMark(m);
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => setMark(null), m?.state === "failed" ? FAILED_MS : SAVED_MS);
  };

  /** One change to the host; the rules shown are the host's answer, or the old ones on a refusal. */
  const commit = async (work: () => Promise<RulesView>): Promise<boolean> => {
    setBusy(true);
    try {
      const view = await work();
      setLoad({ status: "ready", view });
      flash({ state: "saved" });
      return true;
    } catch (e) {
      flash({ state: "failed", reason: reasonOf(asHostError(e)) });
      return false;
    } finally {
      setBusy(false);
    }
  };

  const save = (next: RuleSet) => commit(() => setRules(next, remote));
  const reset = (tables: RuleTable[]) => commit(() => resetRules(tables));

  const exportAll = async () => {
    setNote(null);
    try {
      const where = await exportRulesFile(saveExport);
      if (where) setNote({ tone: "ok", text: `SAVED · ${where.split(/[\\/]/).pop() ?? where}` });
    } catch (e) {
      setNote({ tone: "fail", text: reasonOf(asHostError(e)) });
    }
  };

  /** From another PC: the web view's own file input (its text). */
  const importFile = async (e: ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    e.target.value = "";
    if (!file) return;
    setNote(null);
    let text: string;
    try {
      text = await file.text();
    } catch {
      setNote({ tone: "fail", text: "Refused · the file could not be read" });
      return;
    }
    await importText(file.name, text);
  };

  /** `Import rules`: on this PC the shell's picker opens one `.json` and gives its text; from
   * another PC the web view's file input. */
  const chooseImport = async () => {
    if (remote) {
      fileRef.current?.click();
      return;
    }
    setNote(null);
    try {
      const [picked] = await pickFiles({ kinds: ["json"], multiple: false });
      if (picked?.text != null) await importText(picked.path.split(/[\\/]/).pop() ?? picked.path, picked.text);
    } catch (err) {
      setNote({ tone: "fail", text: `Refused · ${reasonOf(asHostError(err))}` });
    }
  };

  const importText = async (name: string, text: string) => {
    const file = { name };
    const checked = checkRulesFile(text);
    if (!checked.ok) {
      setNote({ tone: "fail", text: `Refused · ${file.name} · ${checked.reason}` });
      return;
    }
    const keptScan = remote && checked.set.scan !== null;
    const set = keptScan ? { ...checked.set, scan: null } : checked.set;
    try {
      const view = await importRules(set);
      setLoad({ status: "ready", view });
      flash({ state: "saved" });
      setNote({ tone: "ok", text: keptScan ? `IMPORTED ${file.name} · WHERE TO LOOK KEPT` : `IMPORTED ${file.name}` });
    } catch (err) {
      setNote({ tone: "fail", text: `Refused · ${file.name} · ${reasonOf(asHostError(err))}` });
    }
  };

  const view = load.status === "ready" ? load.view : null;

  return (
    <section className={styles.section} aria-labelledby="settings-import-rules">
      <div className={styles.head}>
        <h2 id="settings-import-rules" className={styles.heading}>
          RULES
        </h2>
        <span className={styles.markSlot} aria-live="polite">
          {mark && <SaveMark state={mark.state} />}
        </span>
      </div>
      {mark?.state === "failed" && (
        <p className={styles.reason} role="alert">
          {mark.reason}. Old rules kept.
        </p>
      )}

      {load.status === "loading" && <p className={styles.quiet}>LOADING THE RULES</p>}
      {load.status === "failed" && (
        <p className={styles.failed}>
          <span>COULD NOT LOAD · {load.error.toUpperCase()}</span>
          <button type="button" className={styles.small} onClick={fetchRules}>
            Try again
          </button>
        </p>
      )}

      {view && (
        <>
          <div className={styles.whole} data-row="rules-file">
            <p className={styles.lead}>WHAT THE IMPORT READS WITH</p>
            <span className={styles.wholeActions}>
              <button type="button" className={styles.small} onClick={() => void exportAll()}>
                Export rules
              </button>
              <button type="button" className={styles.small} onClick={() => void chooseImport()}>
                Import rules
              </button>
              <input ref={fileRef} type="file" accept=".json,application/json" className={styles.file} tabIndex={-1} aria-hidden="true" onChange={(e) => void importFile(e)} />
              {confirm.asking === "all" ? (
                <span className={styles.ask} aria-label="Reset every table?" {...confirm.group}>
                  <span className={styles.askWord}>{remote ? "EVERY TABLE" : "EVERY TABLE AND WHERE TO LOOK"}</span>
                  <button
                    type="button"
                    className={styles.small}
                    onClick={() => {
                      confirm.cancel();
                      void reset(resetAllTables(remote));
                    }}
                  >
                    Reset all
                  </button>
                  <button type="button" className={styles.keep} {...confirm.safe("all")} onClick={confirm.cancel}>
                    Keep
                  </button>
                </span>
              ) : (
                <button type="button" className={styles.small} disabled={busy || !anyEdits(view.set)} {...confirm.trigger("all")} onClick={() => confirm.ask("all")}>
                  Reset all
                </button>
              )}
            </span>
          </div>
          {note && (
            <p className={styles.note} data-tone={note.tone} role="status">
              {note.text}
            </p>
          )}

          {TABLE_KEYS.map((k) => (
            <TableBlock key={k} k={k} view={view} busy={busy} onSave={save} onReset={() => void reset([k])} />
          ))}

          <ScanBlock view={view} remote={remote} busy={busy} onSave={(scan) => void save({ ...view.set, scan })} onReset={() => void reset(["scan"])} />
          <p className={styles.foot}>BUILT-IN ENTRIES STAY · YOURS SIT ON TOP</p>
        </>
      )}
    </section>
  );
}

/* ------------------------------------------------------------------ */
/* One table                                                           */
/* ------------------------------------------------------------------ */

function TableBlock<K extends TableKey>({ k, view, busy, onSave, onReset }: { k: K; view: RulesView; busy: boolean; onSave: (next: RuleSet) => Promise<boolean>; onReset: () => void }) {
  const spec = TABLE_SPECS[k];
  const id = useId();
  const [open, setOpen] = useState(false);
  const [adding, setAdding] = useState(false);
  const [refused, setRefused] = useState<string | null>(null);
  const { added, removed } = editCount(view.set, k);
  const builtin = (view.builtin[k] as unknown as unknown[]).length;
  const edits = view.set[k] as unknown as { add: EntryOf<K>[]; remove: EntryOf<K>[] };

  const add = async (e: EntryOf<K>): Promise<boolean> => {
    const out = addEntry(view.set, view.builtin, k, e);
    setRefused(out.refused);
    if (out.refused) return false;
    return onSave(out.set);
  };
  const remove = (e: EntryOf<K>) => {
    setRefused(null);
    void onSave(removeEntry(view.set, view.builtin, k, e));
  };
  const back = (e: EntryOf<K>) => {
    setRefused(null);
    void onSave(putBack(view.set, k, e));
  };

  const counts = [added > 0 ? `${added} ADDED` : null, removed > 0 ? `${removed} REMOVED` : null].filter(Boolean).join(" · ");

  return (
    <div className={styles.table} role="group" aria-labelledby={`${id}-t`} data-row={`table-${k}`}>
      <div className={styles.tableHead}>
        <h3 id={`${id}-t`} className={styles.tableTitle}>
          {spec.title}
        </h3>
        <span className={styles.decides}>{spec.decides}</span>
        <span className={styles.headEnd}>
          {refused && (
            <span className={styles.refused} role="status">
              {refused.toUpperCase()}
            </span>
          )}
          {counts && <span className={styles.count}>{counts}</span>}
          {added + removed > 0 && (
            <button type="button" className={styles.small} disabled={busy} onClick={onReset} aria-label={`Reset ${spec.title.toLowerCase()}`}>
              Reset
            </button>
          )}
        </span>
      </div>

      <div className={styles.yours} role="group" aria-label={`Your changes to ${spec.title.toLowerCase()}`}>
        {edits.add.map((e) => (
          <span key={`a-${spec.idOf(e)}`} className={styles.chip}>
            <Tag tone="cobalt">ADDED</Tag>
            <span className={styles.chipText}>{spec.text(e)}</span>
            <button type="button" className={styles.chipX} aria-label={`Remove ${spec.text(e)}`} disabled={busy} onClick={() => remove(e)}>
              <Icon name="cross" size={11} />
            </button>
          </span>
        ))}
        {edits.remove.map((e) => (
          <span key={`r-${spec.idOf(e)}`} className={cx(styles.chip, styles.chipRemoved)}>
            <Tag>REMOVED</Tag>
            <s className={styles.chipText}>{spec.text(e)}</s>
            <button type="button" className={styles.putBack} disabled={busy} onClick={() => back(e)} aria-label={`Put back ${spec.text(e)}`}>
              Put back
            </button>
          </span>
        ))}
        {!adding && (
          <button type="button" className={styles.chipAdd} onClick={() => setAdding(true)}>
            <Icon name="plus" size={11} />
            Add
          </button>
        )}
        <button type="button" className={styles.disclose} aria-expanded={open} aria-controls={`${id}-l`} onClick={() => setOpen((o) => !o)}>
          <span>BUILT IN · {builtin}</span>
          <Icon name="chevron" size={12} className={styles.chev} />
        </button>
      </div>
      {adding && (
        <AddForm
          k={k}
          busy={busy}
          onCancel={() => {
            setAdding(false);
            setRefused(null);
          }}
          onAdd={async (e) => {
            if (await add(e)) setAdding(false);
          }}
        />
      )}

      {open && <BuiltinList id={`${id}-l`} k={k} view={view} busy={busy} onRemove={remove} onBack={back} />}
    </div>
  );
}

function AddForm<K extends TableKey>({ k, busy, onAdd, onCancel }: { k: K; busy: boolean; onAdd: (e: EntryOf<K>) => void; onCancel: () => void }) {
  const spec = TABLE_SPECS[k];
  const [values, setValues] = useState<Record<string, string>>(() => Object.fromEntries(spec.fields.map((f) => [f.name, f.options?.[0]?.value ?? ""])));
  const [missing, setMissing] = useState(false);
  const submit = () => {
    const e = spec.make(values);
    if (!e) {
      setMissing(true);
      return;
    }
    onAdd(e);
  };
  const keys = (e: KeyboardEvent) => {
    if (e.key === "Enter") {
      e.preventDefault();
      submit();
    } else if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      onCancel();
    }
  };
  return (
    <div className={styles.form} role="group" aria-label={`Add to ${spec.title.toLowerCase()}`} onKeyDown={keys}>
      {spec.fields.map((f, i) =>
        f.options ? (
          <select
            key={f.name}
            className={styles.select}
            aria-label={f.label}
            value={values[f.name]}
            onChange={(e) => setValues((v) => ({ ...v, [f.name]: e.target.value }))}
          >
            {f.options.map((o) => (
              <option key={o.value} value={o.value}>
                {o.label}
              </option>
            ))}
          </select>
        ) : (
          <input
            key={f.name}
            className={styles.input}
            aria-label={f.label}
            placeholder={f.placeholder}
            autoFocus={i === 0}
            maxLength={120}
            value={values[f.name]}
            onChange={(e) => {
              setMissing(false);
              setValues((v) => ({ ...v, [f.name]: e.target.value }));
            }}
          />
        ),
      )}
      <button type="button" className={styles.smallInk} disabled={busy} onClick={submit}>
        Add
      </button>
      <button type="button" className={styles.keep} onClick={onCancel}>
        Cancel
      </button>
      {missing && <span className={styles.refused}>{spec.fields.length > 1 ? "FILL EVERY FIELD" : "TYPE A VALUE"}</span>}
    </div>
  );
}

/** The built-in entries (and the user's), searchable, drawn as a window over the rows. */
function BuiltinList<K extends TableKey>({ id, k, view, busy, onRemove, onBack }: { id: string; k: K; view: RulesView; busy: boolean; onRemove: (e: EntryOf<K>) => void; onBack: (e: EntryOf<K>) => void }) {
  const spec = TABLE_SPECS[k];
  const [query, setQuery] = useState("");
  const [top, setTop] = useState(0);
  const scroller = useRef<HTMLDivElement>(null);
  const all = listRows(view.set, view.builtin, k);
  const rows = searchRows(all, query);
  const win = windowOf(rows.length, top);
  const height = Math.min(LIST_H, Math.max(rows.length, 1) * ROW_H);

  return (
    <div id={id} className={styles.builtin}>
      <div className={styles.searchLine}>
        <input
          type="search"
          className={styles.search}
          aria-label={`Search ${spec.title.toLowerCase()}`}
          placeholder={`Search ${all.length}`}
          value={query}
          onChange={(e) => {
            setQuery(e.target.value);
            setTop(0);
            if (scroller.current) scroller.current.scrollTop = 0;
          }}
          onKeyDown={(e) => {
            if (e.key === "Escape" && query) {
              e.stopPropagation();
              setQuery("");
            }
          }}
        />
        <span className={styles.count} aria-live="polite">
          {query ? `${rows.length} OF ${all.length}` : `${all.length} ENTRIES`}
        </span>
      </div>
      {rows.length === 0 ? (
        <p className={styles.quiet}>NOTHING MATCHES</p>
      ) : (
        <div
          ref={scroller}
          className={styles.scroller}
          style={{ height }}
          onScroll={(e) => {
            const t = Math.floor(e.currentTarget.scrollTop / ROW_H) * ROW_H;
            if (t !== top) setTop(t);
          }}
        >
          <ul className={styles.list} aria-label={`${spec.title.toLowerCase()} entries`} style={{ paddingTop: win.before, paddingBottom: win.after }}>
            {rows.slice(win.start, win.end).map((r, i) => (
              <EntryRow key={`${r.mine ? "m" : "b"}-${spec.idOf(r.entry)}`} k={k} row={r} pos={win.start + i + 1} size={rows.length} busy={busy} onRemove={onRemove} onBack={onBack} />
            ))}
          </ul>
        </div>
      )}
    </div>
  );
}

function EntryRow<K extends TableKey>({ k, row, pos, size, busy, onRemove, onBack }: { k: K; row: ListRow<K>; pos: number; size: number; busy: boolean; onRemove: (e: EntryOf<K>) => void; onBack: (e: EntryOf<K>) => void }) {
  const spec = TABLE_SPECS[k];
  const text = spec.text(row.entry);
  const eco = k === "dependencySkills" ? (row.entry as EntryOf<"dependencySkills">).ecosystem : null;
  return (
    <li className={styles.entry} data-removed={row.removed || undefined} aria-setsize={size} aria-posinset={pos}>
      {eco && <span className={styles.eco}>{eco.toUpperCase()}</span>}
      <span className={styles.entryText}>{row.removed ? <s>{text}</s> : text}</span>
      {row.mine && <Tag tone="cobalt">ADDED</Tag>}
      {row.removed && <Tag>REMOVED</Tag>}
      {row.removed ? (
        <button type="button" className={styles.rowAction} disabled={busy} onClick={() => onBack(row.entry)} aria-label={`Put back ${text}`}>
          Put back
        </button>
      ) : (
        <button type="button" className={styles.rowAction} disabled={busy} onClick={() => onRemove(row.entry)} aria-label={`Remove ${text}`}>
          Remove
        </button>
      )}
    </li>
  );
}

/* ------------------------------------------------------------------ */
/* WHERE TO LOOK                                                       */
/* ------------------------------------------------------------------ */

function ScanBlock({ view, remote, busy, onSave, onReset }: { view: RulesView; remote: boolean; busy: boolean; onSave: (scan: ScanRules) => void; onReset: () => void }) {
  const scan = view.effective.scan;
  const off = remote || busy;
  const [picking, setPicking] = useState(false);
  const addOne = async () => {
    setPicking(true);
    try {
      const path = await pickFile("folder");
      if (path) onSave(addFolder(scan, path));
    } finally {
      setPicking(false);
    }
  };
  return (
    <div className={styles.table} role="group" aria-labelledby="rules-scan-t">
      <div className={styles.tableHead}>
        <h3 id="rules-scan-t" className={styles.tableTitle}>
          WHERE TO LOOK
        </h3>
        <span className={styles.decides}>Where Find my projects looks</span>
        <span className={styles.headEnd}>
          {remote ? <ThatPcOnly /> : <span className={styles.count}>{scan.folders.length === 1 ? "1 FOLDER" : `${scan.folders.length} FOLDERS`}</span>}
          {view.set.scan !== null && !remote && (
            <button type="button" className={styles.small} disabled={busy} onClick={onReset} aria-label="Reset where to look">
              Reset
            </button>
          )}
        </span>
      </div>
      <Row row="scan-look-in" name="Look in">
        <Segmented
          label="Where to look"
          value={scan.mode}
          disabled={off}
          options={[
            { value: "usualPlaces", label: "Usual places" },
            { value: "pickedFolders", label: "Picked folders" },
          ]}
          onChange={(mode) => onSave({ ...scan, mode })}
        />
      </Row>
      {scan.mode === "usualPlaces" && <p className={styles.places}>DOCUMENTS · DESKTOP · SOURCE FOLDERS · AND THESE</p>}
      <ul className={styles.folders} aria-label="Folders">
        {scan.folders.map((f) => (
          <li key={f} className={styles.folder}>
            <span className={styles.path} title={f}>
              {f}
            </span>
            <button type="button" className={styles.rowAction} disabled={off} onClick={() => onSave(removeFolder(scan, f))} aria-label={`Remove ${f}`}>
              Remove
            </button>
          </li>
        ))}
        {scan.folders.length === 0 && <li className={styles.quiet}>{scan.mode === "pickedFolders" ? "NO FOLDERS YET · NOTHING IS SCANNED" : "NO FOLDERS ADDED"}</li>}
      </ul>
      <div className={styles.folderAdd} data-row="scan-folders">
        <button type="button" className={styles.chipAdd} disabled={off || picking} onClick={() => void addOne()}>
          <Icon name="plus" size={11} />
          Add a folder
        </button>
      </div>
      <Row row="scan-depth" name="Levels deep" hint="1 TO 4">
        <Stepper label="Levels deep" value={scan.depth} min={DEPTH.min} max={DEPTH.max} disabled={off} onChange={(depth) => onSave({ ...scan, depth })} />
      </Row>
      <div className={styles.skip} data-row="scan-skip">
        <span className={styles.skipName}>Also skip</span>
        {remote ? (
          <span className={styles.count}>{scan.skip.length === 0 ? "NONE" : scan.skip.join(" · ")}</span>
        ) : (
          <span className={styles.skipChips}>
            <ChipList
              label="Folders to skip"
              items={scan.skip}
              max={30}
              maxLength={80}
              placeholder="archive"
              onAdd={(v) => {
                const name = v.trim();
                if (name && !scan.skip.some((s) => s.toLowerCase() === name.toLowerCase())) onSave({ ...scan, skip: [...scan.skip, name] });
              }}
              onRemove={(v) => onSave({ ...scan, skip: scan.skip.filter((s) => s !== v) })}
            />
          </span>
        )}
      </div>
    </div>
  );
}
