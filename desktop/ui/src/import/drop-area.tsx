// The drop area of "Bring your work in": several files at once, each recognised by its name
// (kinds.ts), with `Choose files` and `Choose a folder of notes`. In the window a system file drag
// arrives through the shell's native drop with its paths (`onFileDrop`); in a plain browser (the
// demo) through the page's own drop, with the files' bytes. On this PC a path is read where it
// is; from another PC every file is uploaded (its bytes, from the upload picker), and a folder is
// that PC's alone.

import { useEffect, useRef, useState, type DragEvent } from "react";
import { onFileDrop, pickFile, pickFiles } from "../host/actions";
import { asHostError } from "../host/transport";
import { cx, Icon, ThatPcOnly } from "../theme/parts";
import { ACCEPT } from "./kinds";
import { addFiles, setNote, type Incoming } from "./session";
import styles from "./drop-area.module.css";

async function bytesOf(files: FileList | readonly File[]): Promise<Incoming[]> {
  return Promise.all(Array.from(files).map(async (f) => ({ name: f.name, bytes: new Uint8Array(await f.arrayBuffer()) })));
}

export function DropArea({ remote, compact = false, note }: { remote: boolean; compact?: boolean; note: string | null }) {
  const [over, setOver] = useState(false);
  const depth = useRef(0);
  const upload = useRef<HTMLInputElement>(null);

  // The window's native drop: paths on the window's PC. From another PC those cannot be sent.
  useEffect(
    () =>
      onFileDrop((drop) => {
        if (drop.kind === "enter" || drop.kind === "over") setOver(true);
        else if (drop.kind === "leave") setOver(false);
        else {
          setOver(false);
          if (drop.paths.length === 0) return;
          if (remote) {
            setNote("DROPPED FILES STAY ON THIS DEVICE · USE CHOOSE FILES");
            return;
          }
          addFiles(drop.paths.map((path) => ({ name: path, path })));
        }
      }),
    [remote],
  );

  // The page's own drop (a plain browser): the files' bytes, uploaded.
  const onDrop = async (e: DragEvent) => {
    e.preventDefault();
    depth.current = 0;
    setOver(false);
    if (e.dataTransfer.files.length === 0) return;
    addFiles(await bytesOf(e.dataTransfer.files));
  };

  const chooseFiles = async () => {
    if (remote) {
      upload.current?.click();
      return;
    }
    // Several files at once, of the kinds this screen reads (the shell's `pick_files`).
    try {
      const picked = await pickFiles({ kinds: ["pdf", "docx", "zip", "csv", "xlsx"], multiple: true });
      if (picked.length > 0) addFiles(picked.map((f) => ({ name: f.path, path: f.path })));
    } catch (e) {
      setNote(asHostError(e).message.toUpperCase());
    }
  };

  const chooseFolder = async () => {
    try {
      const path = await pickFile("folder");
      if (path) addFiles([{ name: path, path, folder: true }]);
    } catch (e) {
      setNote(asHostError(e).message.toUpperCase());
    }
  };

  return (
    <div
      className={cx(styles.area, compact && styles.compact)}
      data-drop=""
      data-over={over || undefined}
      onDragEnter={(e) => {
        e.preventDefault();
        depth.current += 1;
        setOver(true);
      }}
      onDragOver={(e) => e.preventDefault()}
      onDragLeave={() => {
        depth.current = Math.max(0, depth.current - 1);
        if (depth.current === 0) setOver(false);
      }}
      onDrop={(e) => void onDrop(e)}
    >
      <span className={styles.glyph} aria-hidden="true">
        <Icon name="file" size={22} />
      </span>
      <p className={styles.line}>Drop résumés, a LinkedIn export, a spreadsheet of applications</p>
      <p className={styles.kinds}>{remote ? "PDF · DOCX · LINKEDIN ZIP · CSV · XLSX · UPLOADED TO THAT PC" : "PDF · DOCX · LINKEDIN ZIP · CSV · XLSX · SEVERAL AT ONCE"}</p>
      <div className={styles.actions}>
        <button type="button" className={styles.choose} onClick={() => void chooseFiles()}>
          <Icon name="plus" size={13} />
          <span>Choose files</span>
        </button>
        <span className={styles.folder}>
          <button type="button" className={styles.chooseQuiet} disabled={remote} onClick={() => void chooseFolder()}>
            Choose a folder of notes
          </button>
          {remote && <ThatPcOnly />}
        </span>
      </div>
      {note && (
        <p className={styles.note} role="status">
          {note}
        </p>
      )}
      <input
        ref={upload}
        className={styles.upload}
        type="file"
        multiple
        accept={ACCEPT}
        tabIndex={-1}
        aria-hidden="true"
        onChange={(e) => {
          const files = e.target.files;
          if (files && files.length > 0) void bytesOf(files).then(addFiles);
          e.target.value = "";
        }}
      />
    </div>
  );
}
