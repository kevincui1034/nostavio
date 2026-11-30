// "Bring your work in" (round 5, area E; `plans/nostavio-import-simplify.md` §2): the route
// `#/import`, reached from the Bank's `Bring your work in`. The stage holds the eyebrow, the
// serif title and the way back to the file at left of one paper sheet; the sheet scrolls and
// holds the whole screen (bring-work-in.tsx), its foot sticky at the bottom.

import { navigate } from "../shell/router";
import { Stage } from "../shell/stage";
import { Icon } from "../theme/parts";
import { BringWorkIn } from "./bring-work-in";
import type { ImportViewProps } from "./contracts";
import styles from "./import.module.css";

export function ImportView(_: ImportViewProps) {
  return (
    <Stage fig="10" figLabel="BRING YOUR WORK IN" layout="center" className={styles.stage}>
      <div className={styles.wrap}>
        <div className={styles.head}>
          <p className={styles.eyebrow}>NOTHING IS USED UNTIL YOU CONFIRM</p>
          <h1 className={styles.title}>Bring your work in.</h1>
          <p className={styles.line}>RESUMES · LINKEDIN · TRACKERS · NOTES · PROJECTS</p>
          <button type="button" className={styles.back} onClick={() => navigate({ view: "bank", sheet: "work" })}>
            <Icon name="arrow" size={12} className={styles.backArrow} />
            <span>THE FILE</span>
          </button>
        </div>
        <section className={styles.sheet} aria-label="Bring your work in">
          <BringWorkIn />
        </section>
      </div>
    </Stage>
  );
}
