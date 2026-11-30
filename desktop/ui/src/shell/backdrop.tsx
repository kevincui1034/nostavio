// The approach chart behind every view but the deck (design spec section 6): the same disc in
// `backdrop` mode (pulled back, out of focus, no tags, no idle spin), so the app is one place.

import { Chart } from "../deck/chart";
import { useDeckApps } from "../host/store";
import styles from "./backdrop.module.css";

const noop = () => {};

export function Backdrop({ on }: { on: boolean }) {
  const apps = useDeckApps();
  return (
    <div className={styles.backdrop} data-on={on || undefined} aria-hidden="true" inert>
      {on && <Chart apps={apps} filter={null} selectedId={null} hoverId={null} onHover={noop} onSelect={noop} mode="backdrop" />}
    </div>
  );
}
