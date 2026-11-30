// `Do you have code projects?` and the two doors it reveals (`import-simplify` §7.2): `Find my
// projects` (look in the usual places, or in folders the person picks; the choice and the
// folders are the stored scan rules, `rules.set`) and GitHub (a user name; the PC's signed-in
// `gh` for private ones). Many people have no code projects: the answer is preselected from the
// résumé's role family and can be changed any time. The project doors are the host PC's alone.

import { useEffect, useState } from "react";
import { pickFile } from "../host/actions";
import { getRules, setRules } from "../host/actions-rules";
import { useStatus } from "../host/store";
import type { RulesView, ScanMode, ScanRules } from "../host/gen";
import { asHostError } from "../host/transport";
import { Segmented, Toggle } from "../settings/controls";
import { cx, Icon, ThatPcOnly } from "../theme/parts";
import { baseName } from "./kinds";
import { findMyProjects, readGithub, setCoder } from "./session";
import styles from "./code-doors.module.css";

export function CodeQuestion({ coder, suggested }: { coder: boolean | null; suggested: boolean | null }) {
  const value = coder ?? suggested;
  return (
    <div className={styles.question}>
      <p className={styles.ask} id="import-code-q">
        Do you have code projects?
      </p>
      <span className={styles.pills} role="group" aria-labelledby="import-code-q">
        {[true, false].map((on) => (
          <button key={String(on)} type="button" className={cx(styles.pill, value === on && styles.pillOn)} aria-pressed={value === on} onClick={() => setCoder(on)}>
            {on ? "Yes" : "No"}
          </button>
        ))}
      </span>
      {coder === null && suggested !== null && <span className={styles.hint}>FROM YOUR RESUME</span>}
    </div>
  );
}

export function CodeDoors({ remote, finding, githubBusy }: { remote: boolean; finding: boolean; githubBusy: boolean }) {
  return (
    <div className={styles.doors}>
      <FindProjects remote={remote} finding={finding} />
      <Github busy={githubBusy} remote={remote} />
    </div>
  );
}

/* ------------------------------------------------------------------ */
/* Find my projects                                                    */
/* ------------------------------------------------------------------ */

function FindProjects({ remote, finding }: { remote: boolean; finding: boolean }) {
  const [view, setView] = useState<RulesView | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    if (remote) return;
    let live = true;
    getRules().then(
      (v) => live && setView(v),
      (e: unknown) => live && setProblem(asHostError(e).message),
    );
    return () => {
      live = false;
    };
  }, [remote]);

  const scan: ScanRules | null = view ? view.effective.scan : null;
  const save = async (next: ScanRules) => {
    if (!view) return;
    const old = view;
    setView({ ...view, effective: { ...view.effective, scan: next }, set: { ...view.set, scan: next } });
    setSaving(true);
    setProblem(null);
    try {
      setView(await setRules({ ...old.set, scan: next }));
    } catch (e) {
      setView(old);
      setProblem(`${asHostError(e).message}. Old value restored.`);
    } finally {
      setSaving(false);
    }
  };
  const addFolder = async () => {
    if (!scan) return;
    const path = await pickFile("folder");
    if (!path || scan.folders.includes(path)) return;
    void save({ ...scan, mode: "pickedFolders", folders: [...scan.folders, path] });
  };

  const picked = scan?.mode === "pickedFolders";
  const cannot = remote || !scan || finding || (picked && scan.folders.length === 0);

  return (
    <section className={styles.door} aria-labelledby="import-door-projects">
      <div className={styles.doorHead}>
        <h3 id="import-door-projects" className={styles.doorTitle}>
          Find my projects
        </h3>
        {remote ? <ThatPcOnly /> : <span className={styles.doorNote}>READ ON THIS PC · NO AI</span>}
      </div>
      <Segmented<ScanMode>
        label="Where to look"
        value={scan?.mode ?? "usualPlaces"}
        disabled={remote || !scan || saving}
        options={[
          { value: "usualPlaces", label: "Look in the usual places" },
          { value: "pickedFolders", label: "Pick folders" },
        ]}
        onChange={(mode) => scan && void save({ ...scan, mode })}
      />
      <p className={styles.quietLine}>
        {picked ? `${scan.folders.length === 0 ? "NO FOLDERS YET" : `${scan.folders.length} FOLDER${scan.folders.length === 1 ? "" : "S"}`} · ${scan.depth} LEVELS DEEP` : `DOCUMENTS · DESKTOP · SOURCE FOLDERS · ${scan?.depth ?? 2} LEVELS DEEP`}
      </p>
      {picked && scan && (
        <ul className={styles.folders} aria-label="Folders to look in">
          {scan.folders.map((f) => (
            <li key={f} className={styles.folder}>
              <span className={styles.folderName} title={f}>
                {baseName(f)}
              </span>
              <span className={styles.folderPath} title={f}>
                {f}
              </span>
              <button type="button" className={styles.x} aria-label={`Stop looking in ${baseName(f)}`} disabled={saving} onClick={() => void save({ ...scan, folders: scan.folders.filter((x) => x !== f) })}>
                <Icon name="cross" size={12} />
              </button>
            </li>
          ))}
          <li>
            <button type="button" className={styles.add} disabled={saving} onClick={() => void addFolder()}>
              <Icon name="plus" size={12} />
              <span>Add a folder</span>
            </button>
          </li>
        </ul>
      )}
      {problem && (
        <p className={styles.problem} role="alert">
          {problem}
        </p>
      )}
      <button type="button" className={styles.go} disabled={cannot} onClick={findMyProjects}>
        <span>Find my projects</span>
        <Icon name="arrow" size={13} />
      </button>
    </section>
  );
}

/* ------------------------------------------------------------------ */
/* GitHub                                                              */
/* ------------------------------------------------------------------ */

function Github({ busy, remote }: { busy: boolean; remote: boolean }) {
  const [user, setUser] = useState("");
  const [gh, setGh] = useState(false);
  // The host says whether its `gh` is signed in (`sys.status.ghSignedIn`); never guessed here.
  const status = useStatus();
  const offerGh = !remote && status.status === "ready" && status.value.ghSignedIn;
  const go = () => {
    if (!user.trim() || busy) return;
    readGithub(user, offerGh && gh);
  };
  return (
    <section className={styles.door} aria-labelledby="import-door-github">
      <div className={styles.doorHead}>
        <h3 id="import-door-github" className={styles.doorTitle}>
          GitHub
        </h3>
        <span className={styles.doorNote}>NO PASSWORD · NO TOKEN</span>
      </div>
      <form
        className={styles.userRow}
        onSubmit={(e) => {
          e.preventDefault();
          go();
        }}
      >
        <label className={styles.userLabel} htmlFor="import-github-user">
          USER NAME
        </label>
        <input
          id="import-github-user"
          className={styles.user}
          value={user}
          placeholder="juno-marsh"
          autoComplete="off"
          spellCheck={false}
          onChange={(e) => setUser(e.target.value)}
        />
        <button type="submit" className={styles.go} disabled={!user.trim() || busy}>
          <span>Read</span>
          <Icon name="arrow" size={13} />
        </button>
      </form>
      {offerGh ? (
        <div className={styles.ghRow}>
          <span className={styles.ghWord}>Use my signed-in gh</span>
          <span className={styles.quietLine}>PRIVATE ONES TOO</span>
          <Toggle label="Use my signed-in gh" on={gh} onChange={setGh} />
        </div>
      ) : (
        <p className={styles.quietLine}>{remote ? "PUBLIC REPOSITORIES · SIGNED-IN GH ON THAT PC ONLY" : "PUBLIC REPOSITORIES · GH NOT SIGNED IN HERE"}</p>
      )}
    </section>
  );
}
