// The résumé stub on the Bank's left column, drawn in the boarding pass's language: paper, mono
// rows, the perforation with its two notches, a barcode drawn from a hash of the newest file's
// name, and the ink pill `Bring your work in` (round 5: opens `#/import`, the import screen;
// on another PC too, where that screen uploads the files). Round 4: the
// rows list every import, newest first, each with its date and what it added (`+3 BULLETS`):
// the two newest, then `ALL n`. While an import runs the stub reads `READING 12s` and the rest
// of the window stays usable (a round 4 import still running); a failure shows its reason once.

import { useState } from "react";
import { LONG } from "../host/actions";
import { navigate } from "../shell/router";
import type { ResumeImport } from "../host/gen";
import { useLong } from "../host/store";
import { clock, day } from "../host/time";
import { cx, InkPill, LongCall } from "../theme/parts";
import { addedWord, importLines } from "./experience.logic";
import { barcode } from "./model";
import { Failure } from "./parts";
import styles from "./stub.module.css";

export function ResumeStub({ imports }: { imports: readonly ResumeImport[] }) {
  const reading = useLong(LONG.import);
  const busy = reading.seconds !== null;
  const [all, setAll] = useState(false);
  const { shown, more } = importLines(imports, all);
  const newest = shown[0] ?? null;
  const name = newest?.fileName ?? "";
  const code = barcode(name);

  return (
    <div className={styles.wrap}>
      <article className={styles.stub} data-reading={busy || undefined} aria-label="Resume" aria-busy={busy || undefined}>
        <div className={styles.top}>
          <p className={styles.eyebrow}>
            <span>RESUME</span>
            {imports.length > 1 && <span className={styles.count}>{imports.length} IMPORTS</span>}
          </p>
          <dl className={styles.rows}>
            {busy && (
              <div className={styles.row}>
                <dt>READING</dt>
                <dd className={styles.file}>
                  <span className={styles.value}>—</span>
                  <LongCall word="READING" seconds={reading.seconds} />
                </dd>
              </div>
            )}
            {shown.map((imp, i) => (
              <div key={`${imp.fileName}-${imp.importedAt}`} className={styles.row} data-older={i > 0 || undefined}>
                <dt title={clock(imp.importedAt)}>{day(imp.importedAt).toUpperCase()}</dt>
                <dd className={styles.file}>
                  <span className={styles.value} title={imp.fileName}>
                    {imp.fileName}
                  </span>
                  <span className={styles.added}>{addedWord(imp.bulletsAdded)}</span>
                </dd>
              </div>
            ))}
            {shown.length === 0 && !busy && (
              <>
                <div className={styles.row}>
                  <dt>FILE</dt>
                  <dd>
                    <span className={styles.empty}>—</span>
                  </dd>
                </div>
                <div className={styles.row}>
                  <dt>IMPORTED</dt>
                  <dd>
                    <span className={styles.empty}>NOT YET</span>
                  </dd>
                </div>
              </>
            )}
          </dl>
          {(more > 0 || all) && imports.length > 2 && (
            <button type="button" className={styles.all} aria-expanded={all} onClick={() => setAll((a) => !a)}>
              {all ? "FEWER" : `ALL ${imports.length}`}
            </button>
          )}
          {busy && (
            <span className={styles.scan} aria-hidden="true">
              <span className={styles.scanLine} />
            </span>
          )}
        </div>

        <div className={styles.perf} aria-hidden="true">
          <span className={styles.notch} data-side="left" />
          <span className={styles.perfLine} />
          <span className={styles.notch} data-side="right" />
        </div>

        <div className={styles.bottom}>
          <svg
            className={cx(styles.code, !name && styles.codeGhost)}
            viewBox={`0 0 ${code.length.toFixed(2)} 10`}
            preserveAspectRatio="none"
            shapeRendering="crispEdges"
            aria-hidden="true"
            focusable="false"
          >
            {code.bars.map(([x, w], i) => (
              <rect key={i} x={x} y="0" width={w} height="10" />
            ))}
          </svg>
          <span className={styles.action}>
            <InkPill icon="plus" onClick={() => navigate({ view: "import" })}>
              Bring your work in
            </InkPill>
          </span>
        </div>
      </article>
      {reading.failed && !busy && <Failure className={styles.fail}>{reading.failed}</Failure>}
    </div>
  );
}
