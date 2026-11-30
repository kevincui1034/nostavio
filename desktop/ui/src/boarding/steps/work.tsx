// YOUR WORK on the pass (round 5). The step itself is the wide work sheet beside the pass
// (boarding.tsx: "Bring your work in" embedded); while it is in front the pass steps aside, so
// this face is what shows as the pass turns to or from it: what the bank holds now.

import { cx } from "../../theme/parts";
import { workCounts } from "../flow";
import type { Boarding } from "../use-boarding";
import { FaceHead, Facts, Ready, parts } from "./step-parts";
import styles from "./go.module.css";

export function WorkFace({ b }: { b: Boarding }) {
  const w = workCounts(b.bank);
  return (
    <div className={cx(parts.face, styles.face)}>
      <FaceHead label="PACKET" aside={b.done.work ? <Ready /> : undefined} />
      <Facts
        rows={[
          { label: "JOBS", value: String(w.jobs) },
          { label: "PROJECTS", value: String(w.projects) },
          { label: "BULLETS", value: String(w.bullets) },
          { label: "SKILLS", value: String(w.skills) },
        ]}
      />
    </div>
  );
}
