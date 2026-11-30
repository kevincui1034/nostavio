// First run: boarding (design spec section 13; round 5: four steps). The website's boarding page,
// forked: the overlay (turning copy, step track) painted above the scene (pad, plane, the hinged
// slot holding the pass), re-pointed at the host through useBoarding(). It fills the view under
// the top bar on its own sky, so the backdrop chart does not double the scene's rings; it has no
// FIG. annotation, like the website's.
//
// YOUR WORK does not fit the pass: while it is in front the pass steps aside and the work sheet
// rises beside the step's copy, a wide paper sheet in the pass's paper, radius and shadow holding
// "Bring your work in" (import/bring-work-in.tsx, embedded) with its review as the second half,
// scrolling inside. Its head carries `Next` once the step is done (skipped, applied, or the bank
// already holds work); the screen itself carries `Skip for now`.

import { BringWorkIn } from "../import/bring-work-in";
import { cx } from "../theme/parts";
import { Overlay } from "./overlay";
import { Pass } from "./pass";
import { Scene } from "./scene";
import { Disc, Eyebrow, Ready, parts } from "./steps/step-parts";
import { useBoarding, type Boarding } from "./use-boarding";
import styles from "./boarding.module.css";

export function BoardingView() {
  const b = useBoarding();
  return (
    <div className={styles.root} data-boarding="" data-step={b.step} data-ready={b.ready ? "" : undefined}>
      <div className={styles.overlay}>
        <Overlay step={b.step} ready={b.ready} done={b.done} shown={b.shown} onOpen={b.open} />
      </div>
      <div className={styles.scene}>
        <Scene step={b.step} ready={b.ready}>
          <Pass b={b} />
        </Scene>
      </div>
      {b.ready && b.step === "work" && <WorkSheet b={b} />}
    </div>
  );
}

/** YOUR WORK's wide sheet: the import screen, embedded. */
function WorkSheet({ b }: { b: Boarding }) {
  const done = b.done.work;
  return (
    <div className={styles.workLayer}>
      <section className={styles.work} aria-label="Your work">
        <div className={styles.workHead}>
          <Eyebrow>PACKET</Eyebrow>
          <span className={styles.workAside}>
            {done && <Ready>DONE</Ready>}
            {done && (
              <button type="button" className={cx(parts.ink, styles.next)} data-disc="" onClick={b.resume}>
                <span>Next</span>
                <Disc />
              </button>
            )}
          </span>
        </div>
        <div className={styles.workBody}>
          <BringWorkIn embedded onSkip={done ? undefined : b.skipWork} onApplied={b.workApplied} />
        </div>
      </section>
    </div>
  );
}
